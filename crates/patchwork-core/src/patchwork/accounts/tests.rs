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
    fn title(&self) -> String {
        "Fake account".to_owned()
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
        let SignIn::DeviceCode { state, .. } = started else {
            panic!("signed in some other way");
        };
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
    assert!(alex.default, "a new account becomes the default");
    pw.set_default_account("fake", "steve-id").unwrap();
    // signing in again replaces the account, and leaves the default alone
    let again = pw
        .finish_sign_in("fake.online", &sign_in_as("alex"), &Cancel::never())
        .await
        .unwrap();
    assert!(!again.default);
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
        fn title(&self) -> String {
            "Dotted".to_owned()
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

#[tokio::test]
async fn a_kind_that_needs_another_waits_for_its_account() {
    /// Takes whatever name it's given, once there's a `fake.online` account.
    struct Named;
    #[async_trait]
    impl AccountKind for Named {
        fn title(&self) -> String {
            "Named".to_owned()
        }
        async fn start(&self) -> Result<SignIn> {
            Ok(SignIn::Name {
                label: "Name".to_owned(),
                hint: None,
                max_len: None,
                name: String::new(),
            })
        }
        async fn finish(&self, started: &SignIn, _: &Cancel) -> Result<Account> {
            let SignIn::Name { name, .. } = started else {
                panic!("signed in some other way");
            };
            Ok(Account {
                id: name.clone(),
                kind: String::new(),
                name: name.clone(),
                data: toml::Table::new(),
                secrets: BTreeMap::new(),
            })
        }
        async fn vars(&self, _: &mut Account) -> Result<BTreeMap<String, String>> {
            Ok(BTreeMap::new())
        }
        fn needs(&self) -> Option<&str> {
            Some("online")
        }
    }
    struct Both;
    impl Extension for Both {
        fn id(&self) -> &'static str {
            "fake"
        }
        fn register(&self, ext: &mut Registrar<'_>) {
            Ext.register(ext);
            ext.account_kind("named", Named);
        }
    }
    let tmp = tempfile::tempdir().unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .extension(Both)
        .open()
        .unwrap();
    let blocked = |pw: &Patchwork| {
        pw.account_kinds()
            .into_iter()
            .find(|k| k.id == "fake.named")
            .unwrap()
            .blocked
    };
    assert_eq!(
        blocked(&pw).as_deref(),
        Some("Sign in with a Fake account first")
    );
    let err = pw.start_sign_in("fake.named").await.unwrap_err();
    assert!(err.to_string().contains("first"), "{err}");

    pw.finish_sign_in("fake.online", &sign_in_as("steve"), &Cancel::never())
        .await
        .unwrap();
    assert_eq!(blocked(&pw), None);
    let mut started = pw.start_sign_in("fake.named").await.unwrap();
    let SignIn::Name { name, .. } = &mut started else {
        panic!("wrong way of signing in");
    };
    *name = "alex".to_owned();
    let alex = pw
        .finish_sign_in("fake.named", &started, &Cancel::never())
        .await
        .unwrap();
    assert_eq!(alex.kind, "fake.named");
    let groups = pw.account_groups().unwrap();
    assert_eq!(groups[0].kinds.len(), 2);
    assert_eq!(groups[0].accounts.len(), 2);
}
