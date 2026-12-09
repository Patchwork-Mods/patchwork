use std::fs;

use patchwork_core::deploy::Os;
use patchwork_core::game::GameDef;
use patchwork_core::game_setup::{GameSetup, GameSetupContext, Installed};

use crate::everest::{
    Build, Everest, build_number, game_assembly, installed_in, mini_installer, newest, picked,
    versions,
};

fn utf16(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// Something like a .NET assembly: its metadata's signature, then `strings`
/// (its string heap) and `user` (its UTF-16 strings).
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

#[test]
fn vanilla_celeste_has_no_everest() {
    let bytes = assembly(&["Celeste", "Celeste.Pico8", "Monocle"], &["1.4.0.0"]);
    assert_eq!(installed_in(&bytes), Installed::Missing);
}

#[test]
fn everest_and_its_version_are_found() {
    let bytes = assembly(
        &["Celeste", "Celeste.Mod", "Everest", "Monocle"],
        &["1.4.0.0", "Everest", "1.6722.0-azure-1a2b3"],
    );
    assert_eq!(
        installed_in(&bytes),
        Installed::Present {
            version: Some("1.6722.0".to_owned())
        }
    );
}

#[test]
fn everest_without_a_version_it_can_read_is_still_there() {
    let bytes = assembly(&["Celeste.Mod", "Everest"], &["dev"]);
    assert_eq!(installed_in(&bytes), Installed::Present { version: None });
}

#[test]
fn a_namespace_inside_everest_isnt_mistaken_for_it() {
    // a mod's own namespace, say, in a vanilla game's strings
    let bytes = assembly(&["Celeste.Mod.Helper"], &[]);
    assert_eq!(installed_in(&bytes), Installed::Missing);
}

#[test]
fn the_assembly_is_the_exe_while_its_a_dotnet_program() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(game_assembly(dir.path()), None);
    fs::write(
        dir.path().join("Celeste.dll"),
        assembly(&["Celeste.Mod"], &[]),
    )
    .unwrap();
    assert_eq!(
        game_assembly(dir.path()),
        Some(dir.path().join("Celeste.dll"))
    );
    // Everest's native launcher on Windows
    fs::write(dir.path().join("Celeste.exe"), b"MZ native launcher").unwrap();
    assert_eq!(
        game_assembly(dir.path()),
        Some(dir.path().join("Celeste.dll"))
    );
    // Steam putting the game back as it came
    fs::write(dir.path().join("Celeste.exe"), assembly(&["Celeste"], &[])).unwrap();
    assert_eq!(
        game_assembly(dir.path()),
        Some(dir.path().join("Celeste.exe"))
    );
}

#[test]
fn status_sees_steam_undoing_everest() {
    let dir = tempfile::tempdir().unwrap();
    let def: GameDef = toml::from_str(
        r#"
        schema = 1
        id = "celeste"
        name = "Celeste"
        [deployer]
        kind = "rules"
        "#,
    )
    .unwrap();
    let config = toml::Table::new();
    let ctx = GameSetupContext {
        game: &def,
        config: &config,
        path: dir.path(),
        os: Os::Linux,
        wine: false,
    };
    let everest = Everest::default();
    assert!(everest.status(&ctx).is_err());
    fs::write(
        dir.path().join("Celeste.dll"),
        assembly(&["Celeste.Mod"], &["1.6722.0"]),
    )
    .unwrap();
    assert!(matches!(
        everest.status(&ctx).unwrap(),
        Installed::Present { .. }
    ));
    fs::write(dir.path().join("Celeste.exe"), assembly(&["Celeste"], &[])).unwrap();
    assert_eq!(everest.status(&ctx).unwrap(), Installed::Missing);
}

/// As maddie480.ovh/celeste/everest-versions has them, newest first.
fn builds() -> Vec<Build> {
    serde_json::from_str(
        r#"[
          {"date": "2026-11-30T00:00:00Z", "version": 6746, "branch": "dev", "isNative": true,
           "mainDownload": "https://dev.azure.com/dev.zip", "mainFileSize": 1, "author": "a", "description": "d",
           "olympusBuildDownload": "", "olympusMetaDownload": "", "commit": "c"},
          {"date": "2026-11-01T00:00:00Z", "version": 6722, "branch": "stable", "isNative": true,
           "mainDownload": "https://github.com/EverestAPI/Everest/releases/download/stable-1.6722.0/main.zip",
           "mainFileSize": 2},
          {"date": "2022-01-01T00:00:00Z", "version": 4449, "branch": "stable", "isNative": false,
           "mainDownload": "https://example.org/old.zip"}
        ]"#,
    )
    .unwrap()
}

#[test]
fn the_newest_dotnet_build_on_the_branch_is_installed() {
    let builds = builds();
    let stable = newest(&builds, "stable").unwrap();
    assert_eq!(stable.version_string(), "1.6722.0");
    assert_eq!(stable.main_file_size, Some(2));
    assert_eq!(newest(&builds, "dev").unwrap().version, 6746);
    assert!(newest(&builds, "beta").is_none());
}

#[test]
fn the_installer_is_the_one_for_this_system() {
    assert_eq!(mini_installer(Os::Linux), "MiniInstaller-linux");
    assert_eq!(mini_installer(Os::Macos), "MiniInstaller-osx");
    assert!(mini_installer(Os::Windows).starts_with("MiniInstaller-win"));
}

#[test]
fn a_version_is_its_build_number() {
    assert_eq!(build_number("1.6722.0"), Some(6722));
    assert_eq!(build_number(" 6722 "), Some(6722));
    assert_eq!(build_number("1.6722.0-azure-1a2b3"), Some(6722));
    assert_eq!(build_number("1.6722"), Some(6722));
    assert_eq!(build_number("stable"), None);
    assert_eq!(build_number("2.6722.0"), None);
    let everest = Everest::default();
    assert!(everest.is_version("1.6722.0", "6722"));
    assert!(!everest.is_version("1.6746.0", "1.6722.0"));
    assert_eq!(everest.version_axis(), Some("everest"));
}

#[test]
fn a_profile_can_pick_any_dotnet_build() {
    let builds = builds();
    assert_eq!(picked(&builds, "6746").unwrap().branch, "dev");
    assert_eq!(picked(&builds, "1.6722.0").unwrap().main_file_size, Some(2));
    // from before Everest moved to .NET
    assert!(picked(&builds, "1.4449.0").is_err());
    assert!(picked(&builds, "1.1234.0").is_err());
    assert!(picked(&builds, "latest").is_err());

    let values = versions(&builds, "stable");
    let values: Vec<(&str, Option<&str>)> = values
        .iter()
        .map(|v| (v.value.as_str(), v.note.as_deref()))
        .collect();
    assert_eq!(
        values,
        [
            ("1.6746.0", Some("dev")),
            ("1.6722.0", Some("stable, newest")),
        ]
    );
}
