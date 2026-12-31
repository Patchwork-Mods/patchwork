//! Keeping profiles up to date; see `patchwork/keep.rs`.

use super::relocate::AsIs;
use super::*;
use crate::keep::{KeepOutcome, KeepUpToDate, KeptUpdate};

/// Resolves every mod to `<id>-<version>.txt` in a folder, at the version
/// asked for or else the newest it lists, newest first.
struct Releases {
    dir: PathBuf,
    versions: Mutex<Vec<String>>,
    /// `<id>-<version>`s that fail to resolve.
    broken: Mutex<Vec<String>>,
}

struct SharedReleases(std::sync::Arc<Releases>);

#[async_trait::async_trait]
impl Source for SharedReleases {
    fn id(&self) -> &str {
        "releases"
    }

    async fn resolve(
        &self,
        _: &SourceContext<'_>,
        id: &str,
        requested: Option<&str>,
    ) -> Result<crate::source::ResolvedMod> {
        let newest = self.0.versions.lock().unwrap()[0].clone();
        let version = requested.unwrap_or(&newest).to_owned();
        if self
            .0
            .broken
            .lock()
            .unwrap()
            .contains(&format!("{id}-{version}"))
        {
            return Err(Error::invalid(format!("{id} {version} won't download")));
        }
        let path = self.0.dir.join(format!("{id}-{version}.txt"));
        if !path.exists() {
            fs::write(&path, format!("{id} {version}")).unwrap();
        }
        Ok(crate::source::ResolvedMod {
            size: None,
            id: id.to_owned(),
            name: id.to_owned(),
            version: Some(version),
            artifact: ArtifactLocation::Path { path },
            format: ArtifactFormat::File,
            dependencies: Vec::new(),
            soft_dependencies: Vec::new(),
            incompatible: Default::default(),
            game_versions: None,
            env: Default::default(),
            kind: None,
        })
    }

    fn lists_versions(&self) -> bool {
        true
    }

    async fn versions(&self, _: &SourceContext<'_>, _: &str) -> Result<Versions> {
        Ok(Versions::newest_first(
            self.0.versions.lock().unwrap().clone(),
        ))
    }
}

struct Kept {
    _tmp: tempfile::TempDir,
    pw: Patchwork,
    releases: std::sync::Arc<Releases>,
    profile: ProfileRef,
    game: PathBuf,
}

impl Kept {
    /// A new version of every mod, which the next check for updates finds.
    async fn release(&self, version: &str) {
        self.releases
            .versions
            .lock()
            .unwrap()
            .insert(0, version.to_owned());
        let lookup = Lookup::game("my-game");
        let lock = self.pw.load_lock(&self.profile).unwrap().unwrap();
        for m in &lock.mods {
            self.pw.versions(&lookup, "releases", &m.id).await.unwrap();
        }
    }

    async fn pass(&self) -> KeepOutcome {
        self.pw
            .keep_up_to_date_pass(&self.profile, &Cancel::never())
            .await
            .unwrap()
    }

    fn locked(&self, id: &str) -> String {
        let lock = self.pw.load_lock(&self.profile).unwrap().unwrap();
        let m = lock.mods.iter().find(|m| m.id == id).unwrap();
        m.version.clone().unwrap()
    }
}

/// A profile with mods `a`, which follows the latest version, and `b`,
/// pinned to 1.0, deployed to the game's folder at 1.0.
async fn kept() -> Kept {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("mods");
    fs::create_dir_all(&dir).unwrap();
    let releases = std::sync::Arc::new(Releases {
        dir,
        versions: Mutex::new(vec!["1.0".to_owned()]),
        broken: Mutex::new(Vec::new()),
    });
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .source(SharedReleases(releases.clone()))
        .deployer(AsIs)
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "as-is")).unwrap();
    set_up_game(&pw, tmp.path());
    let profile = pw.create_profile("my-game", "default").unwrap();
    for (id, version) in [("a", None), ("b", Some("1.0"))] {
        let spec = ModSpec {
            source: "releases".to_owned(),
            id: id.to_owned(),
            version: version.map(str::to_owned),
        };
        pw.add_mod(&profile, spec, None, true).await.unwrap();
    }
    pw.apply(&pw.plan_deploy(&profile).await.unwrap()).unwrap();
    let game = tmp.path().join("game");
    let kept = Kept {
        _tmp: tmp,
        pw,
        releases,
        profile,
        game,
    };
    kept.release("1.0").await;
    kept
}

