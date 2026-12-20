use std::io::Write;
use std::path::{Path, PathBuf};

use patchwork_core::deploy::{DeployContext, Deployer, DesiredState};
use patchwork_core::ext::testing::TestGame;
use patchwork_core::fix::Fix;
use patchwork_core::issue::{IssueKind, Severity};
use zip::write::SimpleFileOptions;

use super::*;
use crate::Minecraft;

/// Writes a jar at `dir/<name>.jar` holding `files`.
pub(crate) fn jar(dir: &Path, name: &str, files: &[(&str, &str)]) -> PathBuf {
    let path = dir.join(format!("{name}.jar"));
    let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
    for (name, text) in files {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    path
}

/// Stands in for Minecraft's `rules` deployer, which isn't in this crate.
pub(crate) struct Rules;

impl Deployer for Rules {
    fn kind(&self) -> &str {
        "rules"
    }

    fn plan(
        &self,
        _: &DeployContext<'_>,
        _: &[InstalledMod],
    ) -> patchwork_core::Result<DesiredState> {
        Ok(DesiredState {
            placements: Vec::new(),
            warnings: Vec::new(),
        })
    }
}

pub(crate) fn fabric_mod(id: &str, version: &str, extra: &str) -> String {
    format!(r#"{{"schemaVersion": 1, "id": "{id}", "version": "{version}"{extra}}}"#)
}

#[test]
fn reads_what_each_loader_says() {
    let meta = fabric(&fabric_mod(
        "iris",
        "1.7.0+mc1.21",
        r#", "provides": ["oculus"], "breaks": {"optifabric": "*", "sodium": ["<0.5", ">=0.7"]}, "conflicts": {"old": ">=1 <2"}"#,
    ))
    .unwrap();
    assert_eq!(meta.ids, ["iris", "oculus"]);
    assert_eq!(meta.version.as_deref(), Some("1.7.0+mc1.21"));
    assert_eq!(
        meta.against,
        [
            Against {
                id: "optifabric".to_owned(),
                versions: Versions::Any,
                hard: true
            },
            Against {
                id: "sodium".to_owned(),
                versions: Versions::Predicates(vec!["<0.5".to_owned(), ">=0.7".to_owned()]),
                hard: true
            },
            Against {
                id: "old".to_owned(),
                versions: Versions::Predicates(vec![">=1 <2".to_owned()]),
                hard: false
            },
        ]
    );
    // a version the build didn't fill in isn't one
    assert_eq!(
        fabric(&fabric_mod("x", "${version}", "")).unwrap().version,
        None
    );

    let meta = quilt(
        r#"{"quilt_loader": {"id": "q", "version": "2.0", "provides": [{"id": "p"}],
            "breaks": ["a", {"id": "org.example:b", "versions": ">=1.0"}, {"id": "c", "unless": "d"}]}}"#,
    )
    .unwrap();
    assert_eq!(meta.ids, ["q", "p"]);
    let ids: Vec<&str> = meta.against.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(ids, ["a", "b"]);

    let metas = forge(
        r#"
        [[mods]]
        modId = "embeddium"
        version = "${file.jarVersion}"
        [[dependencies.embeddium]]
        modId = "rubidium"
        type = "incompatible"
        [[dependencies.embeddium]]
        modId = "oldthing"
        type = "discouraged"
        versionRange = "[1.0,2.0)"
        [[dependencies.embeddium]]
        modId = "minecraft"
        type = "required"
        versionRange = "[1.20.1]"
        "#,
        Some("Manifest-Version: 1.0\nImplementation-Version: 0.3.31\n"),
        Loader::Forge,
    );
    assert_eq!(metas.len(), 1);
    assert_eq!(metas[0].version.as_deref(), Some("0.3.31"));
    assert_eq!(
        metas[0].against,
        [
            Against {
                id: "rubidium".to_owned(),
                versions: Versions::Any,
                hard: true
            },
            Against {
                id: "oldthing".to_owned(),
                versions: Versions::Maven("[1.0,2.0)".to_owned()),
                hard: false
            },
        ]
    );
}

