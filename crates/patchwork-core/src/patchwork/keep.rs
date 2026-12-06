//! Keeping profiles up to date in the background; see [`crate::keep`].

use std::fs;
use std::path::PathBuf;

use futures_util::{StreamExt, stream};
use jiff::Timestamp;
use serde::Serialize;

use super::{KnownVersions, Patchwork};
use crate::cancel::Cancel;
use crate::deploy::{Check, DeployOp, DeployTarget};
use crate::error::IoContext;
use crate::fix::{Blocker, Fix};
use crate::fsutil;
use crate::issue::{Issue, IssueKind, Severity};
use crate::keep::{self, KeepOutcome, KeepRecord, KeepUpToDate, KeptUpdate, SkippedUpdate};
use crate::profile::ProfileRef;
use crate::{DeployStatus, Error, Result};

/// How many mods' versions [`Patchwork::available_updates`] fetches at
/// once.
const CONCURRENCY: usize = 8;

/// A locked mod that follows the latest version and has a newer one out,
/// from [`Patchwork::available_updates`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AvailableUpdate {
    /// `<source>:<id>`.
    pub key: String,
    pub name: String,
    pub source: String,
    pub id: String,
    pub from: Option<String>,
    pub to: String,
}

/// What [`Patchwork::available_updates`] found.
#[derive(Debug, Clone, Default, Serialize)]
pub struct FoundUpdates {
    pub updates: Vec<AvailableUpdate>,
    /// Mods whose versions couldn't be fetched.
    pub failures: Vec<UpdateFailure>,
}

/// A mod whose versions [`Patchwork::available_updates`] couldn't fetch.
#[derive(Debug, Clone, Serialize)]
pub struct UpdateFailure {
    /// `<source>:<id>`.
    pub key: String,
    pub name: String,
    pub error: String,
}

impl std::fmt::Display for UpdateFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.name, self.error)
    }
}

impl Patchwork {
    /// The mods updating `profile` would move to a newer version: each
    /// locked mod (dependencies included) that isn't pinned, whose source
    /// lists versions, with a newer one out on the channel the profile
    /// follows it on. Only the mods in `keys` (as `<source>:<id>`) are
    /// checked, if given. Versions fetched at or after `since` are used as
    /// they are, and the rest fetched again.
    ///
    /// The GUI's update preview and keeping profiles up to date both go by
    /// this, so they can't disagree about what an update is.
    pub async fn available_updates(
        &self,
        profile: &ProfileRef,
        keys: Option<&[String]>,
        since: Timestamp,
    ) -> Result<FoundUpdates> {
        let loaded = self.load_profile(profile)?;
        let lookup = self.lookup(&loaded)?;
        let Some(lock) = self.load_lock(profile)? else {
            return Ok(FoundUpdates::default());
        };
        let candidates: Vec<_> = lock
            .mods
            .into_iter()
            .filter(|m| m.requested.is_none() && self.lists_versions(&m.source).unwrap_or(false))
            .filter(|m| keys.is_none_or(|keys| keys.contains(&m.key())))
            .collect();
        let checked: Vec<std::result::Result<Option<AvailableUpdate>, UpdateFailure>> =
            stream::iter(candidates)
                .map(|m| {
                    let (lookup, loaded) = (&lookup, &loaded);
                    async move {
                        let versions = self
                            .versions_since(lookup, &m.source, &m.id, since)
                            .await
                            .map_err(|e| UpdateFailure {
                            key: m.key(),
                            name: m.name.clone(),
                            error: e.to_string(),
                        })?;
                        let key = m.key();
                        let channel = loaded.channel_for(&key);
                        let Some(newest) = versions.newer(channel, m.version.as_deref()) else {
                            return Ok(None);
                        };
                        Ok(Some(AvailableUpdate {
                            to: newest.to_owned(),
                            key,
                            name: m.name,
                            source: m.source,
                            id: m.id,
                            from: m.version,
                        }))
                    }
                })
                .buffered(CONCURRENCY)
                .collect()
                .await;
        let mut found = FoundUpdates::default();
        for result in checked {
            match result {
                Ok(Some(update)) => found.updates.push(update),
                Ok(None) => {}
                Err(failure) => found.failures.push(failure),
            }
        }
        Ok(found)
    }

    /// Every profile kept up to date on this machine, with how.
    pub fn kept_profiles(&self) -> Result<Vec<(ProfileRef, KeepUpToDate)>> {
        let mut kept = Vec::new();
        for (profile, _) in self.profiles()? {
            let level = self.keep_up_to_date(&profile)?;
            if level != KeepUpToDate::Off {
                kept.push((profile, level));
            }
        }
        Ok(kept)
    }

