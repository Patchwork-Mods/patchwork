//! Settings sent over sync (see [`crate::sent`]), waiting for the person
//! they were sent to.
//!
//! The sync layer hands each to [`Patchwork::receive_sent`], which keeps it
//! in the profile's state (`inbox.json`, this computer only) and shows it
//! as an issue until it's taken ([`Patchwork::take_sent`] then
//! [`Patchwork::sent_done`]) or dismissed ([`Patchwork::sent_done`]). The
//! ids of those done with are kept for a while, so one arriving again (an
//! `everyone` entry read at the next sync, or another of the person's
//! computers saying it's done) isn't shown again, and so the sync layer
//! can tell the person's other computers ([`Patchwork::done_sent`]).

use std::collections::BTreeMap;
use std::path::PathBuf;

use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::fix::Fix;
use crate::i18n::and_list_more;
use crate::issue::{Issue, IssueKind, Severity};
use crate::patchwork::Patchwork;
use crate::profile::ProfileRef;
use crate::sent::SentSettings;
use crate::{Error, Result, fsutil, tr};

/// How long the ids of settings done with are kept: longer than a sent
/// entry is kept for (30 days), so it isn't shown again while it's there.
const DONE_KEPT: SignedDuration = SignedDuration::from_hours(24 * 60);

/// Settings someone sent over sync.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Received {
    /// The same on every computer it's sent to, so it's only taken once.
    pub id: Uuid,
    /// Whether a follower is suggesting them for everyone, rather than
    /// someone sending them for the person to have.
    #[serde(default)]
    pub suggestion: bool,
    /// When they were sent.
    pub at: Timestamp,
    /// What was sent; its `from` is who sent it, as they call themselves.
    pub sent: SentSettings,
}

/// What `inbox.json` keeps.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Inbox {
    #[serde(default)]
    received: Vec<Received>,
    /// Those taken or dismissed, by id, with when.
    #[serde(default)]
    done: BTreeMap<Uuid, Timestamp>,
}

impl Inbox {
    fn has(&self, id: Uuid) -> bool {
        self.done.contains_key(&id) || self.received.iter().any(|r| r.id == id)
    }
}

impl Patchwork {
    fn inbox_file(&self, profile: &ProfileRef) -> PathBuf {
        self.profile_state_dir(profile).join("inbox.json")
    }

    fn read_inbox(&self, profile: &ProfileRef) -> Result<Inbox> {
        Ok(fsutil::read_json(&self.inbox_file(profile))?.unwrap_or_default())
    }

    fn save_inbox(&self, profile: &ProfileRef, inbox: &mut Inbox) -> Result<()> {
        let since = Timestamp::now() - DONE_KEPT;
        inbox.done.retain(|_, at| *at > since);
        fsutil::write_json(&self.inbox_file(profile), inbox)
    }

    /// Keeps `received` for the person to look at, unless it's here
    /// already or they're done with it. Returns whether it's new. Settings
    /// for another game than the profile's are dropped.
    pub fn receive_sent(&self, profile: &ProfileRef, received: Received) -> Result<bool> {
        let loaded = self.load_profile(profile)?;
        if loaded.game != received.sent.game || received.sent.count() == 0 {
            return Ok(false);
        }
        let mut inbox = self.read_inbox(profile)?;
        if inbox.has(received.id) {
            return Ok(false);
        }
        inbox.received.push(received);
        self.save_inbox(profile, &mut inbox)?;
        Ok(true)
    }

    /// The settings sent to `profile` over sync that the person hasn't
    /// taken or dismissed yet, oldest first.
    pub fn received_sent(&self, profile: &ProfileRef) -> Result<Vec<Received>> {
        let mut received = self.read_inbox(profile)?.received;
        received.sort_by_key(|r| r.at);
        Ok(received)
    }

    /// The settings received as `id`.
    pub fn received(&self, profile: &ProfileRef, id: Uuid) -> Result<Received> {
        self.read_inbox(profile)?
            .received
            .into_iter()
            .find(|r| r.id == id)
            .ok_or_else(|| Error::invalid(tr!("sent-not-received", id = id.to_string())))
    }

    /// Puts away the settings received as `id`: they've been taken, or
    /// dismissed. Done with already, or never received (another of the
    /// person's computers saying so first), it's noted all the same.
    pub fn sent_done(&self, profile: &ProfileRef, id: Uuid) -> Result<()> {
        let mut inbox = self.read_inbox(profile)?;
        if inbox.done.contains_key(&id) {
            return Ok(());
        }
        inbox.received.retain(|r| r.id != id);
        inbox.done.insert(id, Timestamp::now());
        self.save_inbox(profile, &mut inbox)
    }

    /// The ids of the settings sent to `profile` that are done with here
    /// (see [`Patchwork::sent_done`]), for the person's other computers.
    pub fn done_sent(&self, profile: &ProfileRef) -> Result<Vec<Uuid>> {
        Ok(self.read_inbox(profile)?.done.into_keys().collect())
    }

    /// An issue for each of the settings sent to `profile` waiting to be
    /// looked at.
    pub(crate) fn inbox_issues(&self, profile: &ProfileRef) -> Result<Vec<Issue>> {
        Ok(self
            .received_sent(profile)?
            .into_iter()
            .map(|r| {
                let count = r.sent.count();
                let mods: Vec<String> = r
                    .sent
                    .files
                    .iter()
                    .map(|f| {
                        f.from.clone().unwrap_or_else(|| {
                            let path = f.path.path.as_str();
                            path.rsplit('/').next().unwrap_or(path).to_owned()
                        })
                    })
                    .fold(Vec::new(), |mut names, name| {
                        if !names.contains(&name) {
                            names.push(name);
                        }
                        names
                    });
                let mods = and_list_more(&mods, 3);
                let from = r.sent.from.as_deref();
                let message = match (r.suggestion, from) {
                    (false, Some(from)) => {
                        tr!(
                            "issue-sent-settings",
                            from = from,
                            count = count,
                            mods = mods
                        )
                    }
                    (false, None) => tr!("issue-sent-settings-someone", count = count, mods = mods),
                    (true, Some(from)) => {
                        tr!(
                            "issue-sent-suggestion",
                            from = from,
                            count = count,
                            mods = mods
                        )
                    }
                    (true, None) => {
                        tr!("issue-sent-suggestion-someone", count = count, mods = mods)
                    }
                };
                Issue {
                    severity: Severity::Notice,
                    mods: Vec::new(),
                    message,
                    kind: IssueKind::SentSettings {
                        id: r.id,
                        count,
                        suggestion: r.suggestion,
                    },
                    fix: Some(Fix::LookAtSent { id: r.id }),
                    other_fixes: vec![Fix::DismissSent { id: r.id }],
                }
            })
            .collect())
    }
}
