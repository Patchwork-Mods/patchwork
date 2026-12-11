//! Removing mods' files from the store that nothing uses any more: mods
//! taken out of every profile, and old versions of ones that were updated.
//!
//! Kept are the store entries that any profile's lockfile (personal layer
//! included) has, any game has deployed, any profile has as its starting
//! files, or any profile, personal layer or shared set lists as a local
//! mod. Entries only the deploy history has
//! are removed, apart from local mods: going back to one of those deploys
//! downloads what it needs again, but a local mod can't be.
//!
//! Entries changed in the last [`GRACE`] are always kept, since one being
//! downloaded or added right now isn't in a lockfile yet.

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

use serde::Serialize;

use super::Patchwork;
use super::local::{LOCAL, is_local_id};
use crate::Result;
use crate::deploy::DeployState;
use crate::error::IoContext;
use crate::fsutil;
use crate::hash::ContentHash;
use crate::lock::Lockfile;
use crate::profile::{ProfileMod, ProfileRef};

/// How new a store entry can be and still be kept, used or not.
const GRACE: Duration = Duration::from_secs(60 * 60);

/// What [`Patchwork::unused_store`] found, or [`Patchwork::clean_store`]
/// removed.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoreCleanup {
    /// Mods' files, counting an archive and its unpacked files as one.
    pub mods: usize,
    pub bytes: u64,
}

impl Patchwork {
    /// What [`Patchwork::clean_store`] would remove, without removing it.
    pub fn unused_store(&self) -> Result<StoreCleanup> {
        self.sweep_store(false, GRACE)
    }

    /// Removes the store entries nothing uses any more; see the module
    /// docs for what's kept.
    pub fn clean_store(&self) -> Result<StoreCleanup> {
        self.sweep_store(true, GRACE)
    }

    /// Entries changed in the last `grace` are kept, used or not.
    pub(super) fn sweep_store(&self, remove: bool, grace: Duration) -> Result<StoreCleanup> {
        let used = self.used_store_entries()?;
        let root = self.paths.store();
        let now = SystemTime::now();
        let mut unused = std::collections::BTreeMap::<String, u64>::new();
        for kind in ["blobs", "trees"] {
            let dir = root.join(kind);
            let entries = match fs::read_dir(&dir) {
                Ok(entries) => entries,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e).at(&dir),
            };
            for entry in entries {
                let entry = entry.at(&dir)?;
                let name = entry.file_name().to_string_lossy().into_owned();
                // leftovers of a download or unpack that never finished
                // are `.<hash>.<random>.tmp`
                let leftover = name.starts_with('.') && name.ends_with(".tmp");
                let Ok(hash) = name.parse::<ContentHash>() else {
                    if !leftover {
                        continue;
                    }
                    if is_recent(&entry.path(), now, grace) {
                        continue;
                    }
                    let bytes = size_of(&entry.path());
                    if remove {
                        remove_entry(&entry.path())?;
                    }
                    *unused.entry(name).or_default() += bytes;
                    continue;
                };
                if used.contains(&hash) || is_recent(&entry.path(), now, grace) {
                    continue;
                }
                let bytes = size_of(&entry.path());
                if remove {
                    remove_entry(&entry.path())?;
                    self.store.forget(&entry.path());
                }
                *unused.entry(hash.to_string()).or_default() += bytes;
            }
        }
        Ok(StoreCleanup {
            mods: unused.keys().filter(|k| !k.starts_with('.')).count(),
            bytes: unused.values().sum(),
        })
    }

    /// Every store entry something still uses.
    fn used_store_entries(&self) -> Result<HashSet<ContentHash>> {
        let mut used = HashSet::new();
        let local = |mods: &[ProfileMod], used: &mut HashSet<ContentHash>| {
            for m in mods {
                if m.source == LOCAL && is_local_id(&m.id) {
                    used.extend(m.id.parse::<ContentHash>().ok());
                }
            }
        };
        let locked = |lock: &Lockfile, used: &mut HashSet<ContentHash>| {
            used.extend(lock.mods.iter().map(|m| m.hash));
        };

        for profile in self.profile_refs()? {
            if let Some(lock) = self.load_lock(&profile)? {
                locked(&lock, &mut used);
            }
            let loaded = self.load_profile(&profile)?;
            local(&loaded.mods, &mut used);
            used.extend(loaded.starting_files);
            if let Some(personal) = self.load_personal(&profile)? {
                local(&personal.mods, &mut used);
            }
            for (mods, lock) in self.deployed_mods(&profile)? {
                local(&mods, &mut used);
                let locals = lock.mods.iter().filter(|m| m.source == LOCAL);
                used.extend(locals.map(|m| m.hash));
            }
        }
        for set in self.all_sets()? {
            local(&set.mods, &mut used);
        }

        // What's deployed links to (or was copied from) the store, and is
        // kept whatever the lockfiles say now, until it's deployed again.
        let store = self.paths.store();
        let dir = self.paths.deployments();
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries {
                let path = entry.at(&dir)?.path();
                if path.extension().is_none_or(|e| e != "json") {
                    continue;
                }
                let Some(state) = fsutil::read_json::<DeployState>(&path)? else {
                    continue;
                };
                for file in state.files.values() {
                    if let Ok(rel) = file.src.strip_prefix(&store)
                        && let Some(name) = rel.iter().nth(1)
                        && let Ok(hash) = name.to_string_lossy().parse()
                    {
                        used.insert(hash);
                    }
                }
            }
        }
        Ok(used)
    }

    /// Every profile's ref, from its folder's name, without reading it.
    fn profile_refs(&self) -> Result<Vec<ProfileRef>> {
        let dir = self.paths.profiles();
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e).at(&dir),
        };
        let mut refs = Vec::new();
        for entry in entries {
            let entry = entry.at(&dir)?;
            if let Ok(profile) = entry.file_name().to_string_lossy().parse::<ProfileRef>()
                && self.profile_file(&profile).is_file()
            {
                refs.push(profile);
            }
        }
        Ok(refs)
    }
}

fn is_recent(path: &Path, now: SystemTime, grace: Duration) -> bool {
    let modified = fs::symlink_metadata(path).and_then(|m| m.modified());
    // one whose age can't be told is kept, to be safe
    modified.map_or(true, |m| {
        now.duration_since(m).map_or(true, |age| age < grace)
    })
}

pub(super) fn size_of(path: &Path) -> u64 {
    walkdir::WalkDir::new(path)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
        .filter_map(|e| e.metadata().ok())
        .map(|m| m.len())
        .sum()
}

fn remove_entry(path: &Path) -> Result<()> {
    let removed = match fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => Err(e),
    };
    removed.at(path)
}
