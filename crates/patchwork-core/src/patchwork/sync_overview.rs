//! What of a synced profile goes to whom, for a frontend to show: the
//! profile's own mods and settings go to everyone it's synced with, the
//! personal layer's only to the person's own computers (see
//! [`crate::personal`]), and the rest (game installs, what was deployed,
//! files the game writes that aren't mods' settings) stays on this one.
//! Mods' settings are each the person's own unless the profile syncs them
//! (see [`crate::synced`]), which is read out here by mod.

use serde::Serialize;
use uuid::Uuid;

use super::Patchwork;
use super::config::owner_by_name;
use crate::Result;
use crate::config::same_dest;
use crate::deploy::Dest;
use crate::profile::ProfileRef;
use crate::synced;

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
    /// The config files the profile syncs settings in, by the mod they're
    /// for (those for none last).
    pub settings: Vec<ModSettings>,
    /// Whether it starts instances off with files (a modpack's settings),
    /// which everyone gets as they were when the profile got them.
    pub starting_files: bool,
}

/// One mod's config files with synced settings, from
/// [`SyncOverview::settings`].
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModSettings {
    /// The mod's name, or `None` for the files no mod's known to be for.
    #[serde(rename = "mod")]
    pub name: Option<String>,
    pub files: Vec<SyncedFile>,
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

/// What's synced of one config file, from [`ModSettings::files`]: its
/// rules (see [`crate::synced`]), counted.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncedFile {
    pub path: Dest,
    /// What it says it's for, if it says.
    pub title: Option<String>,
    /// Whether the whole file's synced (but its exceptions).
    pub whole: bool,
    /// How many groups are synced on their own (not within the whole
    /// file).
    pub groups: usize,
    /// How many settings are synced on their own.
    pub settings: usize,
    /// How many exceptions there are under what's synced.
    pub except: usize,
}

impl Patchwork {
    /// What of `profile` is synced with everyone, what only with the
    /// person's own computers, and which mods' settings it syncs.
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

        // What it can find of the files, for their titles and mods.
        let found = self.config_files(profile).unwrap_or_default();
        let mut settings: Vec<ModSettings> = Vec::new();
        for (path, rules) in synced::by_file(&loaded.synced) {
            let info = found.iter().find(|f| same_dest(&f.path, &path));
            let owner = match info {
                Some(f) => f.owner.clone(),
                None => owner_by_name(&loaded, None, &path, None),
            };
            let mut file = SyncedFile {
                title: info.and_then(|f| f.title.clone()),
                path,
                whole: false,
                groups: 0,
                settings: 0,
                except: 0,
            };
            for rule in &rules {
                match rule.at.depth() {
                    0 => file.whole = true,
                    1 => file.groups += 1,
                    _ => file.settings += 1,
                }
                file.except += rule.except.len();
            }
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
        })
    }
}