fn a_updated(from: &str, to: &str) -> KeptUpdate {
    KeptUpdate {
        key: "releases:a".to_owned(),
        name: "a".to_owned(),
        from: Some(from.to_owned()),
        to: Some(to.to_owned()),
    }
}

#[tokio::test]
async fn only_profiles_set_to_are_kept_up_to_date() {
    let k = kept().await;
    assert_eq!(k.pw.keep_up_to_date(&k.profile).unwrap(), KeepUpToDate::Off);
    k.release("2.0").await;
    assert_eq!(k.pass().await, KeepOutcome::Off);
    assert_eq!(k.locked("a"), "1.0");
    assert!(k.pw.kept_profiles().unwrap().is_empty());
    assert!(!crate::keep::anything_kept(k.pw.paths()));
    assert_eq!(k.pw.keep_record(&k.profile).unwrap(), None);

    k.pw.set_keep_up_to_date(&k.profile, KeepUpToDate::Update)
        .unwrap();
    assert_eq!(
        k.pw.kept_profiles().unwrap(),
        [(k.profile.clone(), KeepUpToDate::Update)]
    );
    assert!(crate::keep::anything_kept(k.pw.paths()));
    // it's this machine's, so a copy of the profile is kept up to date too
    let copy = k.pw.duplicate_profile(&k.profile, "copy").unwrap();
    assert_eq!(k.pw.keep_up_to_date(&copy).unwrap(), KeepUpToDate::Update);

    // turning it off forgets how it went
    k.pass().await;
    assert!(k.pw.keep_record(&k.profile).unwrap().is_some());
    k.pw.set_keep_up_to_date(&k.profile, KeepUpToDate::Off)
        .unwrap();
    assert_eq!(k.pw.keep_record(&k.profile).unwrap(), None);
}

#[tokio::test]
async fn updating_moves_mods_that_follow_the_latest_and_deploys() {
    let k = kept().await;
    k.pw.set_keep_up_to_date(&k.profile, KeepUpToDate::Update)
        .unwrap();
    assert_eq!(k.pass().await, KeepOutcome::UpToDate);

    k.release("2.0").await;
    assert_eq!(
        k.pass().await,
        KeepOutcome::Deployed {
            updated: vec![a_updated("1.0", "2.0")],
            changed: 2,
        }
    );
    assert_eq!(k.locked("a"), "2.0");
    assert_eq!(k.locked("b"), "1.0", "pinned mods stay where they are");
    assert!(k.game.join("a-2.0.txt").exists());
    assert!(!k.game.join("a-1.0.txt").exists());
    assert_eq!(
        k.pw.deploy_status(&k.profile).unwrap(),
        DeployStatus::Deployed
    );
    let history = k.pw.history(&k.profile).unwrap();
    assert!(history.last().unwrap().automatic);
    assert!(!history[0].automatic);
    let record = k.pw.keep_record(&k.profile).unwrap().unwrap();
    assert!(record.last_change.is_some());
    assert_eq!(record.last_updated, [a_updated("1.0", "2.0")]);

    assert_eq!(k.pass().await, KeepOutcome::UpToDate);
    // what the last deploy did is still there to show
    let record = k.pw.keep_record(&k.profile).unwrap().unwrap();
    assert_eq!(record.last_updated, [a_updated("1.0", "2.0")]);
}

