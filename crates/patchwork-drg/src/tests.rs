use patchwork_core::ext::testing::TestGame;

use super::*;

fn game() -> TestGame {
    TestGame::builtin("deep-rock-galactic").extension(Drg)
}

#[test]
fn joins_mount_points() {
    assert_eq!(
        join_mount("../../../", "FSD/Content/A.uasset"),
        "../../../FSD/Content/A.uasset"
    );
    assert_eq!(
        join_mount("../../../FSD", "Content/A.uasset"),
        "../../../FSD/Content/A.uasset"
    );
}

#[test]
fn gives_paths_the_games_case() {
    let writer = PakWriter::new(
        Cursor::new(Vec::new()),
        &["FSD/Content/Game/BP_PlayerControllerBase.uasset".to_owned()],
    );
    assert_eq!(
        writer.game_case("fsd/content/game/bp_playercontrollerbase.uasset"),
        "FSD/Content/Game/BP_PlayerControllerBase.uasset"
    );
    assert_eq!(
        writer.game_case("fsd/content/_MyMod/InitCave.uasset"),
        "FSD/Content/_MyMod/InitCave.uasset"
    );
}

#[test]
fn packs_mints_blueprints() {
    let mut files = Vec::new();
    included_files(&INTEGRATION, &mut files);
    let paths: Vec<&str> = files.iter().map(|(p, _)| p.as_str()).collect();
    assert!(
        paths.contains(&"FSD/Content/_AssemblyStorm/ModIntegration/MI_SpawnMods.uasset"),
        "{paths:?}"
    );
    assert!(paths.iter().all(|p| p.starts_with("FSD/Content/")));
}

#[test]
fn nothing_is_built_without_mods() {
    let plan = game().deploy().unwrap();
    assert!(plan.placed().is_empty());
}

#[test]
fn mods_without_a_pak_are_left_out_with_a_warning() {
    let plan = game()
        .mod_files("Readme only", [("readme.txt", "hi")])
        .deploy()
        .unwrap();
    assert!(plan.placed().is_empty());
    assert!(
        plan.warnings()
            .iter()
            .any(|w| w.contains("Readme only has no .pak")),
        "{:?}",
        plan.warnings()
    );
}

#[test]
fn the_games_pak_has_to_be_there() {
    let err = game()
        .mod_files("Mod", [("Mod.pak", "not really a pak")])
        .deploy()
        .unwrap_err();
    assert!(err.to_string().contains("FSD-WindowsNoEditor.pak"), "{err}");
}

/// Builds a pak from the real game's (`DRG_PAK`, the path to
/// `FSD-WindowsNoEditor.pak`) and mods (`DRG_MODS`, paths to `.pak`s
/// separated by `:`), and reads it back. Run with
/// `cargo test -p patchwork-drg -- --ignored`.
#[test]
#[ignore = "needs the game and some mods"]
fn builds_from_the_real_game() {
    let base = std::env::var("DRG_PAK").expect("DRG_PAK");
    let mods = std::env::var("DRG_MODS").expect("DRG_MODS");
    let mods: Vec<(&str, &Path)> = mods
        .split(':')
        .map(|p| {
            let path = Path::new(p);
            (path.file_stem().unwrap().to_str().unwrap(), path)
        })
        .collect();
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join(BUILT);
    let warnings = integrate_mods(
        Path::new(&base),
        &mods,
        &meta(&[]),
        BufWriter::new(File::create(&out).unwrap()),
        &|step| eprintln!("{step}"),
    )
    .unwrap();
    eprintln!("warnings: {warnings:#?}");

    let mut reader = BufReader::new(File::open(&out).unwrap());
    let pak = repak::PakBuilder::new().reader(&mut reader).unwrap();
    let files = pak.files();
    eprintln!("{} files in {BUILT}", files.len());
    for path in [
        PLAYER_CONTROLLER,
        ESCAPE_MENU,
        MODDING_TAB,
        SERVER_LIST_ENTRY,
    ]
    .into_iter()
    .chain(PATCHED)
    {
        let raw = RawAsset {
            uasset: Some(pak.get(&format!("{path}.uasset"), &mut reader).unwrap()),
            uexp: Some(pak.get(&format!("{path}.uexp"), &mut reader).unwrap()),
        };
        raw.parse(path).unwrap();
    }
    let registry = pak.get(ASSET_REGISTRY, &mut reader).unwrap();
    AssetRegistry::read(&mut Cursor::new(registry)).unwrap();
    assert!(files.iter().any(|f| f.contains("MI_SpawnMods")));
    assert_eq!(pak.get(META, &mut reader).unwrap(), meta(&[]));
}

