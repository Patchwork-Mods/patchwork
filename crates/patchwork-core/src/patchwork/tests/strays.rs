//! Mods in a game's mod folders that patchwork didn't put there; see
//! `patchwork/strays.rs`.

use super::*;
use crate::deploy::ModFolders;

/// Puts each mod in a folder of its own in `plugins`, which the game loads
/// everything in, and where it makes `Generated` itself.
struct IntoPlugins;

impl Deployer for IntoPlugins {
    fn kind(&self) -> &str {
        "into-plugins"
    }

    fn plan(&self, _: &DeployContext<'_>, mods: &[InstalledMod]) -> Result<deploy::DesiredState> {
        Ok(deploy::DesiredState {
            placements: mods
                .iter()
                .flat_map(|m| {
                    m.files.iter().map(|f| deploy::Placement {
                        dst: deploy::Dest::game(
                            RelPath::new(&format!("plugins/{}/{}", m.name, f.rel)).unwrap(),
                        ),
                        src: m.src(f),
                        mod_name: m.name.clone(),
                    })
                })
                .collect(),
            warnings: Vec::new(),
        })
    }

    fn mod_folders(&self, _: &DeployContext<'_>) -> Result<ModFolders> {
        Ok(ModFolders {
            folders: vec!["plugins".parse().unwrap()],
            generated: vec!["plugins/generated".to_owned()],
        })
    }
}

fn write(path: &Path) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, "x").unwrap();
}

fn strays_issue(pw: &Patchwork, profile: &ProfileRef) -> Option<Vec<String>> {
    pw.issues(profile)
        .unwrap()
        .into_iter()
        .find_map(|i| match i.kind {
            IssueKind::StrayMods { paths } => Some(paths),
            _ => None,
        })
}

#[tokio::test]
async fn mods_patchwork_did_not_put_in_a_mod_folder_are_pointed_out() {
    let tmp = tempfile::tempdir().unwrap();
    let packed = tmp.path().join("mods/Mine");
    write(&packed.join("mine.dll"));
    let pw = Patchwork::builder(Paths::rooted(&tmp.path().join("pw")))
        .source(LocalFiles)
        .deployer(IntoPlugins)
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "into-plugins")).unwrap();
    let game = tmp.path().join("game");
    // left by something else, made by a mod, and in the way of the
    // profile's own (which deploying backs up, as ever)
    write(&game.join("plugins/Stray/stray.dll"));
    write(&game.join("plugins/Generated/hooks.dll"));
    write(&game.join("plugins/Mine/mine.dll"));
    write(&game.join("Data/game.dat"));
    pw.set_game_path("my-game", &game).unwrap();
    let game = game.canonicalize().unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    pw.add_mod(&profile, local_spec(&packed), None, true)
        .await
        .unwrap();

    // deploying stops before changing anything, offering to deal with it
    let err = pw.plan_deploy(&profile).await.unwrap_err();
    let blocker = err.blocker().expect("a blocker");
    let stray = vec!["plugins/Stray".to_owned()];
    assert_eq!(
        blocker.fixes,
        [
            Fix::SetAsideStrays {
                paths: stray.clone(),
                names: vec!["Stray".to_owned()],
            },
            Fix::KeepStrays {
                paths: stray.clone(),
                names: vec!["Stray".to_owned()],
            },
        ]
    );
    assert!(blocker.detail.contains("Stray"), "{}", blocker.detail);

    // kept, it isn't again
    pw.keep_strays(&profile, &stray).unwrap();
    pw.apply(&pw.plan_deploy(&profile).await.unwrap()).unwrap();
    assert_eq!(strays_issue(&pw, &profile), None);

    // one that turns up after deploying is an issue
    write(&game.join("plugins/Other.dll"));
    assert_eq!(
        strays_issue(&pw, &profile),
        Some(vec!["plugins/Other.dll".to_owned()])
    );
    let dir = pw
        .set_aside_strays(&profile, &["plugins/Other.dll".to_owned()])
        .unwrap();
    assert!(!game.join("plugins/Other.dll").exists());
    assert!(dir.join("game/plugins/Other.dll").exists());
    assert_eq!(strays_issue(&pw, &profile), None);
    assert!(game.join("plugins/Stray/stray.dll").exists());
    assert!(game.join("plugins/Generated/hooks.dll").exists());
}
