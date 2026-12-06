//! The `autodeploy` task: keeps the profiles that are set to be kept up to
//! date (see [`patchwork_core::keep`]) deployed, and updated if they ask,
//! while neither the app nor the CLI is running, so a game started from
//! its launcher has what the profile has.
//!
//! It's separate from `updates`, which only ever finds updates, so turning
//! this on is up to each profile. It does nothing unless one is set to.
//!
//! Every so often it runs a pass for each kept profile. While one is
//! waiting for its game to close, it looks every so often (no network,
//! just which programs are running) and runs the passes again once it
//! has. While one is held back by something only the user can decide, it
//! tells them when its game starts, since that's the one sign they're
//! not playing what they expect.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result};
use futures_util::future::BoxFuture;
use jiff::{SignedDuration, Timestamp};
use patchwork_core::Patchwork;
use patchwork_core::cancel::Cancel;
use patchwork_core::deploy::DeployTarget;
use patchwork_core::keep::{self, KeepOutcome, KeptUpdate};
use patchwork_core::profile::ProfileRef;

use crate::task::{Cx, Every, Job, Periodic, Schedule, Task, Wanted};
use crate::updates::list;

/// How often it runs unless `daemon.toml` says.
pub const EVERY: SignedDuration = SignedDuration::from_mins(30);

/// How often it looks at what's running while a game's being waited on or
/// a profile's held back.
const LOOK_EVERY: Duration = Duration::from_secs(15);

pub struct Autodeploy;

impl Task for Autodeploy {
    fn id(&self) -> &'static str {
        "autodeploy"
    }

    fn description(&self) -> &'static str {
        "Keeping profiles up to date in the background"
    }

    fn default_enabled(&self) -> bool {
        true
    }

    fn notifies(&self) -> Option<&'static str> {
        Some("Tell me when mods are updated")
    }

    fn wanted(&self, cx: &Cx) -> Wanted {
        if keep::anything_kept(cx.paths()) {
            Periodic(Passes).wanted(cx)
        } else {
            Wanted::Never
        }
    }

    fn run<'a>(&'a self, pw: &'a Patchwork, cx: &'a Cx) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move { Periodic(Passes).run(pw, cx).await })
    }
}

/// [`Autodeploy`]'s runs: [`Periodic`] keeps them for its schedule.
struct Passes;

impl Job for Passes {
    fn id(&self) -> &'static str {
        Autodeploy.id()
    }

    fn description(&self) -> &'static str {
        Autodeploy.description()
    }

    fn default_enabled(&self) -> bool {
        Autodeploy.default_enabled()
    }

    fn notifies(&self) -> Option<&'static str> {
        Autodeploy.notifies()
    }

    fn schedule(&self) -> Box<dyn Schedule> {
        Box::new(Every(EVERY))
    }

    fn run<'a>(&'a self, pw: &'a Patchwork, cx: &'a Cx) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async move {
            let every = cx.settings().every().ok().flatten().unwrap_or(EVERY);
            let mut told = Told::load(cx);
            let mut changed = false;
            loop {
                let watched = pass_all(pw, cx, &mut told, &mut changed).await?;
                told.save(cx);
                if watched.is_empty() {
                    return Ok(changed);
                }
                // until the next run's due anyway, or a game being waited
                // on closes
                let until = Timestamp::now() + every;
                if !watch(pw, cx, watched, until).await {
                    return Ok(changed);
                }
            }
        })
    }
}

/// A kept profile that's waiting on its game, or held back.
struct Watched {
    profile: ProfileRef,
    label: String,
    target: DeployTarget,
    outcome: KeepOutcome,
}

