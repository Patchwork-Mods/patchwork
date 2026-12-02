//! A mod's versions as a source lists them, and which of them a mod that
//! isn't pinned gets.
//!
//! Sources say which version they'd pick ([`Versions::default`]), since how
//! they choose differs (Nexus goes by file category, BeatMods by game
//! version). Core alone decides when that's passed over for a newer beta or
//! alpha, going by the mod's [`Channel`], with [`Versions::pick`]. Locking,
//! the update check and the update button all go by that, so they can't
//! disagree.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::Error;
use crate::compat::GameVersions;

/// How stable a version is, as its source labels it. Sources with no such
/// labels call every version a release.
///
/// As a setting, it's the least stable kind of version a mod may move to on
/// its own: `Beta` takes betas and releases, `Alpha` anything.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    #[default]
    Release,
    Beta,
    Alpha,
}

impl Channel {
    pub const ALL: [Channel; 3] = [Channel::Release, Channel::Beta, Channel::Alpha];

    pub fn as_str(self) -> &'static str {
        match self {
            Channel::Release => "release",
            Channel::Beta => "beta",
            Channel::Alpha => "alpha",
        }
    }

    pub fn is_release(&self) -> bool {
        *self == Channel::Release
    }

    /// Whether a mod on this channel may move to a `version` on its own.
    pub fn allows(self, version: Channel) -> bool {
        version <= self
    }
}

impl fmt::Display for Channel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Channel {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Error> {
        Channel::ALL
            .into_iter()
            .find(|c| c.as_str().eq_ignore_ascii_case(s))
            .ok_or_else(|| {
                Error::invalid(format!(
                    "no channel `{s}`; it's one of release, beta or alpha"
                ))
            })
    }
}

/// One version of a mod.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionInfo {
    /// What [`crate::source::Source::resolve`] takes to get this version.
    pub number: String,
    #[serde(default, skip_serializing_if = "Channel::is_release")]
    pub channel: Channel,
    /// The versions of the game it works with, if the source says. Also
    /// what tells which numbers in [`VersionInfo::number`] are game versions
    /// (see [`crate::version::split`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_versions: Option<GameVersions>,
}

impl VersionInfo {
    pub fn release(number: impl Into<String>) -> Self {
        Self {
            number: number.into(),
            channel: Channel::Release,
            game_versions: None,
        }
    }

    /// This, saying it works with `versions` of the game.
    pub fn for_game(mut self, versions: Option<GameVersions>) -> Self {
        self.game_versions = versions;
        self
    }
}

/// Every version of a mod that can be asked for, from
/// [`crate::source::Source::versions`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Versions {
    /// Oldest first, with no number twice.
    pub all: Vec<VersionInfo>,
    /// The one the source resolves the mod to when no version is asked for
    /// (usually the newest release). `None` if none of them would do.
    pub default: Option<String>,
}

impl Versions {
    /// Versions numbered `numbers` (newest first, as most APIs list them,
    /// repeats left out), the newest being the default, all releases.
    pub fn newest_first(numbers: impl IntoIterator<Item = String>) -> Self {
        let mut versions =
            Self::from_newest_first(numbers.into_iter().map(VersionInfo::release), None);
        versions.default = versions.newest().map(str::to_owned);
        versions
    }

    /// `versions` listed newest first (repeats left out), with `default`.
    pub fn from_newest_first(
        versions: impl IntoIterator<Item = VersionInfo>,
        default: Option<String>,
    ) -> Self {
        let mut all: Vec<VersionInfo> = Vec::new();
        for v in versions {
            if !v.number.is_empty() && !all.iter().any(|known| known.number == v.number) {
                all.push(v);
            }
        }
        all.reverse();
        Self { all, default }
    }

    /// The newest of them, whatever its channel.
    pub fn newest(&self) -> Option<&str> {
        self.all.last().map(|v| v.number.as_str())
    }

    pub fn get(&self, number: &str) -> Option<&VersionInfo> {
        self.all.iter().find(|v| v.number == number)
    }

    /// The version a mod on `channel` that isn't pinned gets: the
    /// [`Versions::default`], unless the channel allows betas or alphas and
    /// one it allows is newer, in which case the newest of those.
    pub fn pick(&self, channel: Channel) -> Option<&str> {
        let default = self.default.as_deref();
        if channel.is_release() {
            return default;
        }
        // newer than the default is after it; with no default, anything
        let after = match default.and_then(|d| self.all.iter().position(|v| v.number == d)) {
            Some(i) => &self.all[i + 1..],
            None if default.is_some() => &[][..],
            None => &self.all[..],
        };
        after
            .iter()
            .rev()
            .find(|v| channel.allows(v.channel))
            .map(|v| v.number.as_str())
            .or(default)
    }

