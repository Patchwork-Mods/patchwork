//! Microsoft accounts: signing in with a device code, then trading the
//! Microsoft token for Xbox Live's, then Minecraft's.
//!
//! 1. Microsoft's device code flow gives an access token and a refresh
//!    token, for the `XboxLive.signin` scope.
//! 2. Xbox Live turns the access token into a user token and user hash.
//! 3. XSTS turns that into a token for Minecraft's services.
//! 4. `login_with_xbox` turns that into a Minecraft access token, good for
//!    a day; the profile says who the player is, and that they own the game.
//!
//! The refresh token and Minecraft token are the account's secrets. Each
//! launch reuses the Minecraft token until it's close to running out, then
//! goes through steps 2 to 4 again with a refreshed Microsoft token.

use std::collections::BTreeMap;
use std::time::Duration;

use async_trait::async_trait;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jiff::{SignedDuration, Timestamp};
use patchwork_core::account::{Account, AccountKind, SignIn};
use patchwork_core::cancel::Cancel;
use patchwork_core::{Error, Result};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::json;

/// The Azure app patchwork signs in as, which Mojang approved for
/// Minecraft's services. Builds of forks should use their own, through
/// `PATCHWORK_MSA_CLIENT_ID` when they're built.
pub const CLIENT_ID: &str = match option_env!("PATCHWORK_MSA_CLIENT_ID") {
    Some(id) => id,
    None => "96cd1ac1-71e9-4987-b6e6-85f2cb203ede",
};

const SCOPE: &str = "XboxLive.signin offline_access";
const DEVICE_CODE_URL: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode";
const TOKEN_URL: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/token";
const XBL_URL: &str = "https://user.auth.xboxlive.com/user/authenticate";
const XSTS_URL: &str = "https://xsts.auth.xboxlive.com/xsts/authorize";
const LOGIN_URL: &str = "https://api.minecraftservices.com/authentication/login_with_xbox";
const PROFILE_URL: &str = "https://api.minecraftservices.com/minecraft/profile";

/// The secrets' names.
const REFRESH: &str = "refresh";
const ACCESS: &str = "access";
/// When the Minecraft token runs out, in the account's data.
const EXPIRES: &str = "expires";
/// Tokens this close to running out are refreshed before a launch, so one
/// doesn't run out as the game starts.
const MARGIN: SignedDuration = SignedDuration::from_mins(10);
/// How many times in a row asking whether the user's signed in yet can
/// fail to reach Microsoft before signing in gives up.
const MAX_POLL_FAILURES: u32 = 5;

/// The `minecraft.microsoft` kind of account.
pub struct Microsoft {
    client_id: String,
}

impl Microsoft {
    pub fn new() -> Self {
        Self::with_client_id(CLIENT_ID)
    }

    /// Signs in as another Azure app, which has to be approved for
    /// Minecraft's services.
    pub fn with_client_id(client_id: &str) -> Self {
        Self {
            client_id: client_id.to_owned(),
        }
    }
}

impl Default for Microsoft {
    fn default() -> Self {
        Self::new()
    }
}

fn fail(message: impl Into<String>) -> Error {
    Error::Extension {
        id: "minecraft".to_owned(),
        message: message.into(),
    }
}

fn net(url: &str, e: reqwest::Error) -> Error {
    Error::Reqwest {
        url: url.to_owned(),
        result: e,
    }
}

/// Sends `request`, failing with what the service said if it doesn't
/// succeed; `explain` can say it better for some answers.
async fn send<T: DeserializeOwned>(
    url: &str,
    request: reqwest::RequestBuilder,
    explain: impl FnOnce(reqwest::StatusCode, &str) -> Option<String>,
) -> Result<T> {
    let response = request.send().await.map_err(|e| net(url, e))?;
    let status = response.status();
    let body = response.text().await.map_err(|e| net(url, e))?;
    if !status.is_success() {
        let message = explain(status, &body).unwrap_or_else(|| {
            let body = body.trim();
            let body = &body[..body.floor_char_boundary(300)];
            format!("{url} answered {status}: {body}")
        });
        return Err(fail(message));
    }
    serde_json::from_str(&body).map_err(|e| fail(format!("{url} sent something unexpected: {e}")))
}

