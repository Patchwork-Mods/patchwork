//! Mods only while the game's played from patchwork; see
//! `patchwork/play.rs`.

use super::*;
use crate::AfterPlay;

struct Played {
    _tmp: tempfile::TempDir,
    pw: Patchwork,
    builder: std::sync::Arc<Builder>,
    game: PathBuf,
    generated: PathBuf,
    profile: ProfileRef,
    target: DeployTarget,
}

impl Played {
    fn data(&self) -> String {
        fs::read_to_string(self.game.join("data.txt")).unwrap()
    }

    fn play(&self) -> Option<crate::deploy::PlayDeploy> {
        self.pw.deploy_state(&self.target).unwrap().play
    }

    async fn deploy_for_play(&self) {
        let mut plan = self.pw.plan_deploy(&self.profile).await.unwrap();
        self.pw.for_play(&mut plan).unwrap();
        self.pw.apply(&plan).unwrap();
    }
}

/// A game with a deployer that builds, set to have mods only while it's
/// played if `play_only`.
fn played(play_only: bool) -> Played {
    let tmp = tempfile::tempdir().unwrap();
    let builder = std::sync::Arc::new(Builder::default());
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .deployer(SharedBuilder(builder.clone()))
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "builder")).unwrap();
    let game = tmp.path().join("game");
    fs::create_dir_all(&game).unwrap();
    fs::write(game.join("data.txt"), "vanilla").unwrap();
    let install = pw.set_game_path("my-game", &game).unwrap();
    pw.set_game_install(
        "my-game",
        GameInstall {
            play_only,
            ..install
        },
    )
    .unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    let generated = tmp.path().join("data/generated/my-game");
    Played {
        _tmp: tmp,
        pw,
        builder,
        game,
        generated,
        profile,
        target: DeployTarget::Game("my-game".into()),
    }
}

#[tokio::test]
async fn a_play_comes_out_once_the_game_has_exited_and_keeps_its_build() {
    let p = played(true);
    assert!(p.pw.plays_only(&p.target).unwrap());
    p.deploy_for_play().await;
    assert_eq!(p.data(), "vanilla patched");
    assert!(p.play().is_some_and(|play| !play.seen));
    assert_eq!(
        p.pw.deploy_status(&p.profile).unwrap(),
        DeployStatus::Deployed
    );

    // the game hasn't shown up yet, which Steam can take a while over
    assert_eq!(p.pw.after_play(&p.target).unwrap(), AfterPlay::Waiting);
    assert_eq!(p.data(), "vanilla patched");

    // it didn't start
    assert_eq!(p.pw.end_play(&p.target).unwrap(), AfterPlay::Undeployed);
    assert_eq!(p.data(), "vanilla");
    assert_eq!(p.play(), None);
    assert_eq!(
        p.pw.deploy_status(&p.profile).unwrap(),
        DeployStatus::NotDeployed
    );
    // what was built is kept for the next play: its directory and record
    assert_eq!(fs::read_dir(&p.generated).unwrap().count(), 2);
    assert_eq!(p.pw.after_play(&p.target).unwrap(), AfterPlay::Nothing);

    p.deploy_for_play().await;
    assert_eq!(p.data(), "vanilla patched");
    assert_eq!(p.builder.builds.load(SeqCst), 1);

    // seen running, so it comes out as soon as it isn't
    p.pw.play_seen(&p.target).unwrap();
    assert!(p.play().is_some_and(|play| play.seen));
    assert_eq!(p.pw.after_play(&p.target).unwrap(), AfterPlay::Undeployed);
    assert_eq!(p.data(), "vanilla");

    // a plain undeploy doesn't keep it
    p.deploy_for_play().await;
    p.pw.apply(&p.pw.plan_undeploy(&p.target).unwrap()).unwrap();
    assert_eq!(p.builder.builds.load(SeqCst), 1);
    assert!(!p.generated.exists() || fs::read_dir(&p.generated).unwrap().count() == 0);
}

#[tokio::test]
async fn starting_the_game_again_waits_for_it_again() {
    let p = played(true);
    p.deploy_for_play().await;
    p.pw.play_seen(&p.target).unwrap();
    p.pw.play_started(&p.target).unwrap();
    assert!(p.play().is_some_and(|play| !play.seen));
    assert_eq!(p.pw.after_play(&p.target).unwrap(), AfterPlay::Waiting);
}

#[tokio::test]
async fn a_deploy_by_hand_stays() {
    let p = played(true);
    p.deploy_for_play().await;
    assert_eq!(
        p.pw.after_plays()
            .unwrap()
            .into_iter()
            .map(|(t, _)| t)
            .collect::<Vec<_>>(),
        vec![p.target.clone()]
    );
    // Deploy, rather than Play
    let plan = p.pw.plan_deploy(&p.profile).await.unwrap();
    p.pw.apply(&plan).unwrap();
    assert_eq!(p.play(), None);
    assert!(p.pw.after_plays().unwrap().is_empty());
    assert_eq!(p.pw.end_play(&p.target).unwrap(), AfterPlay::Nothing);
    assert_eq!(p.data(), "vanilla patched");

    // until the game's played from patchwork
    p.pw.play_started(&p.target).unwrap();
    assert!(p.play().is_some_and(|play| !play.seen));
    assert_eq!(p.pw.end_play(&p.target).unwrap(), AfterPlay::Undeployed);
    assert_eq!(p.data(), "vanilla");
}

#[tokio::test]
async fn keeping_a_play_up_to_date_keeps_it_a_play() {
    let p = played(true);
    p.deploy_for_play().await;
    let mut plan = p.pw.plan_deploy(&p.profile).await.unwrap();
    plan.automatic = true;
    p.pw.apply(&plan).unwrap();
    assert!(p.play().is_some());
}

#[tokio::test]
async fn games_not_set_to_play_only_deploy_for_good() {
    let p = played(false);
    assert!(!p.pw.plays_only(&p.target).unwrap());
    p.deploy_for_play().await;
    p.pw.play_started(&p.target).unwrap();
    assert_eq!(p.play(), None);
    assert_eq!(p.pw.end_play(&p.target).unwrap(), AfterPlay::Nothing);
    assert_eq!(p.data(), "vanilla patched");
}
