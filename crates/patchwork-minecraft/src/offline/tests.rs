use super::*;

fn named(name: &str) -> SignIn {
    SignIn::Name {
        label: String::new(),
        hint: None,
        max_len: None,
        name: name.to_owned(),
    }
}

#[test]
fn uuids_match_the_games_own() {
    // what Java's UUID.nameUUIDFromBytes("OfflinePlayer:Notch") gives
    assert_eq!(offline_uuid("Notch"), "b50ad385829d3141a2167e7d7539ba7f");
    assert_eq!(offline_uuid("Steve"), "5627dd98e6be3c21b8a8e92344183641");
}

#[tokio::test]
async fn names_are_checked() {
    let account = Offline
        .finish(&named("  Steve_2 "), &Cancel::never())
        .await
        .unwrap();
    assert_eq!(account.name, "Steve_2");
    assert_eq!(account.id.len(), 32);
    for bad in ["", "a b", "Stéve", "x".repeat(17).as_str()] {
        assert!(
            Offline.finish(&named(bad), &Cancel::never()).await.is_err(),
            "{bad:?}"
        );
    }
}

#[tokio::test]
async fn vars_name_the_player() {
    let mut account = Offline
        .finish(&named("Alex"), &Cancel::never())
        .await
        .unwrap();
    let vars = Offline.vars(&mut account).await.unwrap();
    assert_eq!(vars["auth_player_name"], "Alex");
    assert_eq!(vars["auth_uuid"], account.id);
    assert_eq!(vars["user_type"], "msa");
}
