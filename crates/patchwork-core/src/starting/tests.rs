use super::*;

fn game() -> GameDef {
    toml::from_str(
        r#"
        schema = 1
        id = "minecraft"
        name = "Minecraft"
        [kinds.mod]
        name = "Mod"
        [kinds.resourcepack]
        name = "Resource pack"
        [kinds.shader]
        name = "Shader pack"
        [deployer]
        kind = "rules"
        "#,
    )
    .unwrap()
}

fn write(dir: &Path, files: &[(&str, &str)]) {
    for (rel, text) in files {
        let path = dir.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
}

fn listed(dir: &Path) -> Vec<String> {
    list_tree(dir)
        .unwrap()
        .into_iter()
        .map(|(rel, _)| rel.to_string())
        .collect()
}

#[test]
fn content_is_split_out_and_the_rest_left() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("files");
    let out = tmp.path().join("content");
    write(
        &dir,
        &[
            ("shaderpacks/photon_v1.4.zip", "photon"),
            ("shaderpacks/photon_v1.4.zip.txt", "shadows=true"),
            ("shaderpacks/Loose/shaders/final.fsh", "loose"),
            ("shaderpacks/notes/readme.txt", "not a pack"),
            ("resourcepacks/Faithful/pack.mcmeta", "{}"),
            ("resourcepacks/old.zip.disabled", "old"),
            ("resourcepacks/again.zip", "old"),
            ("mods/extra.jar", "extra"),
            ("mods/extra/settings.txt", "not a mod"),
            ("options.txt", "maxFps:120"),
        ],
    );

    let split = split(&game(), &dir, &out).unwrap();
    let got: Vec<(&str, &str, &str, bool, ArtifactFormat)> = split
        .iter()
        .map(|c| {
            (
                c.kind.as_str(),
                c.name.as_str(),
                c.at.as_str(),
                c.enabled,
                c.format,
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            ("mod", "extra", "mods/extra.jar", true, ArtifactFormat::File),
            (
                "resourcepack",
                "Faithful",
                "resourcepacks/Faithful",
                true,
                ArtifactFormat::Dir
            ),
            // `old.zip.disabled` has the same files, so it's kept once
            (
                "resourcepack",
                "again",
                "resourcepacks/again.zip",
                true,
                ArtifactFormat::File
            ),
            (
                "shader",
                "Loose",
                "shaderpacks/Loose",
                true,
                ArtifactFormat::Dir
            ),
            (
                "shader",
                "photon_v1.4",
                "shaderpacks/photon_v1.4.zip",
                true,
                ArtifactFormat::File
            ),
        ]
    );
    let photon = split.iter().find(|c| c.name == "photon_v1.4").unwrap();
    assert_eq!(photon.file_name, "photon_v1.4.zip");
    assert_eq!(fs::read_to_string(&photon.path).unwrap(), "photon");
    assert_eq!(
        hash_path(&photon.path, ArtifactFormat::File).unwrap(),
        photon.hash
    );
    assert_eq!(
        listed(&dir),
        [
            "mods/extra/settings.txt",
            "options.txt",
            "shaderpacks/notes/readme.txt",
            "shaderpacks/photon_v1.4.zip.txt",
        ]
    );
    assert!(!dir.join("resourcepacks").exists());
}

#[test]
fn a_disabled_one_comes_off() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("files");
    write(&dir, &[("resourcepacks/old.zip.disabled", "old")]);
    let split = split(&game(), &dir, &tmp.path().join("content")).unwrap();
    assert_eq!(split.len(), 1);
    assert_eq!(split[0].name, "old");
    assert_eq!(split[0].file_name, "old.zip");
    assert!(!split[0].enabled);
    assert!(listed(&dir).is_empty());
}

#[test]
fn kinds_the_game_lacks_stay_in_the_files() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("files");
    write(&dir, &[("shaderpacks/photon.zip", "photon")]);
    let mut game = game();
    game.kinds.remove("shader");
    assert!(
        split(&game, &dir, &tmp.path().join("content"))
            .unwrap()
            .is_empty()
    );
    assert_eq!(listed(&dir), ["shaderpacks/photon.zip"]);
}

#[test]
fn seeding_only_fills_in_what_is_missing() {
    let tmp = tempfile::tempdir().unwrap();
    let tree = tmp.path().join("tree");
    let root = tmp.path().join("instance");
    write(
        &tree,
        &[("options.txt", "maxFps:120"), ("config/a.toml", "a = 1")],
    );
    write(&root, &[("options.txt", "maxFps:60")]);

    assert_eq!(seed(&tree, &root).unwrap(), 1);
    assert_eq!(
        fs::read_to_string(root.join("options.txt")).unwrap(),
        "maxFps:60"
    );
    assert_eq!(
        fs::read_to_string(root.join("config/a.toml")).unwrap(),
        "a = 1"
    );
    assert!(
        !fs::metadata(root.join("config/a.toml"))
            .unwrap()
            .permissions()
            .readonly()
    );

    assert_eq!(seeded(&root), None);
    let hash = hash_path(&tree, ArtifactFormat::Dir).unwrap();
    mark_seeded(&root, &hash).unwrap();
    assert_eq!(seeded(&root), Some(hash));
}