#[derive(Debug, Deserialize)]
struct DeviceCode {
    device_code: String,
    user_code: String,
    verification_uri: String,
    #[serde(default)]
    verification_uri_complete: Option<String>,
    expires_in: i64,
    interval: u64,
}

#[derive(Debug, Deserialize)]
struct MsaTokens {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
}

#[derive(Debug, Deserialize)]
struct OAuthError {
    error: String,
    #[serde(default)]
    error_description: Option<String>,
}

/// What asking whether the user's signed in yet came to.
#[derive(Debug, PartialEq, Eq)]
enum Poll {
    Pending,
    SlowDown,
    Done(String, Option<String>),
    Failed(String),
}

fn poll_answer(status: reqwest::StatusCode, body: &str) -> Poll {
    if status.is_success() {
        return match serde_json::from_str::<MsaTokens>(body) {
            Ok(t) => Poll::Done(t.access_token, t.refresh_token),
            Err(e) => Poll::Failed(format!("Microsoft sent something unexpected: {e}")),
        };
    }
    let Ok(error) = serde_json::from_str::<OAuthError>(body) else {
        return Poll::Failed(format!("Microsoft answered {status}"));
    };
    match error.error.as_str() {
        "authorization_pending" => Poll::Pending,
        "slow_down" => Poll::SlowDown,
        "authorization_declined" => Poll::Failed("signing in was turned down".to_owned()),
        "expired_token" => Poll::Failed(expired()),
        "bad_verification_code" => Poll::Failed("Microsoft didn't know the sign-in code".into()),
        other => Poll::Failed(format!(
            "Microsoft said {other}{}",
            error
                .error_description
                .map(|d| format!(": {}", d.lines().next().unwrap_or_default()))
                .unwrap_or_default()
        )),
    }
}

