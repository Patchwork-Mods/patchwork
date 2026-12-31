//! Celeste's Everest setup, ported to WebAssembly (`wasm/celeste`): its
//! status has to agree with the built-in one (`patchwork-celeste`), and its
//! plan and versions are checked with a fake [`Fetch`], since the built-in
//! one fetches straight from the internet.

use std::fs;
use std::sync::{Arc, Mutex, OnceLock};

use async_trait::async_trait;
use patchwork_core::action::Fetch;
use patchwork_core::deploy::Os;
use patchwork_core::game::GameDef;
use patchwork_core::game_setup::{GameSetup, GameSetupContext, Install, Installed, Run};
use patchwork_core::relpath::RelPath;
use patchwork_core::{Error, Result};

use super::WasmExtension;
use super::fetch::allowed;
use super::setup::WasmGameSetup;
use super::tests::component;

const VERSIONS: &str = "https://maddie480.ovh/celeste/everest-versions?supportsNativeBuilds=true";
const MIRROR: &str = "https://everestapi.github.io/updatermirror/everest_versions.json";

/// As maddie480.ovh/celeste/everest-versions has them, newest first.
const BUILDS: &str = r#"[
  {"date": "2026-11-30T00:00:00Z", "version": 6746, "branch": "dev", "isNative": true,
   "mainDownload": "https://dev.azure.com/dev.zip", "mainFileSize": 1, "author": "a"},
  {"date": "2026-11-01T00:00:00Z", "version": 6722, "branch": "stable", "isNative": true,
   "mainDownload": "https://github.com/EverestAPI/Everest/releases/download/stable-1.6722.0/main.zip",
   "mainFileSize": 2},
  {"date": "2022-01-01T00:00:00Z", "version": 4449, "branch": "stable", "isNative": false,
   "mainDownload": "https://example.org/old.zip"}
]"#;

/// Answers with [`BUILDS`], except for the URLs in `down`, and notes what
/// it was asked for.
#[derive(Default)]
struct FakeFetch {
    down: Vec<&'static str>,
    asked: Mutex<Vec<String>>,
}

#[async_trait]
impl Fetch for FakeFetch {
    async fn fetch(&self, url: &str) -> Result<(Vec<u8>, Option<String>)> {
        self.asked.lock().unwrap().push(url.to_owned());
        if self.down.contains(&url) {
            return Err(Error::invalid(format!("{url} is down")));
        }
        Ok((BUILDS.as_bytes().to_vec(), None))
    }
}

fn loaded() -> &'static WasmExtension {
    static LOADED: OnceLock<WasmExtension> = OnceLock::new();
    LOADED.get_or_init(|| WasmExtension::load(&component("celeste")).unwrap())
}

fn everest(fetch: Arc<FakeFetch>) -> WasmGameSetup {
    let ext = loaded();
    WasmGameSetup::new(ext.inner.clone(), ext.hooks.game_setups[0].clone(), fetch)
}

fn def() -> GameDef {
    toml::from_str(
        r#"
        schema = 1
        id = "celeste"
        name = "Celeste"
        [deployer]
        kind = "rules"
        "#,
    )
    .unwrap()
}

fn ctx<'a>(
    def: &'a GameDef,
    config: &'a toml::Table,
    path: &'a std::path::Path,
) -> GameSetupContext<'a> {
    GameSetupContext {
        game: def,
        config,
        path,
        os: Os::Linux,
        wine: false,
    }
}

