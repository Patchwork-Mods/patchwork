use std::io::{Cursor, Write};

use zip::write::SimpleFileOptions;

use super::*;

fn jar(dir: &Path, entries: &[(&str, &str)]) -> std::path::PathBuf {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in entries {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    let path = dir.join("mod.jar");
    std::fs::write(&path, zip.finish().unwrap().into_inner()).unwrap();
    path
}

fn info(name: &str, version: &str) -> JarInfo {
    JarInfo {
        name: Some(name.to_owned()),
        version: Some(version.to_owned()),
    }
}

#[test]
fn fabric_and_quilt_mods_say_what_they_are() {
    let dir = tempfile::tempdir().unwrap();
    let fabric = jar(
        dir.path(),
        &[(
            "fabric.mod.json",
            r#"{"schemaVersion": 1, "id": "sodium", "name": "Sodium", "version": "0.6.13+mc1.21.1"}"#,
        )],
    );
    assert_eq!(read(&fabric), info("Sodium", "0.6.13+mc1.21.1"));

    let quilt = jar(
        dir.path(),
        &[(
            "quilt.mod.json",
            r#"{"quilt_loader": {"id": "qsl", "version": "10.0.0", "metadata": {"name": "QSL"}}}"#,
        )],
    );
    assert_eq!(read(&quilt), info("QSL", "10.0.0"));
}

#[test]
fn forge_mods_say_what_they_are_with_their_manifest() {
    let dir = tempfile::tempdir().unwrap();
    let mods_toml = r#"
        modLoader = "javafml"
        loaderVersion = "[47,)"
        [[mods]]
        modId = "jei"
        displayName = "Just Enough Items"
        version = "${file.jarVersion}"
        [[mods]]
        modId = "bundled"
        displayName = "Bundled"
        version = "1.0"
    "#;
    let forge = jar(
        dir.path(),
        &[
            ("META-INF/mods.toml", mods_toml),
            (
                "META-INF/MANIFEST.MF",
                "Manifest-Version: 1.0\r\nImplementation-Version: 15.20.0.106\r\n",
            ),
        ],
    );
    assert_eq!(read(&forge), info("Just Enough Items", "15.20.0.106"));

    let neoforge = jar(
        dir.path(),
        &[(
            "META-INF/neoforge.mods.toml",
            "[[mods]]\nmodId = \"x\"\ndisplayName = \"X\"\nversion = \"2.1\"\n",
        )],
    );
    assert_eq!(read(&neoforge), info("X", "2.1"));
}

#[test]
fn placeholders_and_other_files_say_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let dev = jar(
        dir.path(),
        &[(
            "fabric.mod.json",
            r#"{"id": "x", "name": "X", "version": "${version}"}"#,
        )],
    );
    assert_eq!(
        read(&dev),
        JarInfo {
            name: Some("X".to_owned()),
            version: None
        }
    );
    let not_a_zip = dir.path().join("plain.jar");
    std::fs::write(&not_a_zip, "not a zip").unwrap();
    assert_eq!(read(&not_a_zip), JarInfo::default());
}
