use patchwork_core::ext::testing::TestGame;
use patchwork_core::fix::Fix;
use patchwork_core::issue::{Issue, IssueKind, Severity};

use super::*;
use crate::Minecraft;
use crate::clashes::tests::{Rules, fabric_mod, jar};

/// The `minecraft.needs` issues.
fn needs(t: &TestGame) -> Vec<Issue> {
    t.issues()
        .unwrap()
        .into_iter()
        .filter(|i| matches!(&i.kind, IssueKind::Check { id, .. } if id == "minecraft.needs"))
        .collect()
}

/// A NeoForge `neoforge.mods.toml` for mod `id`, needing `needs`.
fn neoforge_mod(id: &str, needs: &[&str]) -> String {
    let mut toml = format!("[[mods]]\nmodId = \"{id}\"\nversion = \"1.0\"\n");
    for need in needs {
        toml += &format!(
            "[[dependencies.{id}]]\nmodId = \"{need}\"\ntype = \"required\"\nside = \"BOTH\"\n"
        );
    }
    toml
}

#[test]
fn mods_a_jar_needs_that_arent_there_are_errors_with_a_fix() {
    let dir = tempfile::tempdir().unwrap();
    let artifice = jar(
        dir.path(),
        "artifice",
        &[
            (
                "META-INF/neoforge.mods.toml",
                &neoforge_mod(
                    "irons_artifice",
                    &["neoforge", "minecraft", "geckolib", "irons_lib", "bundled"],
                ),
            ),
            // what Fabric needs doesn't count on NeoForge
            (
                "fabric.mod.json",
                &fabric_mod(
                    "irons_artifice",
                    "1.0",
                    r#", "depends": {"fabric-api": "*"}"#,
                ),
            ),
        ],
    );
    let bundled = jar(
        dir.path(),
        "bundled",
        &[("META-INF/neoforge.mods.toml", &neoforge_mod("bundled", &[]))],
    );
    let bundled = std::fs::read(bundled).unwrap();
    // carries a library inside it, which counts as there
    let artifice_with = {
        use std::io::Write;
        let path = dir.path().join("artifice-with.jar");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        let mut from = zip::ZipArchive::new(std::fs::File::open(&artifice).unwrap()).unwrap();
        for i in 0..from.len() {
            zip.raw_copy_file(from.by_index(i).unwrap()).unwrap();
        }
        zip.start_file("META-INF/jarjar/bundled-1.0.jar", options)
            .unwrap();
        zip.write_all(&bundled).unwrap();
        zip.finish().unwrap();
        path
    };
    let geckolib = jar(
        dir.path(),
        "geckolib",
        &[(
            "META-INF/neoforge.mods.toml",
            &neoforge_mod("geckolib", &[]),
        )],
    );
    let t = TestGame::builtin("minecraft")
        .extension(Minecraft)
        .builder(|b| b.deployer(Rules))
        .mod_from_dir("Iron's Arms 'n Artifice", &artifice_with)
        .mod_from_dir("GeckoLib", &geckolib);
    // Fabric, the default, reads the jar's fabric.mod.json
    let found = needs(&t);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].message.contains("`fabric-api`"),
        "{}",
        found[0].message
    );

    t.patchwork()
        .set_env(t.profile(), "loader", Some("neoforge"))
        .unwrap();
    let found = needs(&t);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].severity, Severity::Error);
    assert_eq!(found[0].mods, ["Iron's Arms 'n Artifice"]);
    assert_eq!(
        found[0].message,
        "Iron's Arms 'n Artifice needs `irons_lib`, which isn't in the profile; \
         the mod loader won't start the game without it"
    );
    assert_eq!(
        found[0].fix,
        Some(Fix::AddNeeded {
            id: "irons_lib".to_owned(),
            mods: vec!["Iron's Arms 'n Artifice".to_owned()],
            found: None,
        })
    );
    assert_eq!(
        found[0].other_fixes,
        [Fix::NotNeeded {
            id: "irons_lib".to_owned(),
            mods: vec!["Iron's Arms 'n Artifice".to_owned()],
        }]
    );

    // what each jar goes by is remembered, to find it by when another
    // profile's mods need it: not the jars it carries, nor the loader
    let known = t.patchwork().paths().cache.join("mod-ids/minecraft.json");
    let known: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(known).unwrap()).unwrap();
    let known = known.as_object().unwrap();
    let mut ids: Vec<&str> = known.keys().map(String::as_str).collect();
    ids.sort_unstable();
    assert_eq!(ids, ["geckolib", "irons_artifice"]);
    assert_eq!(known["geckolib"][0]["id"], "GeckoLib");

    // the user says the game has it some other way: it isn't pointed out
    // for that mod again, until they say it might be needed after all
    let pw = t.patchwork();
    let changed = pw
        .set_not_needed(t.profile(), "irons_lib", &[], true)
        .unwrap();
    assert_eq!(changed.len(), 1);
    assert!(needs(&t).is_empty());
    let changed = pw
        .set_not_needed(t.profile(), "irons_lib", &[], false)
        .unwrap();
    assert_eq!(changed.len(), 1);
    assert_eq!(needs(&t).len(), 1);
    assert!(pw.load_profile(t.profile()).unwrap().not_needed.is_empty());
}

#[test]
fn quilt_and_neoforge_read_fabric_and_forge_jars() {
    let fabric =
        [crate::clashes::fabric(&fabric_mod("a", "1", r#", "depends": {"b": "*"}"#)).unwrap()];
    assert_eq!(fabric[0].needs, ["b"]);
    assert_eq!(read_by("quilt", &fabric).count(), 1);
    assert_eq!(read_by("neoforge", &fabric).count(), 0);
    assert_eq!(read_by("vanilla", &fabric).count(), 0);
}