#[tokio::test]
async fn an_ignored_update_is_left_until_a_newer_one() {
    let k = kept().await;
    k.pw.set_keep_up_to_date(&k.profile, KeepUpToDate::Update)
        .unwrap();
    k.release("2.0").await;
    k.pw.dismiss_update(&k.profile, "a", "2.0").unwrap();
    let since = Timestamp::now() - KnownVersions::TTL;
    let found =
        k.pw.available_updates(&k.profile, None, since)
            .await
            .unwrap();
    assert!(
        found
            .updates
            .iter()
            .any(|u| u.key == "releases:a" && u.skipped)
    );
    assert_eq!(k.pass().await, KeepOutcome::UpToDate);
    assert_eq!(k.locked("a"), "1.0");

    k.release("3.0").await;
    assert_eq!(
        k.pass().await,
        KeepOutcome::Deployed {
            updated: vec![a_updated("1.0", "3.0")],
            changed: 2,
        }
    );
}

#[tokio::test]
async fn keeping_deployed_deploys_changes_but_updates_nothing() {
    let k = kept().await;
    k.pw.set_keep_up_to_date(&k.profile, KeepUpToDate::Deploy)
        .unwrap();
    k.release("2.0").await;
    assert_eq!(k.pass().await, KeepOutcome::UpToDate);
    assert_eq!(k.locked("a"), "1.0");

    // as a sync from another PC would
    k.pw.set_enabled(&k.profile, "b", false).unwrap();
    assert_eq!(
        k.pass().await,
        KeepOutcome::Deployed {
            updated: Vec::new(),
            changed: 1,
        }
    );
    assert!(!k.game.join("b-1.0.txt").exists());
    assert_eq!(k.locked("a"), "1.0");
}

#[tokio::test]
async fn another_profile_deployed_pauses_it() {
    let k = kept().await;
    k.pw.set_keep_up_to_date(&k.profile, KeepUpToDate::Update)
        .unwrap();
    let other = k.pw.create_profile("my-game", "other").unwrap();
    k.pw.apply(&k.pw.plan_deploy(&other).await.unwrap())
        .unwrap();
    k.release("2.0").await;
    assert_eq!(
        k.pass().await,
        KeepOutcome::Paused {
            deployed: Some("my-game/other".to_owned())
        }
    );
    assert_eq!(k.locked("a"), "1.0");

    k.pw.apply(
        &k.pw
            .plan_undeploy(&DeployTarget::Game("my-game".into()))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(k.pass().await, KeepOutcome::NotDeployed);
}

#[tokio::test]
async fn files_that_would_be_moved_stop_it_until_deployed_by_hand() {
    let k = kept().await;
    k.pw.set_keep_up_to_date(&k.profile, KeepUpToDate::Update)
        .unwrap();
    k.release("2.0").await;
    fs::write(k.game.join("a-2.0.txt"), "the user's own").unwrap();
    let KeepOutcome::NeedsYou { blocker } = k.pass().await else {
        panic!("it should have stopped");
    };
    assert_eq!(blocker.fixes, [crate::fix::Fix::Deploy]);
    assert!(blocker.detail.contains("`a-2.0.txt`"), "{}", blocker.detail);
    assert_eq!(
        fs::read_to_string(k.game.join("a-2.0.txt")).unwrap(),
        "the user's own"
    );
    assert!(k.game.join("a-1.0.txt").exists(), "nothing was deployed");
    let issue = |k: &Kept| {
        k.pw.issues(&k.profile)
            .unwrap()
            .into_iter()
            .find(|i| matches!(i.kind, crate::issue::IssueKind::KeepUpToDate { .. }))
    };
    assert_eq!(issue(&k).unwrap().fix, Some(crate::fix::Fix::Deploy));

    k.pw.apply(&k.pw.plan_deploy(&k.profile).await.unwrap())
        .unwrap();
    assert_eq!(issue(&k), None);
    assert!(!k.pw.history(&k.profile).unwrap().last().unwrap().automatic);
}

#[tokio::test]
async fn a_changed_file_stops_it_with_nothing_changed() {
    let k = kept().await;
    k.pw.set_keep_up_to_date(&k.profile, KeepUpToDate::Deploy)
        .unwrap();
    let a =
        k.pw.load_lock(&k.profile)
            .unwrap()
            .unwrap()
            .mods
            .into_iter()
            .find(|m| m.id == "a")
            .unwrap();
    fs::write(k.releases.dir.join("a-1.0.txt"), "a 1.0, repackaged").unwrap();
    fs::remove_file(k.pw.store.path(&a.hash, a.format)).unwrap();
    k.pw.set_enabled(&k.profile, "b", false).unwrap();
    let state =
        k.pw.deploy_state(&DeployTarget::Game("my-game".into()))
            .unwrap();

    let KeepOutcome::NeedsYou { blocker } = k.pass().await else {
        panic!("it should have stopped");
    };
    assert!(matches!(
        blocker.fixes[0],
        crate::fix::Fix::AcceptChanged { .. }
    ));
    let after =
        k.pw.deploy_state(&DeployTarget::Game("my-game".into()))
            .unwrap();
    assert_eq!(after.files.len(), state.files.len(), "nothing was deployed");
    assert!(k.game.join("b-1.0.txt").exists());
    // it's an issue as a changed file, not twice over
    let kinds: Vec<_> =
        k.pw.issues(&k.profile)
            .unwrap()
            .into_iter()
            .map(|i| i.kind)
            .collect();
    assert!(
        matches!(
            kinds.as_slice(),
            [crate::issue::IssueKind::ArtifactChanged { .. }]
        ),
        "{kinds:?}"
    );
}

/// A game running from its folder holds deploys back, and what was updated
/// meanwhile is still told about once it's deployed.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_running_game_holds_it_back() {
    let k = kept().await;
    k.pw.set_keep_up_to_date(&k.profile, KeepUpToDate::Update)
        .unwrap();
    let mut game = std::process::Command::new("sleep")
        .arg("30")
        .current_dir(&k.game)
        .spawn()
        .unwrap();
    k.release("2.0").await;
    let waiting = k.pass().await;
    game.kill().unwrap();
    game.wait().unwrap();
    assert_eq!(
        waiting,
        KeepOutcome::WaitingForGame {
            updated: vec![a_updated("1.0", "2.0")]
        }
    );
    assert_eq!(k.locked("a"), "2.0", "updates are locked meanwhile");
    assert!(k.game.join("a-1.0.txt").exists());

    assert_eq!(
        k.pass().await,
        KeepOutcome::Deployed {
            updated: vec![a_updated("1.0", "2.0")],
            changed: 2,
        }
    );
}

