use std::sync::atomic::{AtomicU32, Ordering};

use async_trait::async_trait;

use super::*;
use crate::ext::{Extension, Registrar};
use crate::paths::Paths;

/// Signs in as whoever `state` names, and refreshes its token each launch.
struct Fake {
    refreshed: AtomicU32,
}

#[async_trait]
impl AccountKind for Fake {
    fn title(&self) -> &str {
        "Fake account"
    }

    async fn start(&self) -> Result<SignIn> {
        Ok(SignIn::DeviceCode {
            url: "https://example.com/link".to_owned(),
            code: "ABCD".to_owned(),
            url_with_code: None,
            expires: jiff::Timestamp::now(),
            interval: 5,
            state: "steve".to_owned(),
        })
    }

    async fn finish(&self, started: &SignIn, _cancel: &Cancel) -> Result<Account> {
        let SignIn::DeviceCode { state, .. } = started;
        Ok(Account {
            id: format!("{state}-id"),
            kind: String::new(),
            name: state.clone(),
            data: toml::Table::new(),
            secrets: [("token".to_owned(), "t0".to_owned())].into(),
        })
    }

    async fn vars(&self, account: &mut Account) -> Result<BTreeMap<String, String>> {
        let n = self.refreshed.fetch_add(1, Ordering::SeqCst) + 1;
        account.secrets.insert("token".to_owned(), format!("t{n}"));
        Ok([
            ("name".to_owned(), account.name.clone()),
            ("token".to_owned(), account.secrets["token"].clone()),
        ]
        .into())
    }
}

struct Ext;

impl Extension for Ext {
    fn id(&self) -> &'static str {
        "fake"
    }

    fn register(&self, ext: &mut Registrar<'_>) {
        ext.account_kind(
            "online",
            Fake {
                refreshed: AtomicU32::new(0),
            },
        );
    }
}

fn sign_in_as(name: &str) -> SignIn {
    SignIn::DeviceCode {
        url: String::new(),
        code: String::new(),
        url_with_code: None,
        expires: jiff::Timestamp::now(),
        interval: 5,
        state: name.to_owned(),
    }
}

#[tokio::test]
async fn accounts_are_kept_and_refreshed_tokens_saved() {
    let tmp = tempfile::tempdir().unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .extension(Ext)
        .open()
        .unwrap();
    assert_eq!(pw.account_kinds()[0].id, "fake.online");
    assert!(pw.account_vars("fake", None).await.is_err());

    let started = pw.start_sign_in("fake.online").await.unwrap();
    assert!(matches!(started, SignIn::DeviceCode { ref code, .. } if code == "ABCD"));
    let steve = pw
        .finish_sign_in("fake.online", &sign_in_as("steve"), &Cancel::never())
        .await
        .unwrap();
    assert!(steve.default);
    assert_eq!(steve.kind, "fake.online");
    let alex = pw
        .finish_sign_in("fake.online", &sign_in_as("alex"), &Cancel::never())
        .await
        .unwrap();
    assert!(!alex.default);
    // signing in again replaces the account
    pw.finish_sign_in("fake.online", &sign_in_as("alex"), &Cancel::never())
        .await
        .unwrap();
    assert_eq!(pw.accounts("fake").unwrap().len(), 2);

    let vars = pw.account_vars("fake", None).await.unwrap();
    assert_eq!(vars["name"], "steve");
    assert_eq!(vars["token"], "t1");
    // with no keychain, the refreshed token went in the file
    let text = std::fs::read_to_string(pw.accounts_path("fake")).unwrap();
    assert!(text.contains("\"t1\""), "{text}");

    pw.set_default_account("fake", "alex-id").unwrap();
    assert_eq!(pw.account_vars("fake", None).await.unwrap()["name"], "alex");
    pw.remove_account("fake", "alex-id").unwrap();
    let left = pw.accounts("fake").unwrap();
    assert_eq!(left.len(), 1);
    assert!(left[0].default, "the first one left becomes the default");
    pw.remove_account("fake", "steve-id").unwrap();
    assert!(!pw.accounts_path("fake").exists());

    assert!(pw.accounts("nope").is_err());
}

#[tokio::test]
async fn ids_that_cant_name_a_keychain_entry_are_refused() {
    struct Dotted;
    #[async_trait]
    impl AccountKind for Dotted {
        fn title(&self) -> &str {
            "Dotted"
        }
        async fn start(&self) -> Result<SignIn> {
            unreachable!()
        }
        async fn finish(&self, _: &SignIn, _: &Cancel) -> Result<Account> {
            Ok(Account {
                id: "a.b".to_owned(),
                kind: String::new(),
                name: "a".to_owned(),
                data: toml::Table::new(),
                secrets: BTreeMap::new(),
            })
        }
        async fn vars(&self, _: &mut Account) -> Result<BTreeMap<String, String>> {
            unreachable!()
        }
    }
    struct DottedExt;
    impl Extension for DottedExt {
        fn id(&self) -> &'static str {
            "dotted"
        }
        fn register(&self, ext: &mut Registrar<'_>) {
            ext.account_kind("x", Dotted);
        }
    }
    let tmp = tempfile::tempdir().unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .extension(DottedExt)
        .open()
        .unwrap();
    let err = pw
        .finish_sign_in("dotted.x", &sign_in_as("a"), &Cancel::never())
        .await
        .unwrap_err();
    assert!(err.to_string().contains("can't be saved"), "{err}");
}
