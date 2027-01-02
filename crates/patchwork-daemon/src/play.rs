//! The `after-play` task: takes the mods back out of games that were
//! deployed only for a play (see `docs/design/play-only.md`), once the
//! game's closed, when nothing else is there to: the app was closed while
//! the game ran, or `patchwork launch --no-wait` started it.
//!
//! It does nothing unless a game's deployed for a play, which it tells
//! from the files, without opening patchwork. While one is, it looks every
//! [`LOOK_EVERY`], keeping patchwork open while a game's being played (or
//! is still starting), and letting go of it otherwise. Taking the mods out
//! is what the user asked for by turning the setting on, so it's only
//! noted in the log, not a notification.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::Duration;

use anyhow::Result;
use futures_util::future::BoxFuture;
use jiff::{SignedDuration, Timestamp};
use patchwork_core::deploy::DeployTarget;
use patchwork_core::{AfterPlay, Patchwork, played_targets, tr};

use crate::task::{Cx, Task, Wanted};

/// How often it looks at whether a game deployed for a play has closed.
pub const LOOK_EVERY: Duration = Duration::from_secs(60);

#[derive(Default)]
pub struct AfterPlays {
    /// When it last looked and found nothing it could do yet, because
    /// whether the game's running can't be told, say; it looks again
    /// [`LOOK_EVERY`] after.
    looked: Mutex<Option<Timestamp>>,
    /// The last error for each game, so each is logged once.
    failed: Mutex<BTreeMap<String, String>>,
}

impl Task for AfterPlays {
    fn id(&self) -> &'static str {
        "after-play"
    }

    fn description(&self) -> String {
        tr!("task-after-play")
    }

    fn default_enabled(&self) -> bool {
        true
    }

    fn wanted(&self, cx: &Cx) -> Wanted {
        if played_targets(cx.paths()).is_empty() {
            return Wanted::Never;
        }
        match *self.looked.lock().unwrap() {
            None => Wanted::Now,
            Some(looked) => Wanted::At(looked + every()),
        }
    }

    fn run<'a>(&'a self, pw: &'a Patchwork, cx: &'a Cx) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            loop {
                let playing = self.look(pw, cx)?;
                *self.looked.lock().unwrap() = Some(Timestamp::now());
                // Nothing being played: let go of patchwork, and look again
                // once `wanted` says.
                if !playing {
                    return Ok(());
                }
                tokio::select! {
                    () = tokio::time::sleep(LOOK_EVERY) => {}
                    _ = cx.stopping() => return Ok(()),
                }
            }
        })
    }
}

impl AfterPlays {
    /// Takes the mods out of each game deployed for a play that's over,
    /// noting it in the log. True if a game's still being played (or is
    /// still starting).
    fn look(&self, pw: &Patchwork, cx: &Cx) -> Result<bool> {
        let results = pw.after_plays()?;
        let mut failed = self.failed.lock().unwrap();
        failed.retain(|game, _| results.iter().any(|(t, _)| t.game() == game));
        let mut playing = false;
        for (target, result) in results {
            let game = target.game().to_owned();
            match result {
                Ok(done) => {
                    failed.remove(&game);
                    match done {
                        AfterPlay::Undeployed => {
                            cx.record(tr!("after-play-undeployed", game = name(pw, &target)));
                        }
                        AfterPlay::Running | AfterPlay::Waiting => playing = true,
                        AfterPlay::Nothing | AfterPlay::Unknown => {}
                    }
                }
                Err(e) => {
                    let error = format!("{e:#}");
                    if failed.get(&game) != Some(&error) {
                        cx.record_error(tr!(
                            "after-play-failed",
                            game = name(pw, &target),
                            error = error.as_str()
                        ));
                        failed.insert(game, error);
                    }
                }
            }
        }
        Ok(playing)
    }
}

fn every() -> SignedDuration {
    SignedDuration::try_from(LOOK_EVERY).unwrap_or(SignedDuration::from_mins(1))
}

/// The game's name, for the log.
fn name(pw: &Patchwork, target: &DeployTarget) -> String {
    pw.registry()
        .game(target.game())
        .map_or_else(|_| target.game().to_owned(), |g| g.value.name.clone())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::Arc;

    use patchwork_core::paths::Paths;
    use tokio::sync::watch;

    use super::*;
    use crate::TaskSettings;

    fn cx(paths: Paths) -> Cx {
        Cx {
            paths,
            settings: TaskSettings::default(),
            id: "after-play",
            stopping: watch::Sender::new(false).subscribe(),
            record: Arc::new(|_, _| {}),
        }
    }

    fn deployed(paths: &Paths, key: &str, play: bool) {
        let play = if play {
            r#","play":{"since":"2027-01-02T00:00:00Z"}"#
        } else {
            ""
        };
        let game = key.split('+').next().unwrap();
        fs::create_dir_all(paths.deployments()).unwrap();
        fs::write(
            paths.deployments().join(format!("{key}.json")),
            format!(r#"{{"schema":1,"game":"{game}","profile":null,"root":"/g"{play}}}"#),
        )
        .unwrap();
    }

    #[test]
    fn wanted_only_while_a_game_is_deployed_for_a_play() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::rooted(tmp.path());
        let task = AfterPlays::default();
        let cx = cx(paths.clone());
        assert_eq!(task.wanted(&cx), Wanted::Never, "nothing deployed");

        deployed(&paths, "ror2", false);
        deployed(&paths, "minecraft+abc", true);
        assert_eq!(
            task.wanted(&cx),
            Wanted::Never,
            "deployed for good, and instances are never for a play"
        );

        deployed(&paths, "ftl", true);
        assert_eq!(task.wanted(&cx), Wanted::Now);
        let looked = Timestamp::now();
        *task.looked.lock().unwrap() = Some(looked);
        assert_eq!(task.wanted(&cx), Wanted::At(looked + every()));
    }
}
