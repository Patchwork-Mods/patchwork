//! Mods' versions as the UI shows them: just the mod's own version where
//! the rest of what's written is the game version or mod loader the
//! profile has anyway, so `mc1.21.1-0.15.4-fabric` reads `0.15.4` in a
//! Fabric 1.21.1 profile (see [`patchwork_core::version::split`]), and
//! `[Fabric 1.21.1] Sodium 0.6.0` reads `0.6.0` for the mod named Sodium.

use std::collections::HashMap;

use patchwork_core::compat::GameVersions;
use patchwork_core::game::EnvDefs;
use patchwork_core::version::{self, Hints};
use patchwork_core::versions::{Channel, VersionInfo, Versions};
use patchwork_core::{Lookup, Patchwork};
use serde::Serialize;

/// One of a mod's versions, as dropdowns list them.
#[derive(Clone, Serialize)]
pub struct UiVersion {
    /// What it's asked for by, and what to show when `short` isn't given.
    number: String,
    /// Left out for releases.
    #[serde(skip_serializing_if = "Channel::is_release")]
    channel: Channel,
    /// Just the mod's version and pre-release, if `number` has more than
    /// that and all of it could be told apart.
    #[serde(skip_serializing_if = "Option::is_none")]
    short: Option<String>,
    /// The game versions and tags (mod loaders, ...) in `number` that the
    /// profile doesn't have, which `short` leaves out.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    notes: Vec<String>,
}

/// Tells what's what in versions of mods for one profile (its
/// [`Lookup`]).
pub struct VersionLabels {
    hints: Hints,
    /// What the profile has, by `[env]` axis, the game version included.
    picks: Vec<(String, String)>,
}

impl VersionLabels {
    pub fn new(pw: &Patchwork, lookup: &Lookup) -> Self {
        // a game the registry no longer has has no tags to know of
        let mut hints = pw
            .registry()
            .game(&lookup.game)
            .map(|g| Hints::for_game(&g.value))
            .unwrap_or_default();
        if let Some(version) = lookup.env.get(EnvDefs::VERSION) {
            hints
                .game_versions
                .extend(GameVersions::try_from(vec![version.as_str()]));
        }
        let picks = lookup
            .env
            .iter()
            .map(|(axis, value)| (axis.clone(), value.clone()))
            .collect();
        Self { hints, picks }
    }

    /// `short` and `notes` for [`UiVersion`], `hints` being
    /// [`VersionLabels::hints`] with the mod's names.
    fn label(&self, hints: &Hints, v: &VersionInfo) -> (Option<String>, Vec<String>) {
        let parts = split(hints, v);
        let Some(short) = parts.short().filter(|_| parts.rest.is_empty()) else {
            return (None, Vec::new());
        };
        let picked_version = self
            .picks
            .iter()
            .find(|(axis, _)| axis == EnvDefs::VERSION)
            .map(|(_, v)| v.as_str());
        let games = parts.game.into_iter().filter(|game| {
            picked_version
                .is_none_or(|p| version::compare(game, p) != Some(std::cmp::Ordering::Equal))
        });
        let tags = parts.tags.into_iter().filter(|tag| {
            !self
                .picks
                .iter()
                .any(|(_, value)| value.eq_ignore_ascii_case(tag))
        });
        let notes: Vec<String> = games.chain(tags).collect();
        match short == v.number && notes.is_empty() {
            true => (None, notes),
            false => (Some(short), notes),
        }
    }
}

fn split(hints: &Hints, v: &VersionInfo) -> version::Parts {
    let hints = hints.clone().with_game_versions(v.game_versions.clone());
    version::split(&v.number, &hints)
}

/// Words that all of `versions` have that [`split`] can't place, like the
/// mod's name written some way its `names` don't cover. With one version
/// there's nothing to tell them by.
fn shared_words(versions: &[VersionInfo], hints: &Hints) -> Vec<String> {
    let [first, others @ ..] = versions else {
        return Vec::new();
    };
    if others.is_empty() {
        return Vec::new();
    }
    let rest = |v| {
        split(hints, v)
            .rest
            .into_iter()
            .map(|w| w.to_lowercase())
            .collect::<Vec<_>>()
    };
    let others: Vec<_> = others.iter().map(rest).collect();
    let mut shared = rest(first);
    shared.retain(|w| others.iter().all(|o| o.contains(w)));
    shared
}

