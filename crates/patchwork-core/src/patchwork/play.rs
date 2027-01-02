//! Mods only while the game's played from patchwork (see
//! [`crate::GameInstall::play_only`] and `docs/design/play-only.md`): Play
//! deploys for a play ([`crate::deploy::DeployState::play`]), and
//! [`Patchwork::after_play`] takes it back out once the game's exited.
//!
//! Nothing is sure to be running when the game exits (the GUI may have been
//! closed, or the computer restarted), so whatever runs next calls it: the
//! GUI following the game it started, `patchwork launch` waiting for it,
//! the daemon every so often, and frontends starting up. It's safe to call
//! any time, as often as anything likes.

use jiff::{SignedDuration, Timestamp};
use serde::Serialize;

use super::Patchwork;
use crate::Result;
use crate::deploy::{DeployPlan, DeployState, DeployTarget, PlayDeploy};
use crate::fsutil;

/// How long a deploy for a play is kept while the game hasn't shown up:
/// Steam can take minutes to start a game (updating it, or pre-caching
/// shaders), and it isn't running until it does.
pub const PLAY_GRACE: SignedDuration = SignedDuration::from_mins(15);

/// What [`Patchwork::after_play`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AfterPlay {
    /// Nothing's deployed only for a play.
    Nothing,
    /// The game's still running.
    Running,
    /// Whether the game's running can't be told, so it's left.
    Unknown,
    /// The game hasn't shown up since it was started, within
    /// [`PLAY_GRACE`].
    Waiting,
    /// The mods were taken back out.
    Undeployed,
}

impl Patchwork {
    /// Whether deploys to `target` are only for a play: the game's set to
    /// have mods only while it's played from patchwork, and `target` is
    /// its own folder (nothing else starts a profile's instance).
    pub fn plays_only(&self, target: &DeployTarget) -> Result<bool> {
        Ok(match target {
            DeployTarget::Game(game) => self.game_install(game)?.is_some_and(|i| i.play_only),
            DeployTarget::Instance { .. } => false,
        })
    }

    /// Marks `plan` as a deploy for a play if its target's deploys are
    /// only for one (see [`Patchwork::plays_only`]), so applying it sets
    /// [`DeployState::play`].
    pub fn for_play(&self, plan: &mut DeployPlan) -> Result<()> {
        plan.for_play = plan.profile.is_some() && self.plays_only(&plan.target)?;
        Ok(())
    }

    /// Notes that the game's just been started from patchwork for what's
    /// deployed to `target`: an earlier play may have been seen and ended,
    /// and this one's given [`PLAY_GRACE`] to show up. If `target`'s
    /// deploys are only for a play (see [`Patchwork::plays_only`]), what's
    /// deployed is made one even if it was deployed by hand, so playing
    /// from patchwork always leaves the game as it was once it's exited; a
    /// deploy by hand only lasts until then.
    pub fn play_started(&self, target: &DeployTarget) -> Result<()> {
        let mut state: DeployState = self.deploy_state(target)?;
        if state.profile.is_none() || !self.plays_only(target)? {
            return Ok(());
        }
        state.play = Some(PlayDeploy::now());
        fsutil::write_json(&self.deploy_state_file(target), &state)
    }

    /// Notes that the game's been seen running, so what's deployed for a
    /// play comes out as soon as it isn't.
    pub(super) fn play_seen(&self, target: &DeployTarget) -> Result<()> {
        self.update_play(target, |play| play.seen = true)
    }

    fn update_play(&self, target: &DeployTarget, f: impl FnOnce(&mut PlayDeploy)) -> Result<()> {
        let mut state: DeployState = self.deploy_state(target)?;
        let Some(play) = &mut state.play else {
            return Ok(());
        };
        let was = *play;
        f(play);
        if *play != was {
            fsutil::write_json(&self.deploy_state_file(target), &state)?;
        }
        Ok(())
    }

    /// Undeploys `target` if what's there is only for a play and the game's
    /// exited, keeping what was built for the next play. Does nothing while
    /// the game's running, nor for [`PLAY_GRACE`] after it's started if it
    /// hasn't been seen running since.
    pub fn after_play(&self, target: &DeployTarget) -> Result<AfterPlay> {
        self.finish_play(target, true)
    }

    /// [`Patchwork::after_play`] without waiting for the game to show up,
    /// for when it didn't start.
    pub fn end_play(&self, target: &DeployTarget) -> Result<AfterPlay> {
        self.finish_play(target, false)
    }

    fn finish_play(&self, target: &DeployTarget, grace: bool) -> Result<AfterPlay> {
        let Some(play) = self.deploy_state(target)?.play else {
            return Ok(AfterPlay::Nothing);
        };
        // notes that it's been seen, if it's running
        match self.game_status(target)?.running {
            Some(true) => return Ok(AfterPlay::Running),
            None => return Ok(AfterPlay::Unknown),
            Some(false) => {}
        }
        if grace && !play.seen && Timestamp::now().duration_since(play.since) < PLAY_GRACE {
            return Ok(AfterPlay::Waiting);
        }
        let mut plan = self.plan_undeploy(target)?;
        plan.after_play = true;
        self.apply(&plan)?;
        Ok(AfterPlay::Undeployed)
    }

    /// [`Patchwork::after_play`] for every game with something deployed
    /// only for a play, with how each went.
    pub fn after_plays(&self) -> Result<Vec<(DeployTarget, Result<AfterPlay>)>> {
        let mut done = Vec::new();
        for target in self.played_targets()? {
            let result = self.after_play(&target);
            done.push((target, result));
        }
        Ok(done)
    }

    /// The games with something deployed only for a play.
    fn played_targets(&self) -> Result<Vec<DeployTarget>> {
        let dir = self.paths.deployments();
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return Ok(Vec::new());
        };
        let mut targets = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(key) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            // instances' keys have a `+`, and are never played only
            if path.extension().is_none_or(|e| e != "json") || key.contains('+') {
                continue;
            }
            let Ok(Some(state)) = fsutil::read_json::<DeployState>(&path) else {
                continue;
            };
            if state.play.is_some() && state.game == key {
                targets.push(DeployTarget::Game(key.to_owned()));
            }
        }
        targets.sort_by_key(DeployTarget::key);
        Ok(targets)
    }
}
