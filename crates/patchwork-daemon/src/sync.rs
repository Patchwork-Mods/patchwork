//! The `sync` task: keeps synced profiles in step (see [`patchwork_sync`])
//! while neither the app nor the CLI is running, and keeps a note of what
//! it changed for the app to show the next time it opens
//! ([`take_missed`]).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use futures_util::future::BoxFuture;
use jiff::Timestamp;
use patchwork_core::issue::{Issue, IssueKind};
use patchwork_core::paths::Paths;
use patchwork_core::profile::ProfileRef;
use patchwork_core::{Patchwork, tr};
use patchwork_sync::{Node, Outcome, devices_linked, synced_profiles};
use serde::{Deserialize, Serialize};

use crate::notify::Place;
use crate::task::{Cx, Task, Wanted};

/// How many syncs [`take_missed`] can return; older ones are forgotten.
const MISSED_KEPT: usize = 200;

pub struct Sync;

impl Task for Sync {
    fn id(&self) -> &'static str {
        "sync"
    }

    fn description(&self) -> String {
        tr!("task-sync")
    }

    fn default_enabled(&self) -> bool {
        true
    }

    fn notifies(&self) -> Option<String> {
        Some(tr!("task-sync-notify"))
    }

    fn wanted(&self, cx: &Cx) -> Wanted {
        let dir = cx.paths().sync();
        let anything = synced_profiles(&dir).is_ok_and(|s| !s.is_empty())
            || devices_linked(&dir).unwrap_or(false);
        if anything { Wanted::Now } else { Wanted::Never }
    }

    fn run<'a>(&'a self, pw: &'a Patchwork, cx: &'a Cx) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let dir = cx.paths().sync();
            let node = Node::spawn(&dir).await.context("couldn't start syncing")?;
            let missed = missed_file(&dir);
            let (synced, mut to_check) = tokio::sync::mpsc::unbounded_channel();
            let on_sync = |outcome: Result<Outcome>| {
                if let Ok(o) = &outcome {
                    let _ = synced.send(o.profile.clone());
                }
                record_outcome(cx, &missed, pw, outcome);
            };
            let notify = async {
                let mut told = Told::load(cx);
                while let Some(profile) = to_check.recv().await {
                    notify_synced(pw, cx, &profile, &mut told).await;
                }
            };
            let result = tokio::select! {
                result = node.run(pw, on_sync) => result.context("syncing stopped"),
                () = notify => Ok(()),
                _ = cx.stopping() => Ok(()),
            };
            if let Err(e) = node.shutdown().await {
                cx.record_error(format!("couldn't stop syncing cleanly: {e:#}"));
            }
            result
        })
    }
}

/// Tells the user about what a sync brought in that they'd want to know
/// about: settings someone sent, a name someone suggested, a folder someone
/// changed, and what a sync left in the way of deploying (a mod whose file
/// changed, mods that can't be downloaded, a shared set that isn't here).
/// Anything else wrong with the profile (a mod loader that isn't
/// installed, say) is about this computer, not the sync, so it waits in
/// the app's problems for when the user looks. Each is told once, even
/// across restarts (see [`Told`]), until it's cleared.
async fn notify_synced(pw: &Patchwork, cx: &Cx, profile: &ProfileRef, told: &mut Told) {
    let Ok(issues) = pw.issues(profile) else {
        return;
    };
    let label = pw
        .load_profile(profile)
        .map(|p| p.label())
        .unwrap_or_else(|_| profile.to_string());
    let mut now = BTreeSet::new();
    for issue in issues {
        let Some(kind) = Told::kind(&issue) else {
            continue;
        };
        now.insert(kind.clone());
        if told.has(profile, &kind) {
            continue;
        }
        let why = issue.message.as_str();
        let (title, body) = match &issue.kind {
            IssueKind::SentSettings { .. } => (
                tr!("sent-notify-title", profile = label.as_str()),
                tr!("open-to-look", why = why),
            ),
            IssueKind::NameSuggested { .. } | IssueKind::FolderChanged { .. } => {
                (label.clone(), tr!("open-to-choose", why = why))
            }
            _ => (
                tr!("needs-attention", profile = label.as_str()),
                tr!("open-to-fix", why = why),
            ),
        };
        cx.notify(&title, &body, Place::Problems(profile.uuid))
            .await;
    }
    told.set(profile, now);
    told.save(cx);
}

/// What [`notify_synced`] has told the user about, by profile, kept in
/// the task's folder so a restart (each login) doesn't tell it again.
#[derive(Default, Serialize, Deserialize)]
struct Told(BTreeMap<uuid::Uuid, BTreeSet<String>>);

impl Told {
    fn file(cx: &Cx) -> PathBuf {
        cx.dir().join("told.json")
    }