    /// Whether the game is running from `target`'s folder (see
    /// [`keep::running_under`]). `None` if that can't be told, which is
    /// best taken as running. Never for a target that isn't set up.
    pub fn game_running(&self, target: &DeployTarget) -> Result<Option<bool>> {
        let Some(root) = self.target_root(target)? else {
            return Ok(Some(false));
        };
        Ok(keep::running_under(&[root]))
    }

    /// Keeps `profile` up to date, once, as it's set to here (see
    /// [`Patchwork::keep_up_to_date`]): if it updates mods, moves those that
    /// follow the latest version to their newest (as
    /// [`Patchwork::available_updates`] finds them, with versions fetched
    /// within [`KnownVersions::TTL`]), then deploys it if what's deployed
    /// is out of date and the game isn't running.
    ///
    /// A mod that can't be updated (its versions can't be fetched, its new
    /// version won't download, a source needs an API key) stays where it
    /// is, and the rest are updated and deployed without it; it's kept in
    /// the record as skipped, and is an issue, until a pass updates it.
    ///
    /// It's left alone while it isn't deployed or another profile is.
    /// Anything that needs a decision stops it before the game's changed:
    /// a blocker (a file that changed since it was locked, which is also
    /// kept as an issue; a source's missing API key) or files of the
    /// game's own that deploying would move out of the way. A deploy that
    /// fails partway is [`KeepOutcome::Failed`], and isn't tried again
    /// until the user deploys or the next pass. Each deploy is marked in
    /// the profile's history as made by itself.
    ///
    /// What it came to is kept (see [`Patchwork::keep_record`]). Errors
    /// that aren't any of those, like the network being down, are
    /// returned and nothing's kept, so the next pass tries again.
    pub async fn keep_up_to_date_pass(
        &self,
        profile: &ProfileRef,
        cancel: &Cancel,
    ) -> Result<KeepOutcome> {
        let level = self.keep_up_to_date(profile)?;
        if level == KeepUpToDate::Off {
            return Ok(KeepOutcome::Off);
        }
        let before = self.keep_record(profile)?;
        let mut skipped = None;
        let outcome = match self
            .keep_pass(profile, level, before.as_ref(), &mut skipped, cancel)
            .await
        {
            Ok(outcome) => outcome,
            Err(Error::Cancelled) => return Err(Error::Cancelled),
            Err(e) => {
                if let Error::ArtifactChanged(changed) = &e {
                    self.record_changed(profile, changed)?;
                }
                match e.blocker() {
                    Some(blocker) => KeepOutcome::NeedsYou { blocker },
                    None => return Err(e),
                }
            }
        };
        let now = Timestamp::now();
        let mut record = before.unwrap_or(KeepRecord {
            checked: now,
            outcome: KeepOutcome::UpToDate,
            last_change: None,
            last_updated: Vec::new(),
            skipped: Vec::new(),
        });
        record.checked = now;
        if let Some(skipped) = skipped {
            record.skipped = skipped;
        }
        record.outcome = outcome.clone();
        if let KeepOutcome::Deployed { updated, .. } = &outcome {
            record.last_change = Some(now);
            record.last_updated = updated.clone();
        }
        fsutil::write_json(&self.keep_file(profile), &record)?;
        Ok(outcome)
    }

