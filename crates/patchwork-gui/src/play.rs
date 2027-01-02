//! Mods only while playing from patchwork (see `docs/design/play-only.md`):
//! after Play starts a game whose deploy is only for a play, a thread
//! follows it and takes the mods back out once it's exited (core's
//! `Patchwork::after_play`), then tells the window with
//! `patchwork://play-undeployed`. Starting up does the same for games left
//! deployed for a play, which the app was closed during (the daemon steps
//! aside while the app's open, so it's up to the app then).

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use patchwork_core::AfterPlay;
use patchwork_core::deploy::DeployTarget;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::App;

/// How often a followed game is looked for.
const EVERY: Duration = Duration::from_secs(5);

/// The targets (by key) being followed, so a second Play doesn't follow
/// the same game twice.
static FOLLOWING: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// What's deployed to `game` for a play came out, or couldn't, sent to the
/// window as `patchwork://play-undeployed`.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct PlayUndeployed {
    game: String,
    /// Why it couldn't be, if it couldn't: it's tried again the next time
    /// the app starts, or by the daemon.
    error: Option<String>,
}

/// Follows the game in `target` until what's deployed there for a play is
/// out (or nothing is), in a thread of its own. `exited` is set once the
/// game's over for sure: the process that was started has ended, for a game
/// started directly rather than handed over to Steam. It doesn't wait for
/// the game to show up after that.
pub fn follow(handle: AppHandle, target: DeployTarget, exited: Arc<AtomicBool>) {
    if !FOLLOWING.lock().unwrap().insert(target.key()) {
        return;
    }
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(EVERY);
            let ended = exited.load(Ordering::Relaxed);
            match try_after_play(&handle, &target, ended) {
                // something else is at the game's files: next time
                None => continue,
                Some(Ok(AfterPlay::Running | AfterPlay::Waiting)) => continue,
                Some(Ok(AfterPlay::Nothing | AfterPlay::Unknown)) => break,
                Some(done) => {
                    said(&handle, &target, done);
                    break;
                }
            }
        }
        FOLLOWING.lock().unwrap().remove(&target.key());
    });
}

/// Takes the mods out of `target` if the game's done with them, and `None`
/// if it can't be tried now, since a deploy or an update is running.
/// `ended` skips waiting for a game that hasn't shown up.
fn try_after_play(
    handle: &AppHandle,
    target: &DeployTarget,
    ended: bool,
) -> Option<patchwork_core::Result<AfterPlay>> {
    let app = handle.state::<App>();
    let _work = app.work.start().ok()?;
    let _turn = app.jobs.try_lock().ok()?;
    Some(if ended {
        app.pw.end_play(target)
    } else {
        app.pw.after_play(target)
    })
}

/// Tells the window how taking `target`'s mods out went.
fn said(handle: &AppHandle, target: &DeployTarget, done: patchwork_core::Result<AfterPlay>) {
    let error = done.err().map(|e| e.to_string());
    if let Some(e) = &error {
        eprintln!(
            "couldn't take the mods out of {} after playing: {e}",
            target.key()
        );
    }
    let _ = handle.emit(
        "patchwork://play-undeployed",
        PlayUndeployed {
            game: target.game().to_owned(),
            error,
        },
    );
}

/// Takes the mods out of games that were deployed for a play that's over,
/// and follows those still being played, in a thread of its own.
pub fn sweep(handle: AppHandle) {
    std::thread::spawn(move || {
        let done = {
            let app = handle.state::<App>();
            let Ok(_work) = app.work.start() else {
                return;
            };
            let _turn = app.jobs.blocking_lock();
            app.pw.after_plays()
        };
        let done = match done {
            Ok(done) => done,
            Err(e) => {
                eprintln!("couldn't look for games deployed for a play: {e}");
                return;
            }
        };
        for (target, result) in done {
            match result {
                Ok(AfterPlay::Running | AfterPlay::Waiting) => {
                    follow(handle.clone(), target, Arc::default());
                }
                Ok(AfterPlay::Nothing | AfterPlay::Unknown) => {}
                done => said(&handle, &target, done),
            }
        }
    });
}

/// Ends the play that was to start in `target`, when starting the game
/// failed: what was deployed for it comes straight back out. Blocks, so
/// it's for a thread that may.
pub fn failed(handle: &AppHandle, target: &DeployTarget) {
    let app = handle.state::<App>();
    let _turn = app.jobs.blocking_lock();
    match app.pw.end_play(target) {
        Ok(AfterPlay::Undeployed) => said(handle, target, Ok(AfterPlay::Undeployed)),
        Ok(_) => {}
        Err(e) => said(handle, target, Err(e)),
    }
}

/// Whether what's deployed to `target` is only for a play.
pub fn deployed_for_play(app: &App, target: &DeployTarget) -> bool {
    app.pw
        .deploy_state(target)
        .is_ok_and(|state| state.play.is_some())
}