fn expired() -> String {
    "the sign-in code ran out before it was used; start signing in again".to_owned()
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct XboxToken {
    token: String,
    display_claims: DisplayClaims,
}

#[derive(Debug, Deserialize)]
struct DisplayClaims {
    xui: Vec<UserClaims>,
}

#[derive(Debug, Deserialize)]
struct UserClaims {
    uhs: String,
}

#[derive(Debug, Deserialize)]
struct XboxError {
    #[serde(rename = "XErr")]
    xerr: u64,
}

/// Why XSTS turned an account away, from its `XErr`.
fn xsts_refusal(status: reqwest::StatusCode, body: &str) -> Option<String> {
    let xerr = serde_json::from_str::<XboxError>(body).ok()?.xerr;
    let why = match xerr {
        2148916233 => {
            "this Microsoft account has no Xbox profile yet; sign in at minecraft.net once to \
             make one, then try again"
        }
        2148916235 => "Xbox Live isn't available in this account's country or region",
        2148916236 | 2148916237 => {
            "this account has to be verified as an adult on xbox.com before it can play"
        }
        2148916238 => {
            "this is a child's account; an adult has to add it to a Microsoft family at \
             account.microsoft.com before it can play"
        }
        _ => {
            return Some(format!(
                "Xbox Live turned the account away ({status}, error {xerr})"
            ));
        }
    };
    Some(why.to_owned())
}

#[derive(Debug, Deserialize)]
struct McLogin {
    access_token: String,
    expires_in: i64,
}

#[derive(Debug, Clone, Deserialize)]
struct Profile {
    id: String,
    name: String,
}

/// A Minecraft token and when it runs out.
struct Session {
    token: String,
    expires: Timestamp,
}

impl Microsoft {
    async fn post_form<T: DeserializeOwned>(&self, url: &str, form: &[(&str, &str)]) -> Result<T> {
        let request = patchwork_core::http().post(url).form(form);
        send(url, request, |_, body| {
            let e: OAuthError = serde_json::from_str(body).ok()?;
            Some(match e.error.as_str() {
                "invalid_grant" => "Microsoft signed this account out; sign in again".to_owned(),
                "unauthorized_client" | "invalid_client" => format!(
                    "Microsoft doesn't know patchwork's app ({}): {}",
                    self.client_id,
                    e.error_description.unwrap_or_default()
                ),
                _ => format!("Microsoft said {}", e.error),
            })
        })
        .await
    }

    /// Steps 2 to 4: a Microsoft access token to a Minecraft one.
    async fn minecraft_session(&self, msa_token: &str) -> Result<Session> {
        let http = patchwork_core::http();
        let xbl: XboxToken = send(
            XBL_URL,
            http.post(XBL_URL).json(&json!({
                "Properties": {
                    "AuthMethod": "RPS",
                    "SiteName": "user.auth.xboxlive.com",
                    "RpsTicket": format!("d={msa_token}"),
                },
                "RelyingParty": "http://auth.xboxlive.com",
                "TokenType": "JWT",
            })),
            |_, _| None,
        )
        .await?;
        let xsts: XboxToken = send(
            XSTS_URL,
            http.post(XSTS_URL).json(&json!({
                "Properties": {
                    "SandboxId": "RETAIL",
                    "UserTokens": [xbl.token],
                },
                "RelyingParty": "rp://api.minecraftservices.com/",
                "TokenType": "JWT",
            })),
            xsts_refusal,
        )
        .await?;
        let uhs = xsts
            .display_claims
            .xui
            .first()
            .map(|c| c.uhs.as_str())
            .ok_or_else(|| fail("Xbox Live didn't say who signed in"))?;
        let login: McLogin = send(
            LOGIN_URL,
            http.post(LOGIN_URL).json(&json!({
                "identityToken": format!("XBL3.0 x={uhs};{}", xsts.token),
            })),
            |status, _| match status.as_u16() {
                403 => Some(
                    "Minecraft's services turned patchwork's app away; please report this".into(),
                ),
                429 => Some("too many sign-ins for now; wait a minute and try again".into()),
                _ => None,
            },
        )
        .await?;
        Ok(Session {
            token: login.access_token,
            expires: Timestamp::now() + SignedDuration::from_secs(login.expires_in),
        })
    }

    /// Who the player is. Only accounts that own the game have a profile.
    async fn profile(&self, token: &str) -> Result<Profile> {
        send(
            PROFILE_URL,
            patchwork_core::http().get(PROFILE_URL).bearer_auth(token),
            |status, _| {
                (status == reqwest::StatusCode::NOT_FOUND).then(|| {
                    "this Microsoft account doesn't own Minecraft: Java Edition, or hasn't picked \
                     a player name yet (do that at minecraft.net)"
                        .to_owned()
                })
            },
        )
        .await
    }

    /// Asks Microsoft whether the user has signed in yet, every `interval`
    /// seconds, until they have or the code runs out.
    async fn wait_for_user(
        &self,
        device_code: &str,
        mut interval: u64,
        expires: Timestamp,
        cancel: &Cancel,
    ) -> Result<(String, Option<String>)> {
        // Asking again is harmless, so a dropped connection or a moment
        // offline only ends signing in if it keeps happening.
        let mut failures = 0;
        loop {
            cancel
                .guard(async {
                    tokio::time::sleep(Duration::from_secs(interval.max(1))).await;
                    Ok(())
                })
                .await?;
            if Timestamp::now() > expires {
                return Err(fail(expired()));
            }
            let answer = async {
                let response = patchwork_core::http()
                    .post(TOKEN_URL)
                    .form(&[
                        ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                        ("client_id", &self.client_id),
                        ("device_code", device_code),
                    ])
                    .send()
                    .await?;
                let status = response.status();
                Ok::<_, reqwest::Error>((status, response.text().await?))
            }
            .await;
            let (status, body) = match answer {
                Ok(answer) => {
                    failures = 0;
                    answer
                }
                Err(_) if failures < MAX_POLL_FAILURES => {
                    failures += 1;
                    continue;
                }
                Err(e) => return Err(net(TOKEN_URL, e)),
            };
            match poll_answer(status, &body) {
                Poll::Pending => {}
                Poll::SlowDown => interval += 5,
                Poll::Done(access, refresh) => return Ok((access, refresh)),
                Poll::Failed(why) => return Err(fail(why)),
            }
        }
    }
}

#[async_trait]
impl AccountKind for Microsoft {
    fn title(&self) -> &str {
        "Microsoft account"
    }

    async fn start(&self) -> Result<SignIn> {
        let code: DeviceCode = self
            .post_form(
                DEVICE_CODE_URL,
                &[("client_id", &self.client_id), ("scope", SCOPE)],
            )
            .await?;
        Ok(SignIn::DeviceCode {
            url: code.verification_uri,
            code: code.user_code,
            url_with_code: code.verification_uri_complete,
            expires: Timestamp::now() + SignedDuration::from_secs(code.expires_in),
            interval: code.interval,
            state: code.device_code,
        })
    }

    async fn finish(&self, started: &SignIn, cancel: &Cancel) -> Result<Account> {
        let SignIn::DeviceCode {
            expires,
            interval,
            state,
            ..
        } = started
        else {
            return Err(fail("that isn't how a Microsoft account signs in"));
        };
        let (msa_token, refresh) = self
            .wait_for_user(state, *interval, *expires, cancel)
            .await?;
        let refresh = refresh.ok_or_else(|| fail("Microsoft didn't give a refresh token"))?;
        let session = self.minecraft_session(&msa_token).await?;
        let profile = self.profile(&session.token).await?;
        Ok(account(&profile, refresh, &session))
    }

    async fn vars(&self, account: &mut Account) -> Result<BTreeMap<String, String>> {
        if !fresh(account, Timestamp::now()) {
            let refresh = account
                .secrets
                .get(REFRESH)
                .ok_or_else(|| fail(format!("{} has to sign in again", account.name)))?
                .clone();
            let tokens: MsaTokens = self
                .post_form(
                    TOKEN_URL,
                    &[
                        ("grant_type", "refresh_token"),
                        ("client_id", &self.client_id),
                        ("refresh_token", &refresh),
                        ("scope", SCOPE),
                    ],
                )
                .await
                .map_err(|e| fail(format!("couldn't refresh {}'s sign-in: {e}", account.name)))?;
            let session = self.minecraft_session(&tokens.access_token).await?;
            // the name may have changed since
            let profile = self.profile(&session.token).await?;
            *account = self::account(&profile, tokens.refresh_token.unwrap_or(refresh), &session);
        }
        Ok(vars(account, &self.client_id))
    }
}

fn account(profile: &Profile, refresh: String, session: &Session) -> Account {
    Account {
        id: profile.id.clone(),
        kind: String::new(),
        name: profile.name.clone(),
        data: [(
            EXPIRES.to_owned(),
            toml::Value::String(session.expires.to_string()),
        )]
        .into_iter()
        .collect(),
        secrets: [
            (REFRESH.to_owned(), refresh),
            (ACCESS.to_owned(), session.token.clone()),
        ]
        .into(),
    }
}

/// Whether `account`'s Minecraft token is good for a while yet.
fn fresh(account: &Account, now: Timestamp) -> bool {
    let expires = account
        .data
        .get(EXPIRES)
        .and_then(|v| v.as_str())
        .and_then(|v| v.parse::<Timestamp>().ok());
    account.secrets.contains_key(ACCESS) && expires.is_some_and(|e| e - MARGIN > now)
}

/// The launch placeholders, as the official launcher fills them.
fn vars(account: &Account, client_id: &str) -> BTreeMap<String, String> {
    let token = account.secrets.get(ACCESS).cloned().unwrap_or_default();
    let xuid = xuid(&token).unwrap_or_else(|| "0".to_owned());
    [
        ("auth_player_name", account.name.clone()),
        ("auth_uuid", account.id.clone()),
        ("auth_session", format!("token:{token}:{}", account.id)),
        ("auth_access_token", token),
        ("auth_xuid", xuid),
        ("clientid", client_id.to_owned()),
        ("user_type", "msa".to_owned()),
        ("user_properties", "{}".to_owned()),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect()
}

/// The player's Xbox user id, from the Minecraft token (a JWT), which
/// newer versions send along with chat reports.
fn xuid(token: &str) -> Option<String> {
    let payload = token.split('.').nth(1)?;
    let bytes = URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).ok()?;
    let claims: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    match claims.get("xuid")? {
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