    /// The version a mod at `current` on `channel` could move to: the
    /// [`Versions::pick`], unless it's already at it. A mod at no version
    /// in particular has nothing to compare, so no update.
    pub fn newer(&self, channel: Channel, current: Option<&str>) -> Option<&str> {
        let current = current?;
        self.pick(channel).filter(|pick| *pick != current)
    }

    /// The numbers, newest first, for showing them as a list.
    pub fn numbers_newest_first(&self) -> impl Iterator<Item = &str> {
        self.all.iter().rev().map(|v| v.number.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(number: &str, channel: Channel) -> VersionInfo {
        VersionInfo {
            number: number.to_owned(),
            channel,
            game_versions: None,
        }
    }

    /// Like ScalableLux on Fabric 1.21.1: alphas newer than the newest
    /// release.
    fn scalablelux() -> Versions {
        Versions::from_newest_first(
            [
                v("0.3.0-alpha.7", Channel::Alpha),
                v("0.3.0-alpha.5", Channel::Alpha),
                v("0.2.0-beta", Channel::Beta),
                v("0.1.0.1", Channel::Release),
                v("0.1.0", Channel::Release),
            ],
            Some("0.1.0.1".to_owned()),
        )
    }

    #[test]
    fn releases_get_the_sources_default() {
        let versions = scalablelux();
        assert_eq!(versions.pick(Channel::Release), Some("0.1.0.1"));
        assert_eq!(versions.newer(Channel::Release, Some("0.1.0.1")), None);
        assert_eq!(
            versions.newer(Channel::Release, Some("0.1.0")),
            Some("0.1.0.1")
        );
        assert_eq!(versions.newest(), Some("0.3.0-alpha.7"));
    }

    #[test]
    fn channels_take_newer_betas_and_alphas() {
        let versions = scalablelux();
        assert_eq!(versions.pick(Channel::Beta), Some("0.2.0-beta"));
        assert_eq!(versions.pick(Channel::Alpha), Some("0.3.0-alpha.7"));
        assert_eq!(
            versions.newer(Channel::Beta, Some("0.1.0.1")),
            Some("0.2.0-beta")
        );
        // a beta older than the default doesn't count
        let old_beta = Versions::from_newest_first(
            [v("2.0", Channel::Release), v("2.0-beta", Channel::Beta)],
            Some("2.0".to_owned()),
        );
        assert_eq!(old_beta.pick(Channel::Beta), Some("2.0"));
    }

    #[test]
    fn nothing_to_pick() {
        let none = Versions::default();
        assert_eq!(none.pick(Channel::Alpha), None);
        assert_eq!(none.newer(Channel::Release, Some("1.0")), None);
        // a default the list doesn't have stays put
        let odd = Versions {
            all: vec![v("2.0-beta", Channel::Beta)],
            default: Some("1.0".to_owned()),
        };
        assert_eq!(odd.pick(Channel::Beta), Some("1.0"));
        // no default: the newest the channel allows
        let betas = Versions {
            all: vec![v("1.0-beta", Channel::Beta), v("2.0-alpha", Channel::Alpha)],
            default: None,
        };
        assert_eq!(betas.pick(Channel::Release), None);
        assert_eq!(betas.pick(Channel::Beta), Some("1.0-beta"));
    }

    #[test]
    fn lists_are_oldest_first_without_repeats() {
        let versions = Versions::newest_first(["3".into(), "2".into(), "2".into(), "1".into()]);
        let numbers: Vec<&str> = versions.all.iter().map(|v| v.number.as_str()).collect();
        assert_eq!(numbers, ["1", "2", "3"]);
        assert_eq!(versions.default.as_deref(), Some("3"));
        assert_eq!(
            versions.numbers_newest_first().collect::<Vec<_>>(),
            ["3", "2", "1"]
        );
    }

    #[test]
    fn channels_parse_and_order() {
        assert_eq!("Beta".parse::<Channel>().unwrap(), Channel::Beta);
        assert!("nightly".parse::<Channel>().is_err());
        assert!(Channel::Beta.allows(Channel::Release));
        assert!(!Channel::Beta.allows(Channel::Alpha));
    }
}
