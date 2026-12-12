//! A profile's starting files; see `patchwork/starting.rs`.

use std::time::Duration;

use super::relocate::AsIs;
use super::*;
use crate::patchwork::starting::INSTANCE_KIND;

fn write(dir: &Path, files: &[(&str, &str)]) {
    for (rel, text) in files {
        let path = dir.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
}

fn read(dir: &Path, rel: &str) -> String {
    fs::read_to_string(dir.join(rel)).unwrap()
}

fn open(root: &Path) -> Patchwork {
    Patchwork::builder(Paths::rooted(root))
        .source(LocalFiles)
        .deployer(AsIs)
        .open()
        .unwrap()
}

fn with_instances(root: &Path, kinds: &[&str]) -> Patchwork {
    let pw = open(root);
    let mut def = new_game("my-game", "as-is");
    def.instances = Some(crate::game::InstancesDef { default: true });
    for kind in kinds {
        def.kinds.insert(
            (*kind).to_owned(),
            crate::game::KindDef {
                name: (*kind).to_owned(),
                description: None,
                plural: None,
            },
        );
    }
    pw.add_game(def).unwrap();
    pw
}

async fn deploy(pw: &Patchwork, profile: &ProfileRef) {
    pw.apply(&pw.plan_deploy(profile).await.unwrap()).unwrap();
}

#[tokio::test]
async fn starting_files_go_into_a_new_instance_once() {
    let tmp = tempfile::tempdir().unwrap();
    let pw = with_instances(&tmp.path().join("home"), &[]);
    let profile = pw.create_profile("my-game", "default").unwrap();
    let mod_dir = tmp.path().join("Cool");
    write(&mod_dir, &[("options.txt", "the mod's")]);
    pw.add_mod(&profile, local_spec(&mod_dir), None, true)
        .await
        .unwrap();
    let files = tmp.path().join("pack");
    write(
        &files,
        &[
            ("options.txt", "the pack's"),
            ("config/a.toml", "a = 1"),
            ("servers.dat", "servers"),
        ],
    );
    let hash = pw.store.ingest_path(&files, ArtifactFormat::Dir).unwrap();
    pw.set_starting_files(&profile, Some(hash)).unwrap();
    let info = pw.starting_files(&profile).unwrap().unwrap();
    assert_eq!(info.files, Some(3));
    assert!(info.instance);

    // what's deployed wins, and the rest is copied in
    deploy(&pw, &profile).await;
    let instance = pw.instance_dir(&profile);
    assert_eq!(read(&instance, "options.txt"), "the mod's");
    assert_eq!(read(&instance, "config/a.toml"), "a = 1");
    assert_eq!(pw.deploy_status(&profile).unwrap(), DeployStatus::Deployed);

    // and then they're the user's: changed or deleted, they stay that way
    fs::write(instance.join("config/a.toml"), "a = 2").unwrap();
    fs::remove_file(instance.join("servers.dat")).unwrap();
    pw.apply(
        &pw.plan_deploy_checked(&profile, Check::Full, &Cancel::never())
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(read(&instance, "config/a.toml"), "a = 2");
    assert!(!instance.join("servers.dat").exists());

    // unless they're asked for again
    assert_eq!(pw.copy_starting_files(&profile).unwrap(), 1);
    assert_eq!(read(&instance, "servers.dat"), "servers");
    assert_eq!(read(&instance, "config/a.toml"), "a = 2");

    // undeploying leaves them
    let target = pw
        .deploy_target(&pw.load_profile(&profile).unwrap())
        .unwrap();
    pw.apply(&pw.plan_undeploy(&target).unwrap()).unwrap();
    assert!(!instance.join("options.txt").exists());
    assert_eq!(read(&instance, "config/a.toml"), "a = 2");

    // a new instance gets them again
    fs::remove_dir_all(&instance).unwrap();
    deploy(&pw, &profile).await;
    assert_eq!(read(&instance, "config/a.toml"), "a = 1");
    assert_eq!(read(&instance, "servers.dat"), "servers");

    // they're kept in the store while the profile has them
    pw.sweep_store(true, Duration::ZERO).unwrap();
    assert!(pw.store.contains(&hash, ArtifactFormat::Dir));
    pw.set_starting_files(&profile, None).unwrap();
    assert!(pw.starting_files(&profile).unwrap().is_none());
    pw.sweep_store(true, Duration::ZERO).unwrap();
    assert!(!pw.store.contains(&hash, ArtifactFormat::Dir));
}

#[test]
fn starting_files_are_saved_as_a_newer_schema() {
    let mut profile = Profile::new("my-game", "default");
    assert_eq!(
        profile.saved_schema(),
        crate::profile::SCHEMA_WITHOUT_INCLUDES
    );
    profile.starting_files = Some(ContentHash::of(b"files"));
    assert_eq!(
        profile.saved_schema(),
        crate::profile::SCHEMA_WITHOUT_SYNCED
    );
    let text = toml::to_string(&profile).unwrap();
    let back: Profile = toml::from_str(&text).unwrap();
    assert_eq!(back.starting_files, profile.starting_files);
}

#[tokio::test]
async fn an_instance_files_mod_becomes_starting_files() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let pw = with_instances(&home, &["shader"]);
    let profile = pw.create_profile("my-game", "default").unwrap();
    let pack = tmp.path().join("Pack files");
    write(
        &pack,
        &[
            ("options.txt", "maxFps:120"),
            ("config/a.toml", "a = 1"),
            ("shaderpacks/photon.zip", "photon"),
            ("shaderpacks/photon.zip.txt", "shadows"),
        ],
    );
    pw.add_mod(&profile, local_spec(&pack), None, true)
        .await
        .unwrap();
    let mut loaded = pw.load_profile(&profile).unwrap();
    loaded.mods[0].kind = Some(INSTANCE_KIND.to_owned());
    pw.save_profile(&profile, &loaded).unwrap();
    let instance = pw.instance_dir(&profile);
    // a file of the user's that deploying moved aside
    write(&instance, &[("config/a.toml", "mine")]);
    deploy(&pw, &profile).await;
    assert_eq!(read(&instance, "config/a.toml"), "a = 1");
    // and one they changed since
    fs::write(instance.join("options.txt"), "maxFps:60").unwrap();

    drop(pw);
    let pw = open(&home);
    let loaded = pw.load_profile(&profile).unwrap();
    let mods: Vec<(&str, &str, Option<&str>)> = loaded
        .mods
        .iter()
        .map(|m| (m.name.as_str(), m.source.as_str(), m.kind.as_deref()))
        .collect();
    assert_eq!(mods, [("photon", LOCAL, Some("shader"))]);
    let lock = pw.load_lock(&profile).unwrap().unwrap();
    assert_eq!(lock.mods.len(), 1);
    assert_eq!(lock.mods[0].format, ArtifactFormat::File);
    assert_eq!(lock.mods[0].artifact.file_name(), "photon.zip");

    let hash = loaded.starting_files.unwrap();
    let tree = pw.store.path(&hash, ArtifactFormat::Dir);
    let listed: Vec<String> = crate::store::list_tree(&tree)
        .unwrap()
        .into_iter()
        .map(|(rel, _)| rel.to_string())
        .collect();
    assert_eq!(
        listed,
        ["config/a.toml", "options.txt", "shaderpacks/photon.zip.txt"]
    );

    // what's in the instance stays, the user's file put back where it was
    // replaced, and only the shader pack's still patchwork's
    assert_eq!(read(&instance, "options.txt"), "maxFps:60");
    assert_eq!(read(&instance, "config/a.toml"), "mine");
    assert_eq!(read(&instance, "shaderpacks/photon.zip.txt"), "shadows");
    let target = pw.deploy_target(&loaded).unwrap();
    let state = pw.deploy_state(&target).unwrap();
    let left: Vec<String> = state.files.keys().map(|d| d.to_string()).collect();
    assert_eq!(left, ["shaderpacks/photon.zip"]);
    assert_eq!(crate::starting::seeded(&instance), Some(hash));
    assert!(!home.join("starting.tmp").exists());

    // deploying again doesn't put anything back
    deploy(&pw, &profile).await;
    assert_eq!(read(&instance, "options.txt"), "maxFps:60");
    assert_eq!(read(&instance, "config/a.toml"), "mine");
    assert!(!instance.join("shaderpacks/photon.zip").exists());
    assert_eq!(read(&instance, "photon.zip"), "photon");
}
