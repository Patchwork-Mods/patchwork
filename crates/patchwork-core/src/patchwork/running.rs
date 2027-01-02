//! Whether a game is running, and stopping it (see [`crate::running`]),
//! for a [`DeployTarget`]: the game's folder, or a profile's instance.

use jiff::Timestamp;
use serde::Serialize;

use super::Patchwork;
use crate::deploy::DeployTarget;
use crate::fix::{Fix, ProfileName};
use crate::fsutil;
use crate::launch::{Launch, Started};
use crate::running::{self, GameProcess, Launched, Look, StopCommand};
use crate::{Error, Result, tr};

/// Whether a game's running, as [`Patchwork::game_status`] tells it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameStatus {
    /// `None` when that can't be told.
    pub running: Option<bool>,
    /// Its processes.
    pub processes: Vec<GameProcess>,
    /// When patchwork started it, if it did, and with which launch option.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub launched: Option<LaunchedAt>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchedAt {
    pub at: Timestamp,
    pub option: String,
}

/// How [`Patchwork::stop_game`] went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameStopped {
    /// How many of its processes there were.
    pub were: usize,
    /// Those that couldn't be ended.
    pub left: Vec<GameProcess>,
}

impl Patchwork {
    /// Notes that `launch` started the game in `target`, so it can be
    /// followed (see [`crate::running::Launched`]) until it ends, even
    /// after patchwork restarts.
    pub fn record_launch(
        &self,
        target: &DeployTarget,
        launch: &Launch,
        started: &Started,
    ) -> Result<()> {
        debug_assert_eq!(started.launched.option, launch.option);
        fsutil::write_json(&self.launch_record(target), &started.launched)
    }

    fn launch_record(&self, target: &DeployTarget) -> std::path::PathBuf {
        self.paths
            .data
            .join("running")
            .join(format!("{}.json", target.key()))
    }

    /// How to find the game in `target`. `None` if it hasn't been set up.
    fn look(&self, target: &DeployTarget) -> Result<Option<Look>> {
        let Some(root) = self.target_root(target)? else {
            return Ok(None);
        };
        let prefix = self
            .game_install(target.game())?
            .and_then(|install| install.prefix);
        // only kept while it's of use
        let launched = fsutil::read_json::<Launched>(&self.launch_record(target))
            .ok()
            .flatten();
        Ok(Some(Look {
            roots: vec![root],
            prefix,
            launched,
        }))
    }

    /// Whether the game's running in `target`, and its processes. Only the
    /// game counts, not something else using its files, like a terminal
    /// open in its folder (see [`crate::running`]).
    pub fn game_status(&self, target: &DeployTarget) -> Result<GameStatus> {
        let Some(look) = self.look(target)? else {
            return Ok(GameStatus {
                running: Some(false),
                processes: Vec::new(),
                launched: None,
            });
        };
        let Some(found) = running::find(&look) else {
            return Ok(GameStatus {
                running: None,
                processes: Vec::new(),
                launched: None,
            });
        };
        if !found.launched && look.launched.is_some() {
            // that run's over
            let _ = std::fs::remove_file(self.launch_record(target));
        }
        let launched = look
            .launched
            .filter(|_| found.launched)
            .map(|l| LaunchedAt {
                at: l.at,
                option: l.option,
            });
        // what's deployed only for a play comes out once it isn't
        if !found.game.is_empty()
            && let Err(e) = self.play_seen(target)
        {
            self.reporter.report(crate::event::Event::Warning(format!(
                "couldn't note that the game's running: {e}"
            )));
        }
        Ok(GameStatus {
            running: Some(!found.game.is_empty()),
            processes: found.game,
            launched,
        })
    }

    /// Stops the game running in `target`, if it is: with its runner's way
    /// of stopping it, if it has one, then by ending its processes, which
    /// are given [`running::PATIENCE`] to end by themselves first. Anything
    /// the game hasn't saved is lost. It waits for that, so it can take a
    /// few seconds.
    pub fn stop_game(&self, target: &DeployTarget) -> Result<GameStopped> {
        let Some(look) = self.look(target)? else {
            return Ok(GameStopped {
                were: 0,
                left: Vec::new(),
            });
        };
        let command = self.stop_command(target, &look);
        let stopped = running::stop(&look, command.as_ref(), running::PATIENCE)
            .ok_or_else(|| Error::invalid(tr!("game-status-unknown")))?;
        if stopped.left.is_empty() {
            let _ = std::fs::remove_file(self.launch_record(target));
        }
        Ok(GameStopped {
            were: stopped.were,
            left: stopped.left,
        })
    }

    /// The runner's way of stopping the game: the one it was started with,
    /// if patchwork started it, otherwise the one it would be started with.
    fn stop_command(&self, target: &DeployTarget, look: &Look) -> Option<StopCommand> {
        if let Some(launched) = &look.launched
            && running::find(look).is_some_and(|f| f.launched)
        {
            return launched.stop.clone();
        }
        match target {
            DeployTarget::Game(game) => self.plan_launch(game, None, None).ok()?.stop,
            // started with Java, which has none
            DeployTarget::Instance { .. } => None,
        }
    }

    /// An error with [`Fix::StopGame`] if the game's running in `target`,
    /// for what can't be done while it is, like deploying. Not when that
    /// can't be told, so as not to stand in the way for nothing.
    pub(crate) fn not_while_running(&self, target: &DeployTarget) -> Result<()> {
        if self.game_status(target)?.running != Some(true) {
            return Ok(());
        }
        let name = self.registry().game(target.game())?.value.name.clone();
        Err(Error::blocked(
            tr!("game-running", game = name.as_str()),
            tr!("game-running-title", game = name.as_str()),
            tr!("game-running-detail", game = name.as_str()),
            self.stop_game_fix(target)?,
        ))
    }

    /// An error with [`Fix::StopGame`] if the game's already running in
    /// `target`, before starting it again (which would set its instance up
    /// under it, or run two at once). Stopping it and trying again starts
    /// it afresh. Not when that can't be told.
    pub fn not_already_running(&self, target: &DeployTarget) -> Result<()> {
        if self.game_status(target)?.running != Some(true) {
            return Ok(());
        }
        let name = self.registry().game(target.game())?.value.name.clone();
        Err(Error::blocked(
            tr!("game-already-running", game = name.as_str()),
            tr!("game-running-title", game = name.as_str()),
            tr!("game-already-running-detail", game = name.as_str()),
            self.stop_game_fix(target)?,
        ))
    }

    /// The fix that stops the game running in `target`.
    pub fn stop_game_fix(&self, target: &DeployTarget) -> Result<Fix> {
        Ok(Fix::StopGame {
            game: target.game().to_owned(),
            instance: match target {
                DeployTarget::Game(_) => None,
                DeployTarget::Instance { profile, .. } => Some(ProfileName {
                    id: profile.to_string(),
                    label: self.load_profile(profile)?.label(),
                }),
            },
        })
    }
}
