use std::io::Write;

use async_trait::async_trait;

use super::*;
use crate::ext::{Extension, Registrar};
use crate::game_setup::Run;
use crate::patchwork::provision::tests::serve;
use crate::patchwork::tests::{NoDeployer, new_game};
use crate::paths::Paths;

fn rel(path: &str) -> RelPath {
    RelPath::new(path).unwrap()
}

/// A zip of `files`, with mode `0o755` for the ones marked executable.
fn zip(files: &[(&str, &str, bool)]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
    for (name, body, executable) in files {
        let mode = if *executable { 0o755 } else { 0o644 };
        let options = zip::write::SimpleFileOptions::default().unix_permissions(mode);
        zip.start_file(*name, options).unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// Installed while the game's folder has `loader.dll`, which says its
/// version, from a zip at `url` whose files are under `main/`. Profiles
/// pick its version with the `loader` axis, as `2` or `v2`.
struct Loader {
    url: String,
}

#[async_trait]
impl GameSetup for Loader {
    fn name(&self) -> String {
        "Loader".to_owned()
    }

    fn status(&self, ctx: &GameSetupContext<'_>) -> Result<Installed> {
        Ok(match fs::read_to_string(ctx.path.join("loader.dll")) {
            Ok(version) => Installed::Present {
                version: Some(version),
            },
            Err(_) => Installed::Missing,
        })
    }

    async fn plan(&self, ctx: &GameSetupContext<'_>, version: Option<&str>) -> Result<Install> {
        assert_eq!(ctx.config["branch"].as_str(), Some("stable"));
        let version = version.unwrap_or("2").trim_start_matches('v');
        Ok(Install {
            version: version.to_owned(),
            url: format!("{}/loader-{version}.zip", self.url),
            size: None,
            prefix: "main/".to_owned(),
            remove: vec![rel("backup")],
            run: None,
        })
    }

    fn version_axis(&self) -> Option<&'static str> {
        Some("loader")
    }

    async fn versions(&self, _: &GameSetupContext<'_>) -> Result<Vec<EnvValue>> {
        Ok(vec![EnvValue::new("2").note("newest"), EnvValue::new("1")])
    }

    fn is_version(&self, installed: &str, picked: &str) -> bool {
        installed == picked.trim_start_matches('v')
    }
}

struct Ext(String);

impl Extension for Ext {
    fn id(&self) -> &'static str {
        "loaders"
    }

    fn register(&self, ext: &mut Registrar<'_>) {
        ext.game_setup(
            "loader",
            Loader {
                url: self.0.clone(),
            },
        );
    }
}

fn game() -> GameDef {
    let mut def = new_game("my-game", "none");
    let config: toml::Table = toml::from_str("[loader]\nbranch = \"stable\"").unwrap();
    def.ext.insert("loaders".to_owned(), config);
    def.env = toml::from_str("[loader]\nname = \"Loader version\"").unwrap();
    def
}

/// Serves `loader-<version>.zip` for each of `versions`, with a
/// `loader.dll` that says its version.
fn serve_versions(versions: &[&str]) -> String {
    let files: Vec<(&'static str, &'static [u8])> = versions
        .iter()
        .map(|v| {
            let name: &'static str = Box::leak(format!("/loader-{v}.zip").into_boxed_str());
            let body: &'static [u8] = Box::leak(
                zip(&[
                    ("main/loader.dll", v, false),
                    ("main/lib/helper.dll", "helper", false),
                    ("readme.txt", "not this", false),
                ])
                .into_boxed_slice(),
            );
            (name, body)
        })
        .collect();
    serve(Box::leak(files.into_boxed_slice()))
}

#[tokio::test]
async fn deploying_is_blocked_until_the_game_is_set_up() {
    let url = serve_versions(&["2"]);
    let tmp = tempfile::tempdir().unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .deployer(NoDeployer)
        .extension(Ext(url))
        .open()
        .unwrap();
    pw.add_game(game()).unwrap();
    let path = tmp.path().join("game");
    fs::create_dir_all(path.join("backup")).unwrap();
    // a file the zip replaces, hard-linked from somewhere it has to stay
    // as it was
    fs::write(path.join("elsewhere.dll"), "theirs").unwrap();
    fs::create_dir_all(path.join("lib")).unwrap();
    fs::hard_link(path.join("elsewhere.dll"), path.join("lib/helper.dll")).unwrap();
    pw.set_game_path("my-game", &path).unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();

    let fix = Fix::SetUpGame {
        game: "my-game".to_owned(),
        setup: "loaders.loader".to_owned(),
        name: "Loader".to_owned(),
        version: None,
    };
    let e = pw.plan_deploy(&profile).await.unwrap_err();
    assert_eq!(e.fix(), Some(fix.clone()));
    // until it's deployed, deploying is what asks for it
    let issues = pw.issues(&profile).unwrap();
    assert!(
        issues.iter().all(|i| i.fix.as_ref() != Some(&fix)),
        "{issues:?}"
    );

    let done = pw.set_up_game("my-game", None, None).await.unwrap();
    assert_eq!((done.name.as_str(), done.version.as_str()), ("Loader", "2"));
    assert_eq!(fs::read_to_string(path.join("loader.dll")).unwrap(), "2");
    assert_eq!(
        fs::read_to_string(path.join("lib/helper.dll")).unwrap(),
        "helper"
    );
    assert_eq!(
        fs::read_to_string(path.join("elsewhere.dll")).unwrap(),
        "theirs"
    );
    assert!(!path.join("readme.txt").exists());
    assert!(!path.join("backup").exists());

    assert!(
        pw.issues(&profile)
            .unwrap()
            .iter()
            .all(|i| i.fix.as_ref() != Some(&fix))
    );
    pw.apply(&pw.plan_deploy(&profile).await.unwrap()).unwrap();
    assert_eq!(
        pw.game_setups("my-game").unwrap()[0].installed,
        Installed::Present {
            version: Some("2".to_owned())
        }
    );

    // the game updating takes it out from under the deployed profile
    fs::remove_file(path.join("loader.dll")).unwrap();
    let issues = pw.issues(&profile).unwrap();
    assert!(
        issues.iter().any(|i| i.fix.as_ref() == Some(&fix)
            && i.kind
                == crate::issue::IssueKind::GameSetupMissing {
                    setup: "loaders.loader".to_owned(),
                    name: "Loader".to_owned(),
                }),
        "{issues:?}"
    );
}