/// `versions` newest first, as dropdowns list them, for the mod `names`
/// name (its name, id, ...), which are left out of them. Versions that
/// would look the same shortened show in full.
pub fn ui_versions(versions: &Versions, labels: &VersionLabels, names: &[&str]) -> Vec<UiVersion> {
    let hints = labels.hints.clone().with_names(names.iter().copied());
    let shared = shared_words(&versions.all, &hints);
    let hints = hints.with_names(shared.iter().map(String::as_str));
    let mut listed: Vec<UiVersion> = versions
        .all
        .iter()
        .rev()
        .map(|v| {
            let (short, notes) = labels.label(&hints, v);
            UiVersion {
                number: v.number.clone(),
                channel: v.channel,
                short,
                notes,
            }
        })
        .collect();
    let shown = |v: &UiVersion| {
        (
            v.short.clone().unwrap_or_else(|| v.number.clone()),
            v.notes.clone(),
        )
    };
    let mut seen: HashMap<_, usize> = HashMap::new();
    for v in &listed {
        *seen.entry(shown(v)).or_default() += 1;
    }
    for v in &mut listed {
        if seen[&shown(v)] > 1 {
            v.short = None;
            v.notes.clear();
        }
    }
    listed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(picks: &[(&str, &str)], tags: &[&str]) -> VersionLabels {
        let mut hints = Hints {
            tags: tags.iter().map(|t| t.to_string()).collect(),
            ..Hints::default()
        };
        if let Some((_, v)) = picks.iter().find(|(a, _)| *a == "version") {
            hints.game_versions.extend(GameVersions::try_from(vec![*v]));
        }
        VersionLabels {
            hints,
            picks: picks
                .iter()
                .map(|(a, v)| (a.to_string(), v.to_string()))
                .collect(),
        }
    }

    fn shown(versions: &[&str], labels: &VersionLabels) -> Vec<(String, Vec<String>)> {
        let versions =
            Versions::from_newest_first(versions.iter().map(|v| VersionInfo::release(*v)), None);
        ui_versions(&versions, labels, &[])
            .into_iter()
            .map(|v| (v.short.unwrap_or(v.number), v.notes))
            .collect()
    }

    #[test]
    fn leaves_out_what_the_profile_has() {
        let fabric = labels(
            &[("version", "1.21.1"), ("loader", "fabric")],
            &["fabric", "quilt", "forge", "neoforge"],
        );
        let none = Vec::<String>::new;
        assert_eq!(
            shown(
                &[
                    "mc1.21.1-0.15.4-fabric",
                    "1.18.4+1.21.1-fabric",
                    "11.0.5",
                    "2.0+1.21.1-forge"
                ],
                &fabric
            ),
            [
                ("0.15.4".to_owned(), none()),
                ("1.18.4".to_owned(), none()),
                ("11.0.5".to_owned(), none()),
                ("2.0".to_owned(), vec!["forge".to_owned()]),
            ]
        );
    }

    #[test]
    fn shows_in_full_what_it_cant_tell_apart() {
        let fabric = labels(&[("version", "1.21.1"), ("loader", "fabric")], &["fabric"]);
        // `hotfix` could be anything, and two `0.6.0`s would look the same
        assert_eq!(
            shown(
                &["0.6.0-1.21.1-hotfix", "0.6.0+1.21.1", "0.6.0+1.21.1-fabric"],
                &fabric
            ),
            [
                ("0.6.0-1.21.1-hotfix".to_owned(), vec![]),
                ("0.6.0+1.21.1".to_owned(), vec![]),
                ("0.6.0+1.21.1-fabric".to_owned(), vec![]),
            ]
        );
    }

    #[test]
    fn leaves_out_the_mods_name() {
        let neoforge = labels(
            &[("version", "1.21.1"), ("loader", "neoforge")],
            &["fabric", "neoforge"],
        );
        let versions = |names: &[&str]| {
            let all = Versions::from_newest_first(
                [
                    "[NeoForge 1.21.1] Sodium 0.6.1",
                    "[Fabric 1.21.1] Sodium 0.6.1",
                ]
                .map(VersionInfo::release),
                None,
            );
            ui_versions(&all, &neoforge, names)
                .into_iter()
                .map(|v| v.short.unwrap_or(v.number))
                .collect::<Vec<_>>()
        };
        assert_eq!(versions(&["Sodium"]), ["0.6.1", "0.6.1"]);
        // without its name, it's what all of them have
        assert_eq!(versions(&[]), ["0.6.1", "0.6.1"]);
        // ...but one version alone can't say
        let one = Versions::from_newest_first([VersionInfo::release("Sodium 0.6.1")], None);
        assert_eq!(ui_versions(&one, &neoforge, &[])[0].short, None);
    }
}
