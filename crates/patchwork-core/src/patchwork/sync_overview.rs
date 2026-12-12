//! What of a synced profile goes to whom, for a frontend to show: the
//! profile's own mods and settings go to everyone it's synced with, the
//! personal layer's only to the person's own computers (see
//! [`crate::personal`]), and the rest (game installs, what was deployed,
//! files the game writes that aren't mods' settings) stays on this one.
//!
//! Where settings changed in game go is picked for each mod's config files
//! here too ([`Patchwork::set_settings_sharing`]), over the person's
//! choice for every profile ([`personal::in_game`]).

use std::collections::BTreeMap;

use serde::Serialize;
use uuid::Uuid;

use super::Patchwork;
use super::config::{add_edits, owner_by_name};
use crate::config::{FileEdits, overlay, same_dest};
use crate::deploy::Dest;
use crate::personal::{self, InGame, Personal};
use crate::profile::ProfileRef;
use crate::set::{merge_config, own_config, sets_config};
use crate::{Error, Result, tr};

/// What of a profile is synced, and with whom, from
/// [`Patchwork::sync_overview`].
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncOverview {
    /// Whether it's synced at all; if not, everything's only here.
    pub synced: bool,
    /// Whether this computer only follows it, so only the person's own
    /// mods and settings can change here.
    pub following: bool,
    /// Mods that go to everyone: the profile's own and its shared sets',
    /// leaving out optional folders'.
    pub everyone: usize,
    /// Mods only on the person's computers: the personal layer's and the
    /// sets it includes personally.
    pub mine: usize,
    /// The profile's optional folders, which go to everyone but each
    /// person opts into.
    pub optional: Vec<OptionalFolder>,
    /// The profile's config files by the mod they're for (those for none
    /// last), with what's changed in them and where settings changed in
    /// game go: those it can change settings in and those it does.
    pub settings: Vec<ModSettings>,
    /// Whether it starts instances off with files (a modpack's settings),
    /// which everyone gets as they were when the profile got them.
    pub starting_files: bool,
    /// Where settings changed in game go for files the person hasn't
    /// picked that for (see [`personal::in_game`]).
    pub in_game: InGame,
}

/// One mod's config files, from [`SyncOverview::settings`].
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModSettings {
    /// The mod's name, or `None` for the files no mod's known to be for.
    #[serde(rename = "mod")]
    pub name: Option<String>,
    pub files: Vec<SyncedSettings>,
}

/// One of a profile's optional folders, from [`SyncOverview::optional`].
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OptionalFolder {
    pub id: Uuid,
    pub name: String,
    pub mods: usize,
    /// Whether the person has any of its mods on.
    pub opted_in: bool,
}

/// The settings changed in one config file, from [`ModSettings::files`].
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncedSettings {
    pub path: Dest,
    /// What it says it's for, if it says.
    pub title: Option<String>,
    /// How many settings the profile and its shared sets change, for
    /// everyone.
    pub everyone: usize,
    /// How many the personal layer (and sets included personally)
    /// change, only for the person, over everyone's.
    pub mine: usize,
    /// The shared sets that change any, by name.
    pub sets: Vec<String>,
    /// Where settings changed in game in it go.
    pub goes_to: InGame,
    /// Whether the person picked that for it, rather than it going by
    /// [`SyncOverview::in_game`].
    pub picked: bool,
}

/// Where settings changed in game go for one profile's config files, from
/// [`Patchwork::sharing`].
pub(super) struct Sharing {
    synced: bool,
    following: bool,
    default: InGame,
    picked: BTreeMap<Dest, InGame>,
}

impl Sharing {
    /// Where those changed in `path` go: the profile's own if it isn't
    /// synced, the person's if they only follow it, otherwise as they
    /// picked for the file or for every profile.
    pub(super) fn of(&self, path: &Dest) -> InGame {
        if !self.synced {
            return InGame::Everyone;
        }
        if self.following {
            return InGame::JustMe;
        }
        self.picked(path).unwrap_or(self.default)
    }

    /// Whether settings saved in the window for `path` are the person's
    /// own unless said otherwise: if they picked that for it, or only
    /// follow the profile. The choice for every profile is only about
    /// changes made in game.
    pub(super) fn saved_just_mine(&self, path: &Dest) -> bool {
        self.synced && (self.following || self.picked(path) == Some(InGame::JustMe))
    }

    fn picked(&self, path: &Dest) -> Option<InGame> {
        self.picked
            .iter()
            .find(|(p, _)| same_dest(p, path))
            .map(|(_, to)| *to)
    }
}

