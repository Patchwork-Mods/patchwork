use reqwest::StatusCode;

use super::*;

#[test]
fn polling_waits_until_the_user_has_signed_in() {
    let pending = r#"{"error":"authorization_pending","error_description":"AADSTS70016: pending"}"#;
    assert_eq!(poll_answer(StatusCode::BAD_REQUEST, pending), Poll::Pending);
    let slow = r#"{"error":"slow_down"}"#;
    assert_eq!(poll_answer(StatusCode::BAD_REQUEST, slow), Poll::SlowDown);
    let done =
        r#"{"token_type":"Bearer","access_token":"a","refresh_token":"r","expires_in":3600}"#;
    assert_eq!(
        poll_answer(StatusCode::OK, done),
        Poll::Done("a".to_owned(), Some("r".to_owned()))
    );
    let expired = r#"{"error":"expired_token"}"#;
    assert!(matches!(
        poll_answer(StatusCode::BAD_REQUEST, expired),
        Poll::Failed(why) if why.contains("ran out")
    ));
    let other = "{\"error\":\"invalid_request\",\"error_description\":\"AADSTS1: bad\\r\\nTrace\"}";
    assert_eq!(
        poll_answer(StatusCode::BAD_REQUEST, other),
        Poll::Failed("Microsoft said invalid_request: AADSTS1: bad".to_owned())
    );
}

#[test]
fn xbox_refusals_say_what_to_do() {
    let no_xbox = r#"{"Identity":"0","XErr":2148916233,"Message":"","Redirect":"https://start.ui.xboxlive.com/CreateAccount"}"#;
    let why = xsts_refusal(StatusCode::UNAUTHORIZED, no_xbox).unwrap();
    assert!(why.contains("no Xbox profile"), "{why}");
    let child = r#"{"XErr":2148916238}"#;
    assert!(
        xsts_refusal(StatusCode::UNAUTHORIZED, child)
            .unwrap()
            .contains("family")
    );
    let unknown = r#"{"XErr":1}"#;
    assert!(
        xsts_refusal(StatusCode::UNAUTHORIZED, unknown)
            .unwrap()
            .contains("error 1")
    );
    assert_eq!(xsts_refusal(StatusCode::BAD_GATEWAY, "<html>"), None);
}

#[test]
fn xbox_tokens_are_read() {
    let body = r#"{"IssueInstant":"2026-11-30T00:00:00Z","NotAfter":"2026-12-14T00:00:00Z","Token":"tok","DisplayClaims":{"xui":[{"uhs":"123"}]}}"#;
    let token: XboxToken = serde_json::from_str(body).unwrap();
    assert_eq!(token.token, "tok");
    assert_eq!(token.display_claims.xui[0].uhs, "123");
}

fn session(token: &str, expires: Timestamp) -> Session {
    Session {
        token: token.to_owned(),
        expires,
    }
}

#[test]
fn tokens_are_reused_until_nearly_run_out() {
    let now: Timestamp = "2026-11-30T12:00:00Z".parse().unwrap();
    let profile = Profile {
        id: "069a79f444e94726a5befca90e38aaf5".to_owned(),
        name: "Notch".to_owned(),
    };
    let hour = SignedDuration::from_hours(1);
    let a = account(&profile, "r".to_owned(), &session("t", now + hour));
    assert!(fresh(&a, now));
    assert!(!fresh(&a, now + hour - SignedDuration::from_mins(5)));
    let mut no_token = a.clone();
    no_token.secrets.remove(ACCESS);
    assert!(!fresh(&no_token, now));
}

#[test]
fn launch_placeholders_come_from_the_account() {
    // {"xuid":"2535400000000000"} as a JWT payload
    let payload = URL_SAFE_NO_PAD.encode(br#"{"xuid":"2535400000000000","pfd":[]}"#);
    let token = format!("e30.{payload}.sig");
    let profile = Profile {
        id: "069a79f444e94726a5befca90e38aaf5".to_owned(),
        name: "Notch".to_owned(),
    };
    let a = account(&profile, "r".to_owned(), &session(&token, Timestamp::now()));
    let v = vars(&a, "client");
    assert_eq!(v["auth_player_name"], "Notch");
    assert_eq!(v["auth_uuid"], profile.id);
    assert_eq!(v["auth_access_token"], token);
    assert_eq!(v["auth_xuid"], "2535400000000000");
    assert_eq!(v["user_type"], "msa");
    assert_eq!(v["clientid"], "client");
    // tokens that aren't JWTs still launch
    assert_eq!(xuid("opaque"), None);
}