fn spawn_mods_size(asset: &Asset<Cursor<&Vec<u8>>>) -> i32 {
    use unreal_asset::exports::{Export, ExportBaseTrait as _};
    asset
        .asset_data
        .exports
        .iter()
        .find_map(|e| match e {
            Export::FunctionExport(f)
                if f.get_base_export()
                    .object_name
                    .get_content(|n| n == "SpawnMods") =>
            {
                Some(f.struct_export.script_bytecode_size)
            }
            _ => None,
        })
        .unwrap()
}

/// From mintfixed: the patched `SpawnMods` round-trips with the same memory
/// size (so every jump still lands on its statement), queries
/// `GetInitActors` once, and loops back to the statement after that query.
#[test]
fn spawn_mods_queries_the_mods_once() {
    use unreal_asset::kismet::KismetExpression;
    let raw = spawn_mods();
    let mut asset = raw.parse(SPAWN_MODS).unwrap();
    let before = spawn_mods_size(&asset);
    integrate::patch_spawn_mods(&mut asset).unwrap();

    let mut uasset = Cursor::new(Vec::new());
    let mut uexp = Cursor::new(Vec::new());
    asset.write_data(&mut uasset, Some(&mut uexp)).unwrap();
    let written = RawAsset {
        uasset: Some(uasset.into_inner()),
        uexp: Some(uexp.into_inner()),
    };
    let mut again = written.parse(SPAWN_MODS).unwrap();
    assert_eq!(spawn_mods_size(&again), before);
    let code = integrate::spawn_mods_code(&mut again).unwrap();
    assert_eq!(integrate::init_actor_queries(code).len(), 1);
    let jumps_to = |offset| {
        code.iter()
            .any(|ex| matches!(ex, KismetExpression::ExJump(j) if j.code_offset == offset))
    };
    assert!(jumps_to(362));
    assert!(!jumps_to(111));
}

/// `meta` as mintfixed's hook decodes it: postcard, a string's length
/// then its bytes, and an enum as its variant's index.
#[test]
fn writes_meta_for_the_hook() {
    use patchwork_core::hash::ContentHash;
    let installed = |name: &str, source: &str, id: &str, version: Option<&str>| InstalledMod {
        name: name.to_owned(),
        source: source.to_owned(),
        id: id.to_owned(),
        version: version.map(str::to_owned),
        hash: ContentHash::of(name.as_bytes()),
        files: Vec::new(),
        kind: None,
        ext: Default::default(),
    };
    let a = installed("A", "modio", "a-mod", Some("1.2"));
    let b = installed("B", "file", "b.pak", None);
    let meta = meta(&[&a, &b]);

    let version = format!("patchwork {}", env!("CARGO_PKG_VERSION"));
    let mut expected = vec![version.len() as u8];
    expected.extend(version.as_bytes());
    expected.push(2); // mods
    let url = b"https://mod.io/g/drg/m/a-mod";
    expected.extend([1, b'A', 3, b'1', b'.', b'2', url.len() as u8]);
    expected.extend(url);
    expected.extend([0, 2, 0]); // no author, Sandbox, not required
    expected.extend([1, b'B', 0, 1, b'B', 0, 2, 0]);
    assert_eq!(meta, expected);
}

/// The hook is the one `hook/build.sh` last built, and a Windows DLL.
#[test]
fn ships_the_hook() {
    use sha2::Digest as _;
    let mut dll = Vec::new();
    flate2::read::GzDecoder::new(HOOK)
        .read_to_end(&mut dll)
        .unwrap();
    assert!(dll.starts_with(b"MZ"));
    let recorded = include_str!("../assets/hook/hook.dll.sha256");
    let recorded = recorded.split_whitespace().next().unwrap();
    let hash: String = sha2::Sha256::digest(&dll)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(hash, recorded, "run crates/patchwork-drg/hook/build.sh");
}

#[test]
fn deploys_the_hook_next_to_the_exe() {
    assert_eq!(GAME_PAKS.len(), HOOKS.len());
    assert!(HOOKS[0].ends_with("/Win64/x3daudio1_7.dll"));
}