    fn load(cx: &Cx) -> Self {
        // only a record, so one that can't be read is as good as none
        fs::read(Self::file(cx))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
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

    /// What `issue` is told as, if it's something a sync brings in that's
    /// worth a notification.
    fn kind(issue: &Issue) -> Option<String> {
        let worth = match &issue.kind {
            IssueKind::SentSettings { .. }
            | IssueKind::NameSuggested { .. }
            | IssueKind::FolderChanged { .. } => true,
            IssueKind::ArtifactChanged { .. }
            | IssueKind::DownloadBlocked { .. }
            | IssueKind::MissingSet { .. } => issue.fix.is_some(),
            _ => false,
        };
        worth.then(|| serde_json::to_string(&issue.kind).ok())?
    }

    fn has(&self, profile: &ProfileRef, kind: &str) -> bool {
        self.0.get(&profile.uuid).is_some_and(|k| k.contains(kind))
    }

    /// Notes that `profile`'s told issues are `now`, forgetting any that
    /// have been cleared, so they're told again if they come back.
    fn set(&mut self, profile: &ProfileRef, now: BTreeSet<String>) {
        if now.is_empty() {
            self.0.remove(&profile.uuid);
        } else {
            self.0.insert(profile.uuid, now);
        }
    }
}

/// Records what a sync did, as `patchwork sync run` would print it.
fn record_outcome(cx: &Cx, missed_path: &Path, pw: &Patchwork, outcome: Result<Outcome>) {
    let outcome = match outcome {
        Ok(outcome) => outcome,
        Err(e) => {
            cx.record_error(format!("sync failed: {e:#}"));
            return;
        }
    };
    let label = pw
        .load_profile(&outcome.profile)
        .map(|p| p.label())
        .unwrap_or_else(|_| outcome.profile.to_string());
    match &outcome.applied {
        _ if outcome.moved => cx.record_error(tr!("sync-moved", profile = label.as_str())),
        Some(applied) if applied.created => cx.record(tr!("sync-added", profile = label.as_str())),
        Some(applied) if applied.changed => {
            cx.record(tr!("sync-updated", profile = label.as_str()))
        }
        _ => {}
    }
    let missed = Missed {
        at: Timestamp::now(),
        profile: outcome.profile.uuid,
        created: outcome.applied.as_ref().is_some_and(|a| a.created),
        changed: outcome.applied.as_ref().is_some_and(|a| a.changed),
        received_files: outcome.received_files,
        warnings: outcome.warnings.clone(),
    };
    if (missed.created || missed.changed || !missed.warnings.is_empty())
        && let Err(e) = save_missed(missed_path, missed)
    {
        cx.record_error(format!("couldn't save what changed for the app: {e:#}"));
    }
    if outcome.received_files > 0 {
        cx.record(tr!(
            "sync-received-files",
            profile = label.as_str(),
            count = outcome.received_files
        ));
    }
    for warning in outcome.warnings {
        cx.record_error(format!("{label}: {warning}"));
    }
}

fn missed_file(dir: &Path) -> PathBuf {
    dir.join("missed.json")
}

/// A sync the daemon did that changed a profile, or went wrong, which the
/// app shows the next time it opens (see [`take_missed`]).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Missed {
    pub at: Timestamp,
    pub profile: uuid::Uuid,
    /// It arrived on this computer.
    pub created: bool,
    pub changed: bool,
    /// How many local mods' files came from other computers.
    pub received_files: usize,
    pub warnings: Vec<String>,
}

fn read_missed(path: &Path) -> Result<Vec<Missed>> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).with_context(|| path.display().to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e).with_context(|| path.display().to_string()),
    }
}

fn save_missed(path: &Path, missed: Missed) -> Result<()> {
    // one that can't be read is started afresh, rather than never saved to
    let mut all = read_missed(path).unwrap_or_default();
    all.push(missed);
    // nobody's looked in a long while, so the oldest can go
    if all.len() > MISSED_KEPT {
        all.drain(..all.len() - MISSED_KEPT);
    }
    fs::write(path, serde_json::to_vec(&all)?).with_context(|| path.display().to_string())
}

/// What the daemon synced since this was last called, oldest first, which
/// is then forgotten. Call with patchwork open, so the daemon's paused and
/// can't be adding to it.
pub fn take_missed(paths: &Paths) -> Result<Vec<Missed>> {
    let path = missed_file(&paths.sync());
    let missed = read_missed(&path)?;
    if !missed.is_empty() {
        fs::remove_file(&path).with_context(|| path.display().to_string())?;
    }
    Ok(missed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn missed(n: u128) -> Missed {
        Missed {
            at: Timestamp::now(),
            profile: uuid::Uuid::from_u128(n),
            created: false,
            changed: true,
            received_files: 0,
            warnings: Vec::new(),
        }
    }

    #[test]
    fn only_what_a_sync_brings_in_is_told_and_only_once() {
        // about this computer, not the sync: waits in the app
        let missing = Issue::game_setup_missing("Celeste", "everest", "Everest");
        assert_eq!(Told::kind(&missing), None);
        let suggested = Issue {
            severity: patchwork_core::issue::Severity::Warning,
            mods: Vec::new(),
            message: "Someone suggests calling it Survival".to_owned(),
            kind: IssueKind::NameSuggested {
                name: "Survival".to_owned(),
            },
            fix: None,
            other_fixes: Vec::new(),
        };
        let kind = Told::kind(&suggested).expect("a suggestion is told");
        let p: ProfileRef = uuid::Uuid::from_u128(1).to_string().parse().unwrap();
        let mut told = Told::default();
        assert!(!told.has(&p, &kind));
        told.set(&p, BTreeSet::from([kind.clone()]));
        // as a restart reads it back
        let mut told: Told = serde_json::from_slice(&serde_json::to_vec(&told).unwrap()).unwrap();
        assert!(told.has(&p, &kind));
        // cleared, so told again if it comes back
        told.set(&p, BTreeSet::new());
        assert!(!told.has(&p, &kind));
    }

    #[test]
    fn missed_syncs_are_kept_until_taken_and_only_so_many() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::rooted(tmp.path());
        let dir = paths.sync();
        fs::create_dir_all(&dir).unwrap();
        assert!(take_missed(&paths).unwrap().is_empty());
        for n in 0..MISSED_KEPT as u128 + 5 {
            save_missed(&missed_file(&dir), missed(n)).unwrap();
        }
        let taken = take_missed(&paths).unwrap();
        assert_eq!(taken.len(), MISSED_KEPT);
        // the oldest went
        assert_eq!(taken[0].profile, uuid::Uuid::from_u128(5));
        assert!(take_missed(&paths).unwrap().is_empty());
    }
}