fn utf16(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// Something like a .NET assembly, as `patchwork-celeste`'s tests make.
fn assembly(strings: &[&str], user: &[&str]) -> Vec<u8> {
    let mut bytes = b"MZ\x90\0....BSJB....".to_vec();
    for s in strings {
        bytes.extend_from_slice(s.as_bytes());
        bytes.push(0);
    }
    for s in user {
        bytes.push((s.len() * 2 + 1) as u8);
        bytes.extend(utf16(s));
        bytes.push(0);
    }
    bytes
}

fn rel(path: &str) -> RelPath {
    RelPath::new(path).unwrap()
}

#[test]
fn loads_and_says_what_it_registers() {
    let ext = loaded();
    assert_eq!(ext.id, "celeste");
    let [info] = &ext.hooks.game_setups[..] else {
        panic!("one game setup: {:?}", ext.hooks.game_setups);
    };
    assert_eq!(info.name, "everest");
    let setup = everest(Arc::default());
    assert_eq!(setup.name(), "Everest");
    assert_eq!(
        setup.page().as_deref(),
        Some("https://everestapi.github.io/")
    );
    assert_eq!(setup.version_axis(), Some("everest"));
    assert_eq!(ext.hooks.hosts, ["maddie480.ovh", "everestapi.github.io"]);
}

#[test]
fn status_agrees_with_the_built_in_one() {
    let dir = tempfile::tempdir().unwrap();
    let def = def();
    let config = toml::Table::new();
    let ctx = ctx(&def, &config, dir.path());
    let built_in = patchwork_celeste::Everest::default();
    let wasm = everest(Arc::default());
    let same = |expected: Option<Installed>| {
        let ours = wasm.status(&ctx);
        let theirs = built_in.status(&ctx);
        match expected {
            Some(expected) => {
                assert_eq!(ours.unwrap(), expected);
                assert_eq!(theirs.unwrap(), expected);
            }
            None => {
                let (ours, theirs) = (ours.unwrap_err(), theirs.unwrap_err());
                assert!(
                    ours.to_string().contains(&theirs.to_string()),
                    "{ours} | {theirs}"
                );
            }
        }
    };
    // neither file: not Celeste's folder
    same(None);
    fs::write(
        dir.path().join("Celeste.dll"),
        assembly(&["Celeste.Mod"], &["1.6722.0"]),
    )
    .unwrap();
    same(Some(Installed::Present {
        version: Some("1.6722.0".to_owned()),
    }));
    // Everest's native launcher on Windows: still the dll
    fs::write(dir.path().join("Celeste.exe"), b"MZ native launcher").unwrap();
    same(Some(Installed::Present {
        version: Some("1.6722.0".to_owned()),
    }));
    // Steam putting the game back as it came
    fs::write(dir.path().join("Celeste.exe"), assembly(&["Celeste"], &[])).unwrap();
    same(Some(Installed::Missing));
    // and Everest again, as a build without a version it can read
    fs::write(
        dir.path().join("Celeste.exe"),
        assembly(&["Celeste.Mod", "Everest"], &["dev build"]),
    )
    .unwrap();
    same(Some(Installed::Present { version: None }));
}

#[tokio::test]
async fn plans_the_newest_stable_build_from_the_mirror_if_need_be() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("Celeste.exe"), assembly(&["Celeste"], &[])).unwrap();
    // a backup from an older Everest that Steam undid
    fs::create_dir(dir.path().join("orig")).unwrap();
    let def = def();
    let config = toml::Table::new();
    let ctx = ctx(&def, &config, dir.path());
    let fetch = Arc::new(FakeFetch {
        down: vec![VERSIONS],
        ..FakeFetch::default()
    });
    let setup = everest(fetch.clone());
    let install = setup.plan(&ctx, None).await.unwrap();
    assert_eq!(
        install,
        Install {
            version: "1.6722.0".to_owned(),
            url: "https://github.com/EverestAPI/Everest/releases/download/stable-1.6722.0/main.zip"
                .to_owned(),
            size: Some(2),
            prefix: "main/".to_owned(),
            remove: vec![rel("orig")],
            run: Some(Run {
                program: rel("MiniInstaller-linux"),
                args: Vec::new(),
                log: Some(rel("miniinstaller-log.txt")),
            }),
        }
    );
    assert_eq!(*fetch.asked.lock().unwrap(), [VERSIONS, MIRROR]);
}

#[tokio::test(flavor = "multi_thread")]
async fn plans_a_picked_build_on_any_runtime() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("Celeste.dll"),
        assembly(&["Celeste.Mod"], &["1.6722.0"]),
    )
    .unwrap();
    fs::create_dir(dir.path().join("orig")).unwrap();
    let def = def();
    let config = toml::Table::new();
    let mut ctx = ctx(&def, &config, dir.path());
    ctx.os = Os::Windows;
    let setup = everest(Arc::default());
    let install = setup.plan(&ctx, Some("6746")).await.unwrap();
    assert_eq!(install.version, "1.6746.0");
    assert_eq!(install.url, "https://dev.azure.com/dev.zip");
    // Everest's there, so its backup is what MiniInstaller patches from
    assert!(install.remove.is_empty());
    assert_eq!(install.run.unwrap().program, rel("MiniInstaller-win64.exe"));
    let old = setup.plan(&ctx, Some("1.4449.0")).await.unwrap_err();
    assert!(old.to_string().contains("moved to .NET"), "{old}");
}

#[tokio::test]
async fn wine_is_refused_before_fetching() {
    let dir = tempfile::tempdir().unwrap();
    let def = def();
    let config = toml::Table::new();
    let mut ctx = ctx(&def, &config, dir.path());
    ctx.wine = true;
    let fetch = Arc::new(FakeFetch::default());
    let err = everest(fetch.clone()).plan(&ctx, None).await.unwrap_err();
    assert!(err.to_string().contains("Wine or Proton"), "{err}");
    assert!(fetch.asked.lock().unwrap().is_empty());
}

#[tokio::test]
async fn versions_are_worded_by_the_extension() {
    let dir = tempfile::tempdir().unwrap();
    let def = def();
    let config: toml::Table = toml::from_str(r#"branch = "dev""#).unwrap();
    let ctx = ctx(&def, &config, dir.path());
    let values = everest(Arc::default()).versions(&ctx).await.unwrap();
    let values: Vec<(&str, Option<&str>)> = values
        .iter()
        .map(|v| (v.value.as_str(), v.note.as_deref()))
        .collect();
    assert_eq!(
        values,
        [
            ("1.6746.0", Some("dev, newest")),
            ("1.6722.0", Some("stable")),
        ]
    );
}

#[test]
fn a_version_is_its_build_number() {
    let setup = everest(Arc::default());
    assert!(setup.is_version("1.6722.0", "6722"));
    assert!(setup.is_version("1.6722.0", "1.6722.0-azure-1a2b3"));
    assert!(!setup.is_version("1.6746.0", "1.6722.0"));
}

#[test]
fn fetches_only_from_the_hosts_it_names() {
    let hosts = ["maddie480.ovh".to_owned()];
    assert!(allowed(&hosts, "https://maddie480.ovh/celeste/x").is_ok());
    assert!(allowed(&hosts, "https://MADDIE480.ovh/").is_ok());
    assert!(allowed(&hosts, "http://cdn.maddie480.ovh/").is_ok());
    assert!(allowed(&hosts, "https://evilmaddie480.ovh/").is_err());
    assert!(allowed(&hosts, "https://maddie480.ovh.evil.com/").is_err());
    assert!(allowed(&hosts, "file:///etc/passwd").is_err());
    assert!(allowed(&hosts, "not a url").is_err());
}