impl Patchwork {
    /// What of `profile` is synced with everyone, what only with the
    /// person's own computers, and where settings changed in game go.
    pub fn sync_overview(&self, profile: &ProfileRef) -> Result<SyncOverview> {
        let loaded = self.load_profile(profile)?;
        let synced = self.is_synced(profile);
        let following = synced && self.is_followed(profile)?;

        let optional_of = |m: &crate::profile::ProfileMod| {
            m.folder
                .and_then(|id| loaded.folders.iter().find(|f| f.id == id && f.optional))
        };
        let mut everyone = 0;
        let mut mine = 0;
        for m in &loaded.mods {
            if loaded.is_personal(m) {
                mine += 1;
            } else if optional_of(m).is_none() {
                everyone += 1;
            }
        }
        let optional = loaded
            .folders
            .iter()
            .filter(|f| f.optional)
            .map(|f| {
                let mods: Vec<_> = loaded
                    .mods
                    .iter()
                    .filter(|m| m.folder == Some(f.id))
                    .collect();
                OptionalFolder {
                    id: f.id,
                    name: f.name.clone(),
                    mods: mods.len(),
                    opted_in: mods.iter().any(|m| m.enabled),
                }
            })
            .collect();

        let mut shared = own_config(&loaded);
        overlay(&mut shared, &sets_config(&loaded, false));
        let personal = sets_config(&loaded, true);
        let sharing = self.sharing(profile)?;
        let count = |config: &FileEdits, path: &Dest| {
            config
                .iter()
                .filter(|(p, _)| same_dest(p, path))
                .flat_map(|(_, edits)| edits.values())
                .map(|v| v.len())
                .sum::<usize>()
        };
        // Every file it can change settings in, if the game's set up to
        // tell, and those it does change settings in either way.
        let mut files: Vec<(Dest, Option<String>, Option<String>)> = self
            .config_files(profile)
            .map(|found| {
                found
                    .into_iter()
                    .map(|f| (f.path, f.owner, f.title))
                    .collect()
            })
            .unwrap_or_default();
        for path in shared.keys().chain(personal.keys()) {
            if !files.iter().any(|(p, _, _)| same_dest(p, path)) {
                files.push((path.clone(), owner_by_name(&loaded, path, None), None));
            }
        }
        let mut settings: Vec<ModSettings> = Vec::new();
        for (path, owner, title) in files {
            let file = SyncedSettings {
                everyone: count(&shared, &path),
                mine: count(&personal, &path),
                sets: loaded
                    .includes
                    .iter()
                    .filter(|i| !i.personal)
                    .filter_map(|i| i.linked.as_ref())
                    .filter(|l| l.config.keys().any(|p| same_dest(p, &path)))
                    .map(|l| l.folder.name.clone())
                    .collect(),
                goes_to: sharing.of(&path),
                picked: sharing.picked(&path).is_some(),
                title,
                path,
            };
            match settings.iter_mut().find(|m| m.name == owner) {
                Some(m) => m.files.push(file),
                None => settings.push(ModSettings {
                    name: owner,
                    files: vec![file],
                }),
            }
        }
        for m in &mut settings {
            m.files.sort_by(|a, b| a.path.cmp(&b.path));
        }
        // by name, those for no mod last
        settings.sort_by(|a, b| match (&a.name, &b.name) {
            (Some(a), Some(b)) => a.to_lowercase().cmp(&b.to_lowercase()),
            (a, b) => b.is_some().cmp(&a.is_some()),
        });

        Ok(SyncOverview {
            synced,
            following,
            everyone,
            mine,
            optional,
            settings,
            starting_files: loaded.starting_files.is_some(),
            in_game: sharing.default,
        })
    }

    /// Where settings changed in game in `profile`'s config files go.
    pub(super) fn sharing(&self, profile: &ProfileRef) -> Result<Sharing> {
        let synced = self.is_synced(profile);
        Ok(Sharing {
            synced,
            following: synced && self.is_followed(profile)?,
            default: personal::in_game(&self.paths),
            picked: self
                .load_personal(profile)?
                .map(|p| p.sharing)
                .unwrap_or_default(),
        })
    }

    /// Picks where settings changed in game in the config files deployed
    /// to `paths` go for `profile`: to everyone it's synced with, or just
    /// to the person (kept in its personal layer, so on their own
    /// computers). Settings saved in the window for them go there by
    /// default too.
    ///
    /// Nothing already saved moves, unless `move_mine`: then, for
    /// everyone, the person's own settings in those files (the personal
    /// layer's, not those of sets included personally) go into the profile,
    /// for everyone too. Profiles only followed can't have any go to
    /// everyone, and those not synced have nowhere personal to keep them.
    pub fn set_settings_sharing(
        &self,
        profile: &ProfileRef,
        paths: &[Dest],
        to: InGame,
        move_mine: bool,
    ) -> Result<()> {
        let mut loaded = self.load_profile(profile)?;
        if !self.is_synced(profile) {
            return Err(Error::invalid(tr!(
                "personal-not-synced",
                profile = loaded.label()
            )));
        }
        if to == InGame::Everyone && self.is_followed(profile)? {
            return Err(Error::invalid(tr!(
                "personal-followed",
                profile = loaded.label()
            )));
        }
        if to == InGame::Everyone && move_mine && loaded.personal().is_some() {
            let mut set = self.included_set(&loaded, loaded.id)?;
            let mut own = own_config(&loaded);
            let mut moved = false;
            for path in paths {
                let found: Vec<Dest> = set
                    .config
                    .keys()
                    .filter(|p| same_dest(p, path))
                    .cloned()
                    .collect();
                for key in found {
                    if let Some(edits) = set.config.remove(&key) {
                        add_edits(&mut own, path, edits);
                        moved = true;
                    }
                }
            }
            if moved {
                self.save_set_config(&set)?;
                if let Some(linked) = loaded
                    .includes
                    .iter_mut()
                    .find(|i| i.set == set.id)
                    .and_then(|i| i.linked.as_mut())
                {
                    linked.config = set.config;
                }
                merge_config(&mut loaded, &own);
                self.save_profile(profile, &loaded)?;
            }
        }
        let mut saved = self
            .load_personal(profile)?
            .unwrap_or_else(|| Personal::new(&loaded.game));
        let before = saved.sharing.clone();
        for path in paths {
            saved.set_sharing(path, to);
        }
        if saved.sharing != before {
            self.save_personal(profile, &saved)?;
            self.profile_changed(profile, false);
        }
        Ok(())
    }
}