    async fn keep_pass(
        &self,
        profile: &ProfileRef,
        level: KeepUpToDate,
        before: Option<&KeepRecord>,
        skipped: &mut Option<Vec<SkippedUpdate>>,
        cancel: &Cancel,
    ) -> Result<KeepOutcome> {
        let loaded = self.load_profile(profile)?;
        let target = self.deploy_target(&loaded)?;
        match self.deploy_status(profile)? {
            DeployStatus::NotDeployed => return Ok(KeepOutcome::NotDeployed),
            DeployStatus::OtherProfile => {
                let deployed = self
                    .deploy_state(&target)?
                    .profile
                    .and_then(|p| p.parse::<ProfileRef>().ok())
                    .and_then(|p| self.load_profile(&p).ok())
                    .map(|p| p.label());
                return Ok(KeepOutcome::Paused { deployed });
            }
            DeployStatus::Stale | DeployStatus::Deployed => {}
        }
        // updates made while the game was running, still to deploy
        let mut updated = match before.map(|r| &r.outcome) {
            Some(KeepOutcome::WaitingForGame { updated }) => updated.clone(),
            _ => Vec::new(),
        };
        if level == KeepUpToDate::Update {
            let since = Timestamp::now() - KnownVersions::TTL;
            let found = cancel
                .guard(self.available_updates(profile, None, since))
                .await?;
            let mut couldnt: Vec<SkippedUpdate> = found
                .failures
                .into_iter()
                .map(|f| SkippedUpdate {
                    key: f.key,
                    name: f.name,
                    to: None,
                    error: f.error,
                    blocker: None,
                })
                .collect();
            if !found.updates.is_empty() {
                let was = self.load_lock(profile)?;
                couldnt.extend(self.update_each(profile, &found.updates, cancel).await?);
                let now = self.load_lock(profile)?;
                for m in now.iter().flat_map(|l| &l.mods) {
                    let from = was
                        .as_ref()
                        .and_then(|l| l.mods.iter().find(|w| w.key() == m.key()))
                        .map(|w| w.version.clone());
                    // only mods that were there before and moved count
                    let Some(from) = from.filter(|from| *from != m.version) else {
                        continue;
                    };
                    match updated.iter_mut().find(|u| u.key == m.key()) {
                        Some(u) => u.to = m.version.clone(),
                        None => updated.push(KeptUpdate {
                            key: m.key(),
                            name: m.name.clone(),
                            from,
                            to: m.version.clone(),
                        }),
                    }
                }
            }
            for c in &couldnt {
                self.reporter.report(crate::event::Event::Warning(format!(
                    "couldn't update {}: {}",
                    c.name, c.error
                )));
            }
            *skipped = Some(couldnt);
        }
        if self.deploy_status(profile)? == DeployStatus::Deployed {
            return Ok(KeepOutcome::UpToDate);
        }
        if self.game_running(&target)? != Some(false) {
            return Ok(KeepOutcome::WaitingForGame { updated });
        }
        let mut plan = self
            .plan_deploy_checked(profile, Check::Quick, cancel)
            .await?;
        let moved: Vec<String> = plan
            .ops
            .iter()
            .filter_map(|op| match op {
                DeployOp::Backup { dst } => Some(dst.to_string()),
                _ => None,
            })
            .collect();
        if !moved.is_empty() {
            return Ok(KeepOutcome::NeedsYou {
                blocker: moves_files(&loaded.label(), &moved),
            });
        }
        plan.automatic = true;
        let changed = plan.ops.len();
        match self.apply_cancellable(&plan, cancel) {
            Ok(_) => Ok(KeepOutcome::Deployed { updated, changed }),
            Err(Error::Cancelled) => Err(Error::Cancelled),
            Err(e) => Ok(KeepOutcome::Failed {
                error: e.to_string(),
            }),
        }
    }

    /// Moves `updates` to their newest versions, all at once if it can.
    /// If that fails, each is tried on its own, so one that can't be
    /// updated doesn't hold the rest back; those are returned. Nothing's
    /// locked for a try that fails, so each leaves the lockfile as it was.
    async fn update_each(
        &self,
        profile: &ProfileRef,
        updates: &[AvailableUpdate],
        cancel: &Cancel,
    ) -> Result<Vec<SkippedUpdate>> {
        let skip = |u: &AvailableUpdate, e: &Error| SkippedUpdate {
            key: u.key.clone(),
            name: u.name.clone(),
            to: Some(u.to.clone()),
            error: e.to_string(),
            blocker: e.blocker(),
        };
        let keys: Vec<String> = updates.iter().map(|u| u.key.clone()).collect();
        let first = match cancel.guard(self.lock_updating(profile, &keys)).await {
            Ok(_) => return Ok(Vec::new()),
            Err(Error::Cancelled) => return Err(Error::Cancelled),
            Err(e) => e,
        };
        if let [only] = updates {
            return Ok(vec![skip(only, &first)]);
        }
        let mut skipped = Vec::new();
        for u in updates {
            match cancel
                .guard(self.lock_updating(profile, std::slice::from_ref(&u.key)))
                .await
            {
                Ok(_) => {}
                Err(Error::Cancelled) => return Err(Error::Cancelled),
                Err(e) => skipped.push(skip(u, &e)),
            }
        }
        Ok(skipped)
    }

    /// What the last [`Patchwork::keep_up_to_date_pass`] for `profile`
    /// came to, if there's been one since it was last set to be kept up to
    /// date.
    pub fn keep_record(&self, profile: &ProfileRef) -> Result<Option<KeepRecord>> {
        // only a record, so one that can't be read is as good as none
        Ok(fsutil::read_json(&self.keep_file(profile)).unwrap_or(None))
    }

    /// Forgets what passes came to, for a profile no longer kept up to
    /// date.
    pub(super) fn forget_keep_record(&self, profile: &ProfileRef) -> Result<()> {
        let file = self.keep_file(profile);
        if file.exists() {
            fs::remove_file(&file).at(&file)?;
        }
        Ok(())
    }