#[tokio::test]
async fn a_setup_has_to_be_one_the_game_has() {
    let tmp = tempfile::tempdir().unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .deployer(NoDeployer)
        .extension(Ext(String::new()))
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "none")).unwrap();
    pw.set_game_path("my-game", tmp.path()).unwrap();
    // the extension isn't on for it
    assert!(pw.game_setups("my-game").unwrap().is_empty());
    assert!(pw.set_up_game("my-game", None, None).await.is_err());
    assert!(
        pw.set_up_game("my-game", Some("loaders.loader"), None)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_profile_that_picks_another_version_switches_to_it() {
    let url = serve_versions(&["1", "2"]);
    let tmp = tempfile::tempdir().unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .deployer(NoDeployer)
        .extension(Ext(url))
        .open()
        .unwrap();
    pw.add_game(game()).unwrap();
    let path = tmp.path().join("game");
    fs::create_dir_all(&path).unwrap();
    pw.set_game_path("my-game", &path).unwrap();
    let newest = pw.create_profile("my-game", "newest").unwrap();
    let older = pw.create_profile("my-game", "older").unwrap();
    // spelled another way than the loader says it
    pw.set_env(&older, "loader", Some("v1")).unwrap();

    let values = pw.env_values(&older, "loader").await.unwrap().unwrap();
    let values: Vec<&str> = values.iter().map(|v| v.value.as_str()).collect();
    assert_eq!(values, ["2", "1"]);

    pw.set_up_game("my-game", None, None).await.unwrap();
    pw.apply(&pw.plan_deploy(&newest).await.unwrap()).unwrap();

    let fix = Fix::SetUpGame {
        game: "my-game".to_owned(),
        setup: "loaders.loader".to_owned(),
        name: "Loader".to_owned(),
        version: Some("v1".to_owned()),
    };
    let e = pw.plan_deploy(&older).await.unwrap_err();
    assert_eq!(e.fix(), Some(fix.clone()));
    // it isn't the one deployed, so it's for deploying to ask
    assert!(
        pw.issues(&older)
            .unwrap()
            .iter()
            .all(|i| i.fix.as_ref() != Some(&fix))
    );

    let done = pw
        .set_up_game("my-game", Some("loaders.loader"), Some("v1"))
        .await
        .unwrap();
    assert_eq!(done.version, "1");
    assert_eq!(fs::read_to_string(path.join("loader.dll")).unwrap(), "1");
    pw.apply(&pw.plan_deploy(&older).await.unwrap()).unwrap();
    // the newest put back under it, while it's the one deployed
    pw.set_up_game("my-game", None, None).await.unwrap();
    assert!(
        pw.issues(&older)
            .unwrap()
            .iter()
            .any(|i| i.fix.as_ref() == Some(&fix)
                && i.kind
                    == crate::issue::IssueKind::GameSetupVersion {
                        setup: "loaders.loader".to_owned(),
                        name: "Loader".to_owned(),
                        installed: "2".to_owned(),
                        wanted: "v1".to_owned(),
                    }),
    );
    // one that doesn't pick takes whichever's there
    pw.apply(&pw.plan_deploy(&newest).await.unwrap()).unwrap();
}

/// An installer that notes it ran, and fails if `fail` is in the folder.
#[cfg(unix)]
const INSTALLER: &str = r#"#!/bin/sh
if [ -e fail ]; then echo "it went wrong" >&2; exit 3; fi
echo "$@" > installed
"#;

#[cfg(unix)]
#[test]
fn the_installer_runs_in_the_games_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("game");
    fs::create_dir_all(&path).unwrap();
    let archive = tmp.path().join("setup.zip");
    // made executable even though the zip doesn't say so
    fs::write(&archive, zip(&[("install.sh", INSTALLER, false)])).unwrap();
    let plan = Install {
        version: "1".to_owned(),
        url: String::new(),
        size: None,
        prefix: String::new(),
        remove: Vec::new(),
        run: Some(Run {
            program: rel("install.sh"),
            args: vec!["--now".to_owned()],
            log: Some(rel("install.log")),
        }),
    };
    install_into(&path, &archive, &plan, "Loader", None).unwrap();
    assert_eq!(
        fs::read_to_string(path.join("installed")).unwrap(),
        "--now\n"
    );

    fs::write(path.join("fail"), "").unwrap();
    let e = install_into(&path, &archive, &plan, "Loader", None)
        .unwrap_err()
        .to_string();
    assert!(e.contains("it went wrong"), "{e}");
    assert!(e.contains("install.log"), "{e}");
}
