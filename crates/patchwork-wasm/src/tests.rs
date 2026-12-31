//! The HELLDIVERS 2 extension, ported to WebAssembly (`wasm/helldivers`),
//! run through the same scenarios as the built-in one
//! (`patchwork-helldivers`), which has to give the same deploys, warnings
//! and issues. The components are built first, which needs the
//! `wasm32-wasip2` target (the dev shell has it). The Celeste port's tests
//! are in `celeste_tests`, the FTL port's in `ftl_tests`, and the ModLinks
//! port's in `modlinks_tests`. `limits_tests` stop a component that
//! never finishes (`wasm/runaway`).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, OnceLock};

use patchwork_core::ext::testing::TestGame;
use patchwork_core::ext::{Extension, Registrar, StateOf};

use super::WasmExtension;

const A: &str = "9ba626afa44a3aa3";
const B: &str = "2e24ba9dd702da5c";
const PARTS: [&str; 3] = ["", ".gpu_resources", ".stream"];

/// The components in `wasm/`, built once for all the tests, by package
/// name.
pub(super) fn component(name: &str) -> PathBuf {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    let dir = BUILT.get_or_init(|| {
        let wasm = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../wasm");
        let target = wasm.join("target");
        let status = Command::new(env!("CARGO"))
            .args([
                "build",
                "--release",
                "--locked",
                "--target",
                "wasm32-wasip2",
            ])
            .args([
                "-p",
                "helldivers",
                "-p",
                "celeste",
                "-p",
                "ftl",
                "-p",
                "modlinks",
                "-p",
                "runaway",
            ])
            .arg("--manifest-path")
            .arg(wasm.join("Cargo.toml"))
            .arg("--target-dir")
            .arg(&target)
            .env_remove("RUSTFLAGS")
            .env_remove("CARGO_ENCODED_RUSTFLAGS")
            .status()
            .expect("cargo runs");
        assert!(
            status.success(),
            "building wasm/ failed; it needs the wasm32-wasip2 target"
        );
        target.join("wasm32-wasip2/release")
    });
    dir.join(format!("{name}.wasm"))
}

/// The loaded component, shared by the tests (loading compiles it).
#[derive(Clone)]
struct Shared(Arc<WasmExtension>);

impl Extension for Shared {
    fn id(&self) -> &'static str {
        self.0.id()
    }

    fn state_version(&self) -> u32 {
        self.0.state_version()
    }

    fn register(&self, ext: &mut Registrar<'_>) {
        self.0.register(ext)
    }
}

fn wasm() -> Shared {
    static LOADED: OnceLock<Shared> = OnceLock::new();
    LOADED
        .get_or_init(|| {
            Shared(Arc::new(
                WasmExtension::load(&component("helldivers")).unwrap(),
            ))
        })
        .clone()
}

/// A mod's three files for patch `n` of `archive`, in `folder`.
fn patch(folder: &str, archive: &str, n: u32) -> Vec<(String, Vec<u8>)> {
    PARTS
        .iter()
        .map(|part| {
            let path = format!("{folder}{archive}.patch_{n}{part}");
            let contents = path.clone().into_bytes();
            (path, contents)
        })
        .collect()
}

/// What a scenario comes to, to compare.
#[derive(Debug, PartialEq)]
struct Outcome {
    /// Each placed file, by whom, and what's there after deploying.
    placed: Vec<(String, Option<String>, String)>,
    warnings: Vec<String>,
    /// Issues' messages and mods.
    issues: Vec<(String, Vec<String>)>,
}

fn outcome(t: &TestGame) -> Outcome {
    let plan = t.deploy().unwrap();
    let placed = plan
        .placed()
        .into_iter()
        .map(|path| {
            let by = plan.placed_by(&path).map(str::to_owned);
            let contents = t.read(&path).unwrap();
            (path, by, contents)
        })
        .collect();
    let mut warnings = plan.warnings().to_vec();
    warnings.sort();
    let mut issues: Vec<_> = t
        .issues()
        .unwrap()
        .into_iter()
        .map(|i| (i.message, i.mods))
        .collect();
    issues.sort();
    Outcome {
        placed,
        warnings,
        issues,
    }
}

/// Sets the same game up with the built-in extension and the ported one,
/// runs `then` on each, and checks they come out the same. Returns the
/// ported one's outcome.
fn same(setup: impl Fn(TestGame) -> TestGame, then: impl Fn(&TestGame) -> Outcome) -> Outcome {
    let native =
        setup(TestGame::builtin("helldivers-2").extension(patchwork_helldivers::Helldivers));
    let ported = setup(TestGame::builtin("helldivers-2").extension(wasm()));
    let ported = then(&ported);
    assert_eq!(then(&native), ported);
    ported
}

#[test]
fn loads_and_says_what_it_registers() {
    let ext = wasm();
    assert_eq!(ext.id(), "helldivers");
    assert_eq!(ext.0.hooks.deployers, ["helldivers"]);
    assert_eq!(ext.0.hooks.checks, ["variants"]);
    assert_eq!(ext.0.hooks.transforms, ["manifest"]);
}

#[test]
fn numbers_mods_in_load_order() {
    let o = same(
        |g| {
            g.mod_files("First", patch("", A, 0)).mod_files(
                "Second",
                patch("Second/", A, 0)
                    .into_iter()
                    .chain(patch("Second/", B, 0)),
            )
        },
        outcome,
    );
    assert_eq!(o.placed.len(), 9);
    assert!(o.placed.contains(&(
        format!("data/{A}.patch_1.stream"),
        Some("Second".to_owned()),
        format!("Second/{A}.patch_0.stream")
    )));
    assert!(o.warnings.is_empty(), "{:?}", o.warnings);
}