/// Runs a pass for each kept profile, one at a time, telling the user about
/// what they did. Returns the profiles to keep an eye on.
async fn pass_all(
    pw: &Patchwork,
    cx: &Cx,
    told: &mut Told,
    changed: &mut bool,
) -> Result<Vec<Watched>> {
    let mut watched = Vec::new();
    let mut held = BTreeSet::new();
    for (profile, _) in pw.kept_profiles()? {
        if cx.is_stopping() {
            break;
        }
        let Ok(loaded) = pw.load_profile(&profile) else {
            continue;
        };
        let label = loaded.label();
        let cancel = Cancel::never();
        let outcome = tokio::select! {
            outcome = pw.keep_up_to_date_pass(&profile, &cancel) => outcome,
            // picked up again once the daemon is
            _ = cx.stopping() => break,
        };
        let outcome = match outcome {
            Ok(outcome) => outcome,
            Err(e) => {
                cx.record_error(format!("{label}: couldn't keep it up to date: {e:#}"));
                continue;
            }
        };
        // each mod it couldn't update, told once for each version
        if let Ok(Some(record)) = pw.keep_record(&profile) {
            for skip in &record.skipped {
                let about = format!("{} {}", profile.uuid, skip.key);
                let to = skip.to.clone().unwrap_or_default();
                held.insert(about.clone());
                if told.first(about, &to) {
                    cx.record_error(format!(
                        "{label}: couldn't update {}: {}",
                        skip.name, skip.error
                    ));
                    cx.notify(
                        &format!("Couldn't update {} in {label}", skip.name),
                        &format!(
                            "{}. It was left as it is, and the rest were kept up to date.",
                            skip.error
                        ),
                    )
                    .await;
                }
            }
        }
        match &outcome {
            KeepOutcome::Deployed { updated, .. } => {
                *changed = true;
                let (summary, body) = deployed(&label, updated);
                cx.record(format!("{summary} {body}"));
                cx.notify(&summary, &body).await;
            }
            KeepOutcome::NeedsYou { .. } | KeepOutcome::Failed { .. } => {
                let why = held_back(&outcome);
                held.insert(profile.uuid.to_string());
                if told.first(profile.uuid.to_string(), &why) {
                    cx.record_error(format!("{label}: {why}"));
                    cx.notify(
                        &format!("{label} isn't being kept up to date"),
                        &format!("{why}. Open Patchwork to fix it."),
                    )
                    .await;
                }
            }
            _ => {}
        }
        if outcome.held_back() || matches!(outcome, KeepOutcome::WaitingForGame { .. }) {
            watched.push(Watched {
                target: pw.deploy_target(&loaded)?,
                profile,
                label,
                outcome,
            });
        }
    }
    told.keep_only(&held);
    Ok(watched)
}

/// Looks at whether each watched profile's game is running every
/// [`LOOK_EVERY`] until `until`, telling the user when one held back
/// starts. True if a game that was being waited on has closed, so the
/// passes should run again; false once it's time to stop.
async fn watch(pw: &Patchwork, cx: &Cx, watched: Vec<Watched>, until: Timestamp) -> bool {
    let mut starts = Starts::default();
    let running = |w: &Watched| pw.game_running(&w.target).ok().flatten();
    for w in &watched {
        starts.saw(&w.profile, running(w));
    }
    while Timestamp::now() < until {
        tokio::select! {
            () = tokio::time::sleep(LOOK_EVERY) => {}
            _ = cx.stopping() => return false,
        }
        for w in &watched {
            let now = running(w);
            let started = starts.saw(&w.profile, now);
            match &w.outcome {
                KeepOutcome::WaitingForGame { .. } if now == Some(false) => return true,
                outcome if outcome.held_back() && started => {
                    let why = held_back(outcome);
                    cx.record_error(format!("{}: started while held back: {why}", w.label));
                    cx.notify_always(
                        &format!("{} is running without its latest mods", w.label),
                        &format!("{why}. Open Patchwork to fix it."),
                    )
                    .await;
                }
                _ => {}
            }
        }
    }
    false
}

/// What to tell the user about a profile that was deployed again.
fn deployed(label: &str, updated: &[KeptUpdate]) -> (String, String) {
    if updated.is_empty() {
        return (
            format!("{label} was deployed again"),
            "It had changes that weren't deployed yet.".to_owned(),
        );
    }
    let names: Vec<&str> = updated.iter().map(|u| u.name.as_str()).collect();
    (
        format!("{label} is up to date"),
        format!("Updated {} and deployed it.", list(&names)),
    )
}