/// A mod whose update won't download is left where it is, and an issue,
/// while the rest are updated and deployed; a later pass updates it once
/// it can.
#[tokio::test]
async fn a_mod_that_cant_update_doesnt_hold_the_rest_back() {
    let k = kept().await;
    let spec = ModSpec {
        source: "releases".to_owned(),
        id: "c".to_owned(),
        version: None,
    };
    k.pw.add_mod(&k.profile, spec, None, true).await.unwrap();
    k.pw.apply(&k.pw.plan_deploy(&k.profile).await.unwrap())
        .unwrap();
    k.pw.set_keep_up_to_date(&k.profile, KeepUpToDate::Update)
        .unwrap();
    k.releases.broken.lock().unwrap().push("c-2.0".to_owned());
    k.release("2.0").await;

    assert_eq!(
        k.pass().await,
        KeepOutcome::Deployed {
            updated: vec![a_updated("1.0", "2.0")],
            changed: 2,
        }
    );
    assert_eq!(k.locked("a"), "2.0");
    assert_eq!(k.locked("c"), "1.0");
    assert!(k.game.join("a-2.0.txt").exists());
    assert!(k.game.join("c-1.0.txt").exists());
    let record = k.pw.keep_record(&k.profile).unwrap().unwrap();
    assert_eq!(record.skipped.len(), 1);
    assert_eq!(record.skipped[0].key, "releases:c");
    assert_eq!(record.skipped[0].to.as_deref(), Some("2.0"));
    assert!(record.skipped[0].error.contains("won't download"));
    let skipped = |k: &Kept| {
        k.pw.issues(&k.profile)
            .unwrap()
            .into_iter()
            .filter(|i| matches!(i.kind, crate::issue::IssueKind::UpdateSkipped { .. }))
            .collect::<Vec<_>>()
    };
    let issues = skipped(&k);
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].mods, ["c"]);
    assert_eq!(
        issues[0].fix,
        Some(crate::fix::Fix::UpdateMods {
            keys: vec!["releases:c".to_owned()],
            names: vec!["c".to_owned()],
        })
    );

    // still broken: tried again, nothing else to do
    assert_eq!(k.pass().await, KeepOutcome::UpToDate);
    assert_eq!(skipped(&k).len(), 1);

    k.releases.broken.lock().unwrap().clear();
    assert_eq!(
        k.pass().await,
        KeepOutcome::Deployed {
            updated: vec![KeptUpdate {
                key: "releases:c".to_owned(),
                name: "c".to_owned(),
                from: Some("1.0".to_owned()),
                to: Some("2.0".to_owned()),
            }],
            changed: 2,
        }
    );
    assert!(skipped(&k).is_empty());
    assert!(
        k.pw.keep_record(&k.profile)
            .unwrap()
            .unwrap()
            .skipped
            .is_empty()
    );
}