    /// Clears what was holding `profile` back from being kept up to date,
    /// now that the user's deployed it themselves.
    pub(super) fn deployed_by_hand(&self, profile: &ProfileRef) -> Result<()> {
        let Some(mut record) = self.keep_record(profile)? else {
            return Ok(());
        };
        if record.outcome.held_back()
            || matches!(record.outcome, KeepOutcome::WaitingForGame { .. })
        {
            record.outcome = KeepOutcome::UpToDate;
            fsutil::write_json(&self.keep_file(profile), &record)?;
        }
        Ok(())
    }

    /// The issues with keeping `profile` up to date: what held the last
    /// pass back, if something did (but not a file that changed since it
    /// was locked, which is an issue of its own), and each mod it couldn't
    /// update that's still in the profile.
    pub(super) fn keep_issues(&self, profile: &ProfileRef) -> Result<Vec<Issue>> {
        if self.keep_up_to_date(profile)? == KeepUpToDate::Off {
            return Ok(Vec::new());
        }
        let Some(record) = self.keep_record(profile)? else {
            return Ok(Vec::new());
        };
        let lock = self.load_lock(profile)?;
        let mut issues: Vec<Issue> = record
            .skipped
            .iter()
            .filter_map(|s| {
                let m = lock.as_ref()?.mods.iter().find(|m| m.key() == s.key)?;
                // updated by hand since
                if s.to.is_some() && m.version == s.to {
                    return None;
                }
                Some(skipped_issue(s))
            })
            .collect();
        issues.extend(self.held_back_issue(record.outcome));
        Ok(issues)
    }

    fn held_back_issue(&self, outcome: KeepOutcome) -> Option<Issue> {
        match outcome {
            KeepOutcome::NeedsYou { blocker }
                if !blocker
                    .fixes
                    .iter()
                    .any(|f| matches!(f, Fix::AcceptChanged { .. })) =>
            {
                let mut fixes = blocker.fixes.into_iter();
                Some(Issue {
                    severity: Severity::Error,
                    mods: Vec::new(),
                    message: format!("It isn't being kept up to date: {}", blocker.title),
                    kind: IssueKind::KeepUpToDate {
                        title: blocker.title,
                        detail: blocker.detail,
                    },
                    fix: fixes.next(),
                    other_fixes: fixes.collect(),
                })
            }
            KeepOutcome::Failed { error } => Some(Issue {
                severity: Severity::Error,
                mods: Vec::new(),
                message: format!("It isn't being kept up to date: deploying failed: {error}"),
                kind: IssueKind::KeepUpToDate {
                    title: "Deploying it failed".to_owned(),
                    detail: format!(
                        "Patchwork tried to deploy it to keep it up to date, but that failed \
                         partway: {error}. It won't try again by itself until it's deployed."
                    ),
                },
                fix: Some(Fix::Deploy),
                other_fixes: Vec::new(),
            }),
            _ => None,
        }
    }

    fn keep_file(&self, profile: &ProfileRef) -> PathBuf {
        self.profile_state_dir(profile).join("keep.json")
    }
}

/// The issue for a mod a pass couldn't update: what clears what was in the
/// way, if something was, or else updating it by hand, which shows what
/// goes wrong.
fn skipped_issue(s: &SkippedUpdate) -> Issue {
    let update = Fix::UpdateMods {
        keys: vec![s.key.clone()],
        names: vec![s.name.clone()],
    };
    let (fix, other_fixes) = match &s.blocker {
        Some(blocker) if !blocker.fixes.is_empty() => {
            let mut fixes = blocker.fixes.clone().into_iter();
            (fixes.next(), fixes.collect())
        }
        _ => (Some(update), Vec::new()),
    };
    let to =
        s.to.as_deref()
            .map(|v| format!(" to {v}"))
            .unwrap_or_default();
    Issue {
        severity: Severity::Warning,
        mods: vec![s.name.clone()],
        message: format!(
            "{} couldn't be updated{to} automatically, so it was left as it is: {}",
            s.name, s.error
        ),
        kind: IssueKind::UpdateSkipped {
            key: s.key.clone(),
            to: s.to.clone(),
        },
        fix,
        other_fixes,
    }
}

/// The blocker for a deploy that would move `moved` (files of the game's
/// own, or that something else put there) out of the way, which keeping
/// `label` up to date won't do by itself.
fn moves_files(label: &str, moved: &[String]) -> Blocker {
    let what = match moved {
        [one] => format!("`{one}`"),
        [first, rest @ ..] => format!("{} files, like `{first}`,", rest.len() + 1),
        [] => "files".to_owned(),
    };
    Blocker::new(
        "Deploying would move files out of the way",
        format!(
            "{label} wasn't deployed again to keep it up to date because {what} that \
             Patchwork didn't put there would have to be moved out of the way first. \
             Deploy it to go ahead: they're kept, and put back when it's undeployed."
        ),
        Fix::Deploy,
    )
}