/// Why a profile is held back, in a sentence without its full stop.
fn held_back(outcome: &KeepOutcome) -> String {
    match outcome {
        KeepOutcome::NeedsYou { blocker } => blocker.title.clone(),
        KeepOutcome::Failed { error } => format!("Deploying it failed: {error}"),
        other => other.describe(),
    }
}

/// Which games were running when last looked at, to tell when one starts.
#[derive(Default)]
struct Starts(BTreeMap<uuid::Uuid, Option<bool>>);

impl Starts {
    /// Notes whether `profile`'s game is `running` now. True if that's it
    /// starting: it was seen not running last time, and is now. A game
    /// that can't be told about doesn't count either way.
    fn saw(&mut self, profile: &ProfileRef, running: Option<bool>) -> bool {
        let was = self.0.insert(profile.uuid, running).flatten();
        was == Some(false) && running == Some(true)
    }
}

/// What the user's been told about, kept between runs so each is told
/// once: profiles held back (by profile id) and why, and mods that
/// couldn't be updated (by profile id and mod key) and to what version.
#[derive(Default)]
struct Told(BTreeMap<String, String>);

impl Told {
    fn file(cx: &Cx) -> PathBuf {
        cx.dir().join("told.json")
    }

    fn load(cx: &Cx) -> Self {
        // only a record, so one that can't be read is as good as none
        Told(
            fs::read(Self::file(cx))
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or_default(),
        )
    }

    fn save(&self, cx: &Cx) {
        let path = Self::file(cx);
        let saved = path
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .context("couldn't make the task's folder")
            .and_then(|()| Ok(fs::write(&path, serde_json::to_vec(&self.0)?)?));
        if let Err(e) = saved {
            cx.record_error(format!("couldn't remember what was told: {e:#}"));
        }
    }

    /// Whether this is the first time the user's told about `about` for
    /// `why`, noting that they have been.
    fn first(&mut self, about: String, why: &str) -> bool {
        self.0.insert(about, why.to_owned()).as_deref() != Some(why)
    }

    /// Forgets what's no longer the case, so it's told again if it is
    /// later.
    fn keep_only(&mut self, held: &BTreeSet<String>) {
        self.0.retain(|profile, _| held.contains(profile));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(n: u128) -> ProfileRef {
        uuid::Uuid::from_u128(n).to_string().parse().unwrap()
    }

    #[test]
    fn a_game_starting_is_told_once_per_start() {
        let mut starts = Starts::default();
        let p = profile(1);
        // already running when first looked at: not seen starting
        assert!(!starts.saw(&p, Some(true)));
        assert!(!starts.saw(&p, Some(true)));
        assert!(!starts.saw(&p, Some(false)));
        assert!(starts.saw(&p, Some(true)), "started");
        assert!(!starts.saw(&p, Some(true)), "still running");
        assert!(!starts.saw(&p, Some(false)));
        assert!(starts.saw(&p, Some(true)), "started again");
        // couldn't tell in between, so it isn't known to have stopped
        assert!(!starts.saw(&p, None));
        assert!(!starts.saw(&p, Some(true)));
        // each profile on its own
        let q = profile(2);
        assert!(!starts.saw(&q, Some(false)));
        assert!(!starts.saw(&p, Some(false)));
        assert!(starts.saw(&q, Some(true)));
    }

    #[test]
    fn being_held_back_is_told_once_until_it_changes() {
        let mut told = Told::default();
        let p = || profile(1).uuid.to_string();
        assert!(told.first(p(), "a file changed"));
        assert!(!told.first(p(), "a file changed"));
        assert!(told.first(p(), "files would be moved"));
        told.keep_only(&BTreeSet::new());
        assert!(told.first(p(), "files would be moved"));
    }

    #[test]
    fn deploys_name_what_they_updated() {
        let update = |name: &str| KeptUpdate {
            key: format!("s:{name}"),
            name: name.to_owned(),
            from: Some("1".to_owned()),
            to: Some("2".to_owned()),
        };
        assert_eq!(
            deployed("Main", &[update("A"), update("B")]),
            (
                "Main is up to date".to_owned(),
                "Updated A and B and deployed it.".to_owned()
            )
        );
        assert_eq!(deployed("Main", &[]).0, "Main was deployed again");
    }
}