/// Even a profile whose only update can't be made still deploys what else
/// changed, like a sync from another PC.
#[tokio::test]
async fn a_failed_update_doesnt_stop_other_changes_deploying() {
    let k = kept().await;
    k.pw.set_keep_up_to_date(&k.profile, KeepUpToDate::Update)
        .unwrap();
    k.releases.broken.lock().unwrap().push("a-2.0".to_owned());
    k.release("2.0").await;
    k.pw.set_enabled(&k.profile, "b", false).unwrap();
    assert_eq!(
        k.pass().await,
        KeepOutcome::Deployed {
            updated: Vec::new(),
            changed: 1,
        }
    );
    assert_eq!(k.locked("a"), "1.0");
    assert!(!k.game.join("b-1.0.txt").exists());
    let record = k.pw.keep_record(&k.profile).unwrap().unwrap();
    assert_eq!(record.skipped.len(), 1);
}

/// Deploying, undeploying or starting the game again while it's running is
/// in the way of its being stopped, which clears it; something only open in
/// its folder (a terminal) isn't.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn deploying_waits_for_the_game_to_be_stopped() {
    use std::os::unix::fs::PermissionsExt;
    let k = kept().await;
    let target = DeployTarget::Game("my-game".into());
    let mut shell = std::process::Command::new("sleep")
        .arg("30")
        .current_dir(&k.game)
        .spawn()
        .unwrap();
    assert_eq!(k.pw.game_status(&target).unwrap().running, Some(false));
    k.pw.plan_deploy(&k.profile).await.unwrap();
    k.pw.not_already_running(&target).unwrap();

    let exe = k.game.join("game.sh");
    fs::write(&exe, "#!/bin/sh\nsleep 30\n").unwrap();
    fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).unwrap();
    let mut game = std::process::Command::new(&exe).spawn().unwrap();
    assert_eq!(k.pw.game_status(&target).unwrap().running, Some(true));
    for err in [
        k.pw.plan_deploy(&k.profile).await.unwrap_err(),
        k.pw.plan_undeploy(&target).unwrap_err(),
        k.pw.not_already_running(&target).unwrap_err(),
    ] {
        assert!(
            matches!(err.fix(), Some(Fix::StopGame { game, instance: None }) if game == "my-game"),
            "{err:?}"
        );
    }

    let reaper = std::thread::spawn(move || game.wait().unwrap());
    let stopped = k.pw.stop_game(&target).unwrap();
    assert!(stopped.were >= 1 && stopped.left.is_empty(), "{stopped:?}");
    reaper.join().unwrap();
    assert_eq!(k.pw.game_status(&target).unwrap().running, Some(false));
    k.pw.plan_deploy(&k.profile).await.unwrap();
    k.pw.not_already_running(&target).unwrap();
    assert!(
        matches!(shell.try_wait(), Ok(None)),
        "the shell's left alone"
    );
    shell.kill().unwrap();
    shell.wait().unwrap();
}
