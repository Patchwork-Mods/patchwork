//! Offline accounts: a player name, with no sign-in behind it, for playing
//! on one's own or on servers that don't check (`online-mode=false`).
//!
//! Like Prism Launcher, patchwork only adds one once there's a Microsoft
//! account, so they're for people who own the game. The player's UUID is
//! the one the game and servers give an offline player of that name
//! (Java's `UUID.nameUUIDFromBytes("OfflinePlayer:<name>")`), so worlds
//! keep their inventory whichever launcher started them.

use std::collections::BTreeMap;

use async_trait::async_trait;
use md5::{Digest, Md5};
use patchwork_core::account::{Account, AccountKind, SignIn};
use patchwork_core::cancel::Cancel;
use patchwork_core::{Error, Result};

/// The longest name the game takes.
const MAX_LEN: usize = 16;

/// The `minecraft.offline` kind of account.
pub struct Offline;

#[async_trait]
impl AccountKind for Offline {
    fn title(&self) -> &str {
        "Offline account"
    }

    async fn start(&self) -> Result<SignIn> {
        Ok(SignIn::Name {
            label: "Player name".to_owned(),
            hint: Some(format!(
                "Up to {MAX_LEN} letters, numbers and underscores. You can only play on your \
                 own, in LAN worlds and on servers that don't check accounts."
            )),
            max_len: Some(MAX_LEN as u32),
            name: String::new(),
        })
    }

    async fn finish(&self, started: &SignIn, _cancel: &Cancel) -> Result<Account> {
        let SignIn::Name { name, .. } = started else {
            return Err(fail("that isn't how an offline account is added"));
        };
        let name = name.trim();
        check_name(name)?;
        Ok(Account {
            id: offline_uuid(name),
            kind: String::new(),
            name: name.to_owned(),
            data: toml::Table::new(),
            secrets: BTreeMap::new(),
        })
    }

    async fn vars(&self, account: &mut Account) -> Result<BTreeMap<String, String>> {
        Ok(vars(account))
    }

    fn needs(&self) -> Option<&str> {
        Some("microsoft")
    }
}

fn fail(message: impl Into<String>) -> Error {
    Error::Extension {
        id: crate::ID.to_owned(),
        message: message.into(),
    }
}

/// Turns down names the game or servers wouldn't take.
fn check_name(name: &str) -> Result<()> {
    if name.is_empty() {
        return Err(fail("type in a player name"));
    }
    if name.chars().count() > MAX_LEN {
        return Err(fail(format!(
            "`{name}` is too long; player names are up to {MAX_LEN} characters"
        )));
    }
    if let Some(c) = name
        .chars()
        .find(|c| !(c.is_ascii_alphanumeric() || *c == '_'))
    {
        return Err(fail(format!(
            "player names can't have `{c}` in them, only letters, numbers and underscores"
        )));
    }
    Ok(())
}

/// The UUID the game gives an offline player called `name`, without
/// dashes, as Minecraft's own ids are written.
fn offline_uuid(name: &str) -> String {
    let mut bytes: [u8; 16] = Md5::digest(format!("OfflinePlayer:{name}")).into();
    // a version 3 (name based, MD5) UUID, of the IETF variant
    bytes[6] = (bytes[6] & 0x0f) | 0x30;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The launch placeholders. There's no token; the game only uses it to
/// talk to Minecraft's services, which turn it down, and plays on.
fn vars(account: &Account) -> BTreeMap<String, String> {
    [
        ("auth_player_name", account.name.clone()),
        ("auth_uuid", account.id.clone()),
        ("auth_access_token", "0".to_owned()),
        ("auth_session", "-".to_owned()),
        ("auth_xuid", "0".to_owned()),
        ("clientid", "0".to_owned()),
        // `legacy` is gone from newer versions, and every version takes this
        ("user_type", "msa".to_owned()),
        ("user_properties", "{}".to_owned()),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect()
}

#[cfg(test)]
mod tests;