#[test]
fn carries_on_after_the_games_own_patches() {
    let o = same(
        |g| {
            g.game_file(&format!("data/{A}.patch_0"), b"the game's")
                .mod_files("Mod", patch("", A, 0))
        },
        outcome,
    );
    assert_eq!(o.placed[0].0, format!("data/{A}.patch_1"));
}

#[test]
fn builds_empty_parts() {
    let o = same(
        |g| {
            g.mod_files(
                "Partial",
                [
                    (format!("{A}.patch_0"), b"patch".to_vec()),
                    ("readme.txt".to_owned(), b"hi".to_vec()),
                ],
            )
        },
        outcome,
    );
    assert_eq!(
        o.placed[2],
        (
            format!("data/{A}.patch_0.stream"),
            Some("Partial".to_owned()),
            String::new()
        )
    );
}

#[test]
fn warns_in_the_extensions_words() {
    let o = same(
        |g| {
            g.mod_files("Empty", [("readme.txt", b"hi")]).mod_files(
                "Variants",
                patch("Red/", A, 0).into_iter().chain(patch("Blue/", A, 0)),
            )
        },
        outcome,
    );
    assert!(
        o.warnings
            .iter()
            .any(|w| w.starts_with("Empty has no patch files")),
        "{:?}",
        o.warnings
    );
    let variants = "In Variants, the folders “Blue” and “Red” change the same game files, so they're probably versions to choose between, but the mod has no manifest.json to choose with. All of them are deployed, and “Red” wins where they clash; the mod's page may say which to use.";
    assert!(
        o.issues
            .contains(&(variants.to_owned(), vec!["Variants".to_owned()])),
        "{:?}",
        o.issues
    );
}

fn with_manifest(g: TestGame) -> TestGame {
    let manifest = r#"{
        "Version": 1,
        "Name": "Units Remastered",
        "Options": [
            {
                "Name": "Bots",
                "Include": ["Bots"],
                "SubOptions": [
                    { "Name": "Standard Mix", "Include": ["Bots/Standard Mix"] },
                    { "Name": "TF2 Mix", "Include": ["Bots\\TF2 Mix"] }
                ]
            },
            { "Name": "Bugs", "Include": ["Bugs"] }
        ]
    }"#;
    g.mod_files(
        "Units",
        [("manifest.json".to_owned(), manifest.as_bytes().to_vec())]
            .into_iter()
            .chain(patch("Bots/Standard Mix/", A, 0))
            .chain(patch("Bots/TF2 Mix/", A, 0))
            .chain(patch("Bugs/", A, 0))
            .chain(patch("Bugs/", B, 0)),
    )
}

#[test]
fn a_manifest_picks_the_first_of_everything() {
    let o = same(with_manifest, outcome);
    assert_eq!(o.placed.len(), 9);
    assert_eq!(o.placed[3].2, format!("Bots/Standard Mix/{A}.patch_0"));
    assert!(o.issues.is_empty(), "{:?}", o.issues);
}

#[test]
fn a_manifest_uses_saved_picks() {
    let o = same(with_manifest, |t| {
        let saved: toml::Table = toml::from_str(
            r#"
            off = ["Bugs"]
            picks = { Bots = "TF2 Mix" }
            "#,
        )
        .unwrap();
        t.set_ext_state("helldivers", StateOf::Mod("Units"), &saved)
            .unwrap();
        outcome(t)
    });
    assert_eq!(o.placed.len(), 3);
    assert_eq!(o.placed[0].2, format!("Bots/TF2 Mix/{A}.patch_0"));
}

#[test]
fn reordering_renumbers() {
    same(
        |g| {
            g.mod_files("First", patch("", A, 0))
                .mod_files("Second", patch("Second/", A, 0))
        },
        |t| {
            outcome(t);
            t.patchwork()
                .reorder_mods(t.profile(), &["Second".to_owned(), "First".to_owned()])
                .unwrap();
            outcome(t)
        },
    );
}

#[test]
fn a_file_that_is_not_a_component_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("broken.wasm");
    std::fs::write(&path, b"not wasm").unwrap();
    let loaded = WasmExtension::load_all(dir.path());
    assert_eq!(loaded.len(), 1);
    assert!(loaded[0].is_err());
}

#[test]
fn keeps_what_it_compiles() {
    let dir = tempfile::tempdir().unwrap();
    let compiled = dir.path().join("compiled");
    let path = component("helldivers");
    let first = WasmExtension::load_with(&path, Some(&compiled)).unwrap();
    let kept: Vec<_> = std::fs::read_dir(&compiled).unwrap().flatten().collect();
    assert_eq!(kept.len(), 1);
    assert!(kept[0].file_name().to_string_lossy().ends_with(".cwasm"));

    // loaded again from what was kept, it's the same extension
    let second = WasmExtension::load_with(&path, Some(&compiled)).unwrap();
    assert_eq!(first.id(), second.id());
    assert_eq!(first.hooks.deployers, second.hooks.deployers);

    // a broken one is compiled again, and replaced
    std::fs::write(kept[0].path(), b"junk").unwrap();
    WasmExtension::load_with(&path, Some(&compiled)).unwrap();
    assert_ne!(std::fs::read(kept[0].path()).unwrap(), b"junk");
}
