//! Keeping a profile up to date in the background: redeploying it whenever
//! what's deployed falls behind (a sync from another PC, the game
//! updating), and, if asked, moving its mods to their newest versions
//! first. It's set per profile, on each computer
//! ([`Patchwork::set_keep_up_to_date`](crate::Patchwork::set_keep_up_to_date)),
//! and done a pass at a time by
//! [`Patchwork::keep_up_to_date_pass`](crate::Patchwork::keep_up_to_date_pass),
//! which the daemon runs now and then and the app while it's open.
//!
//! Nothing's deployed while the game is running ([`running_under`]), and
//! nothing that needs a decision is decided: a file that changed since it
//! was locked, a missing API key or files of the game's own that would be
//! moved stop it, and it says so (see [`KeepOutcome::NeedsYou`]).

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::fix::Blocker;
use crate::paths::Paths;
use crate::tr;

/// How much is done to keep a profile up to date.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeepUpToDate {
    /// Nothing: it's deployed when the user deploys it.
    #[default]
    Off,
    /// Deployed again whenever what's deployed is out of date.
    Deploy,
    /// Its mods that follow the latest version are moved to their newest,
    /// then it's deployed again like [`KeepUpToDate::Deploy`].
    Update,
}

impl KeepUpToDate {
    /// As the CLI takes it.
    pub fn as_str(self) -> &'static str {
        match self {
            KeepUpToDate::Off => "off",
            KeepUpToDate::Deploy => "deploy",
            KeepUpToDate::Update => "update",
        }
    }
}

impl std::str::FromStr for KeepUpToDate {
    type Err = crate::Error;

    fn from_str(s: &str) -> crate::Result<Self> {
        match s {
            "off" => Ok(KeepUpToDate::Off),
            "deploy" => Ok(KeepUpToDate::Deploy),
            "update" => Ok(KeepUpToDate::Update),
            _ => Err(crate::Error::invalid(format!(
                "`{s}` isn't a way to keep a profile up to date: use off, deploy or update"
            ))),
        }
    }
}

/// A mod a pass moved to a newer version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeptUpdate {
    /// `<source>:<id>`.
    pub key: String,
    pub name: String,
    pub from: Option<String>,
    pub to: Option<String>,
}

/// A mod a pass couldn't update, which was left where it was while the
/// rest went ahead.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkippedUpdate {
    /// `<source>:<id>`.
    pub key: String,
    pub name: String,
    /// The version it would have moved to, if its versions could be
    /// fetched.
    pub to: Option<String>,
    /// Why it couldn't.
    pub error: String,
    /// What was in the way, if it's something the user can clear (a
    /// source's missing API key, say).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocker: Option<Blocker>,
}

/// What a pass of [`Patchwork::keep_up_to_date_pass`](crate::Patchwork::keep_up_to_date_pass)
/// came to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum KeepOutcome {
    /// The profile isn't kept up to date.
    Off,
    /// What's deployed is what the profile is.
    UpToDate,
    /// The profile isn't deployed, so there's nothing to keep up to date
    /// until it is.
    NotDeployed,
    /// Another profile (`deployed`, by its label) is deployed where this
    /// one would go, so it's left alone until this one's deployed again.
    Paused { deployed: Option<String> },
    /// The profile has changes to deploy, `updated` among them, but the game
    /// is running (or it couldn't be told that it isn't).
    WaitingForGame { updated: Vec<KeptUpdate> },
    /// It was deployed again, with `updated` moved to newer versions;
    /// `changed` files were placed or taken out.
    Deployed {
        updated: Vec<KeptUpdate>,
        changed: usize,
    },
    /// Something the user has to decide is in the way; nothing was changed
    /// in the game.
    NeedsYou { blocker: Blocker },
    /// Deploying failed partway. It isn't tried again on its own, since
    /// it's not known what's in the way.
    Failed { error: String },
}

impl KeepOutcome {
    /// Whether the user has to do something before it's kept up to date
    /// again.
    pub fn held_back(&self) -> bool {
        matches!(
            self,
            KeepOutcome::NeedsYou { .. } | KeepOutcome::Failed { .. }
        )
    }

    /// What it says about the profile `name`, in a sentence ("Main is up
    /// to date").
    pub fn describe(&self, name: &str) -> String {
        match self {
            KeepOutcome::Off => tr!("keep-off", profile = name),
            KeepOutcome::UpToDate => tr!("keep-up-to-date", profile = name),
            KeepOutcome::NotDeployed => tr!("keep-not-deployed", profile = name),
            KeepOutcome::Paused {
                deployed: Some(other),
            } => tr!("keep-paused", profile = name, other = other.as_str()),
            KeepOutcome::Paused { deployed: None } => {
                tr!("keep-paused-another", profile = name)
            }
            KeepOutcome::WaitingForGame { updated } => {
                tr!("keep-waiting", profile = name, count = updated.len())
            }
            KeepOutcome::Deployed { updated, .. } => {
                tr!("keep-deployed", profile = name, count = updated.len())
            }
            KeepOutcome::NeedsYou { blocker } => tr!(
                "keep-needs-you",
                profile = name,
                title = blocker.title.as_str()
            ),
            KeepOutcome::Failed { error } => {
                tr!(
                    "keep-deploy-failed-profile",
                    profile = name,
                    error = error.as_str()
                )
            }
        }
    }
}

/// What the last pass for a profile came to, kept in its state as
/// `keep.json` so it can be shown without running one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeepRecord {
    /// When the last pass ran.
    pub checked: Timestamp,
    pub outcome: KeepOutcome,
    /// When a pass last deployed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_change: Option<Timestamp>,
    /// What the last pass that deployed it updated.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub last_updated: Vec<KeptUpdate>,
    /// The mods the last pass that looked for updates couldn't update.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<SkippedUpdate>,
    /// An update to the game the last pass left to the user, since some of
    /// the profile's mods have nothing that fits it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held_game: Option<HeldGameUpdate>,
}

/// An update to the game a pass left to the user (see
/// [`KeepRecord::held_game`]), which later passes don't look into again
/// until [`HeldGameUpdate::TTL`] has passed, since that resolves every mod.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeldGameUpdate {
    /// The version of the game it's for.
    pub version: String,
    /// When it was looked into.
    pub planned: Timestamp,
}

impl HeldGameUpdate {
    /// How long until it's looked into again, in case the mods that didn't
    /// fit have versions that do by then.
    pub const TTL: jiff::SignedDuration = jiff::SignedDuration::from_hours(6);
}

/// Whether any profile is kept up to date on this machine, going by the
/// profiles' local settings without opening patchwork, for the daemon to
/// tell whether it has anything to do.
pub fn anything_kept(paths: &Paths) -> bool {
    #[derive(Deserialize)]
    struct Kept {
        keep: Option<KeepUpToDate>,
    }
    let Ok(entries) = std::fs::read_dir(paths.profile_state()) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let file = entry.path().join("settings.toml");
        std::fs::read_to_string(file)
            .ok()
            .and_then(|text| toml::from_str::<Kept>(&text).ok())
            .and_then(|k| k.keep)
            .is_some_and(|k| k != KeepUpToDate::Off)
    })
}

pub use crate::running::running_under;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_read_as_the_cli_writes_them() {
        for level in [
            KeepUpToDate::Off,
            KeepUpToDate::Deploy,
            KeepUpToDate::Update,
        ] {
            assert_eq!(level.as_str().parse::<KeepUpToDate>().unwrap(), level);
        }
        assert!("sometimes".parse::<KeepUpToDate>().is_err());
    }
}