#[test]
fn versions_match_as_the_loaders_say() {
    let p = |p: &str, v: &str| predicate(p, v);
    assert_eq!(p(">=0.5", "0.5.11"), Some(true));
    assert_eq!(p(">=0.5", "0.4.10"), Some(false));
    assert_eq!(p("<0.5", "0.4.10+mc1.20"), Some(true));
    assert_eq!(p(">=1 <2", "1.9"), Some(true));
    assert_eq!(p(">=1 <2", "2.0"), Some(false));
    assert_eq!(p("1.2.x", "1.2.7"), Some(true));
    assert_eq!(p("1.2.x", "1.3.0"), Some(false));
    assert_eq!(p("~1.2.3", "1.2.9"), Some(true));
    assert_eq!(p("~1.2.3", "1.3.0"), Some(false));
    assert_eq!(p("^1.2", "1.9"), Some(true));
    assert_eq!(p("^1.2", "2.0"), Some(false));
    assert_eq!(p("1.0", "1.0.0"), Some(true));
    assert_eq!(p("<1.0", "1.0-beta.2"), Some(true));
    // can't be told, so not taken for it
    assert_eq!(p(">=1.0", "mc1.20-1.0"), None);
    assert!(!Versions::Predicates(vec![">=1.0".to_owned()]).matches(Some("mc1.20-1.0")));
    assert!(!Versions::Predicates(vec![">=1.0".to_owned()]).matches(None));
    assert!(Versions::Any.matches(None));

    assert_eq!(maven("[1.0,2.0)", "1.5"), Some(true));
    assert_eq!(maven("[1.0,2.0)", "2.0"), Some(false));
    assert_eq!(maven("(,1.0]", "1.0"), Some(true));
    assert_eq!(maven("[1.0]", "1.0.0"), Some(true));
    assert_eq!(maven("[1.0,1.1),[2.0,)", "2.5"), Some(true));
    assert_eq!(maven("[1.0,1.1),[2.0,)", "1.5"), Some(false));
    // a bare version is Maven's "any"
    assert_eq!(maven("1.0", "0.1"), Some(true));
}

#[test]
fn clashing_jars_are_issues_with_fixes() {
    let dir = tempfile::tempdir().unwrap();
    let iris = jar(
        dir.path(),
        "iris",
        &[(
            "fabric.mod.json",
            &fabric_mod(
                "iris",
                "1.7.0",
                r#", "breaks": {"optifabric": "*", "sodium": "<0.5"}, "conflicts": {"oldlib": "*"}"#,
            ),
        )],
    );
    let optifabric = jar(
        dir.path(),
        "optifabric",
        &[("fabric.mod.json", &fabric_mod("optifabric", "1.0", ""))],
    );
    // new enough not to clash
    let sodium = jar(
        dir.path(),
        "sodium",
        &[("fabric.mod.json", &fabric_mod("sodium", "0.5.8", ""))],
    );
    let oldlib = jar(
        dir.path(),
        "oldlib",
        &[("fabric.mod.json", &fabric_mod("oldlib", "3", ""))],
    );
    let t = TestGame::builtin("minecraft")
        .extension(Minecraft)
        .builder(|b| b.deployer(Rules))
        .mod_from_dir("Iris", &iris)
        .mod_from_dir("OptiFabric", &optifabric)
        .mod_from_dir("Sodium", &sodium)
        .mod_from_dir("Old Lib", &oldlib);
    let clashes: Vec<_> = t
        .issues()
        .unwrap()
        .into_iter()
        .filter(|i| matches!(&i.kind, IssueKind::Check { id, .. } if id == "minecraft.clashes"))
        .collect();
    assert_eq!(clashes.len(), 2, "{clashes:?}");
    assert_eq!(clashes[0].severity, Severity::Error);
    assert_eq!(clashes[0].mods, ["Iris", "OptiFabric"]);
    assert_eq!(
        clashes[0].message,
        "`Iris` says it doesn't work with `OptiFabric`; the mod loader won't start the game with both"
    );
    // both are the profile's own, so either can be taken out
    assert_eq!(
        clashes[0].fix,
        Some(Fix::RemoveMods {
            names: vec!["Iris".to_owned()]
        })
    );
    assert_eq!(clashes[0].other_fixes.len(), 1);
    assert_eq!(clashes[1].severity, Severity::Warning);
    assert_eq!(clashes[1].mods, ["Iris", "Old Lib"]);

    // turned off, it's no trouble
    t.set_enabled("OptiFabric", false).unwrap();
    let left = t
        .issues()
        .unwrap()
        .into_iter()
        .filter(|i| matches!(&i.kind, IssueKind::Check { id, .. } if id == "minecraft.clashes"))
        .count();
    assert_eq!(left, 1);
}
