//! Keeping a profile in step between machines, as key/value entries.
//!
//! A synced profile is a set of entries, each a key and a JSON value, of the
//! kind a replicated key/value store (iroh-docs) keeps the newest of for
//! each key, whoever wrote it. So that two people's changes both survive
//! when they're made at once, each mod is its own entry, as is each mod's
//! locked version:
//!
//! - `format`: [`SYNC_FORMAT`], so peers can tell they can't read each other
//! - `profile`: its id, game, name, hidden tags, `env` picks and channel
//! - `mod/<source>:<id>`: a [`ProfileMod`]
//! - `order`: the mods' load order, as `<source>:<id>` keys. It's one entry,
//!   so of two reorders made at once only one survives. Mods it doesn't
//!   mention (added while someone else reordered) go at the end. Each mod's
//!   priority is part of its own entry, so changes to priorities made at
//!   once all survive.
//! - `ext/<id>`: what extension `<id>` keeps for the profile (see
//!   [`Profile::ext`]), so two extensions' changes made at once both
//!   survive. What extensions keep for a mod is part of the mod's entry.
//! - `folder/<id>`: a [`Folder`]'s name, and whether it's optional. Which
//!   folder a mod is in is part of the mod's entry, so mods moved between
//!   folders at once all survive. Older builds ignore these, and drop
//!   mods' folders when they change them, which only changes how the list
//!   is shown. An optional folder's mods are published off: each person
//!   opts in for themselves (see [`crate::personal::OptIn`]).
//! - `config/<path>`: the settings changed in the config file deployed to
//!   `<path>` (see [`Profile::config`]), so changes to different files
//!   made at once all survive
//! - `synced/<path>`: what's synced of the settings in the config file
//!   deployed to `<path>` (see [`Profile::synced`]), as a list of its
//!   rules without their `file`, so syncing different files made at once
//!   all survive. Its own entry, so a change to what's synced and a change
//!   to the file's settings made at once both survive too.
//! - `accept/<source>:<id>`: the version requirements of that mod the
//!   user has said are fine (see [`Profile::accepts`]), as a map of the
//!   dependency's `source:id` to the requirement
//! - `without/<source>:<id>`: the dependencies the user has said that mod
//!   goes without (see [`Profile::without`]), as a list of `source:id`s.
//!   Older builds ignore it, and lock those dependencies (or fail to).
//! - `with/<source>:<id>`: the dependencies the profile adds to that mod,
//!   which its source didn't list (see [`Profile::with`]), as a list of
//!   `source:id`s. Older builds ignore it, and leave them out.
//! - `not-needed/<source>:<id>`: what the user has said that mod doesn't
//!   need, though its files say it does (see [`Profile::not_needed`]), as
//!   a list of the ids the game knows them by. Older builds ignore it, and
//!   point them out.
//! - `off/<source>:<id>`: `true` for a dependency the user has turned off
//!   (see [`Profile::disabled_dependencies`]). Older builds ignore it, and
//!   deploy the dependency.
//! - `pin/<source>:<id>`: the version the user has pinned that dependency
//!   to (see [`Profile::dependency_versions`]), or `null` once it's
//!   unpinned. Older builds ignore it, and lock the dependency's newest
//!   version.
//! - `lock/<source>:<id>`: a [`LockedMod`], for mods and their dependencies.
//!   Whoever changes the profile relocks it and publishes what changed, so
//!   other machines take the lockfile as it is rather than resolving again.
//!   Locked mods nothing depends on any more are left out, and mods that
//!   aren't locked (see [`unlocked`]) are locked wherever the profile is
//!   next locked.
//! - `lock-env`: the `env` the lockfile was locked for (see
//!   [`LockedGame::env`]), there once anything's been locked
//! - `starting-files`: the hash of the profile's starting files (see
//!   [`Profile::starting_files`]), or `null`. Its own entry, so older
//!   builds, which ignore it, don't drop it when they change the profile;
//!   the files go like a local mod's (`file/<hash>`).
//!
//! Keys starting with `file/` or `peer/`, and `moved`, belong to the sync
//! layer, which hands local mods' files to machines that don't have them
//! that way, keeps track of who's syncing, and marks a document everyone's
//! moved on from; they're ignored here.
//!
//! A mod, locked mod, folder, extension's state or config file's settings
//! that's been removed has `null` for its value; nothing
//! is ever deleted outright, so a removal replaces older values like any
//! other change.
//!
//! What only means something on one machine (where local mods were added
//! from, what was deployed, game installs) isn't synced.
//!
//! Format 1 kept the plugin load order in its own `plugins` entry; it's
//! read as the Bethesda extension's state (see
//! [`crate::profile::LEGACY_PLUGINS`]) until that's been written.
//!
//! Entries can be added in a later version without changing [`SYNC_FORMAT`]:
//! unknown keys and fields are ignored. It only goes up for changes older
//! versions would get wrong, and they then refuse the profile rather than
//! misread it.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::deploy::Dest;
use crate::lock::{LOCK_SCHEMA, LockedGame, LockedMod, Lockfile};
use crate::profile::{
    Folder, LEGACY_PLUGINS, PROFILE_SCHEMA, Profile, ProfileMod, upgrade_plugins,
};
use crate::synced::{self, Spot, SyncRule};
use crate::versions::Channel;
use crate::{Error, Result, tr};

/// The version of the entries' layout this build reads and writes. 2 moved
/// the plugin load order into extensions' state, which format 1 builds
/// would lose. 3 added optional folders, which format 2 builds would
/// publish as required ones; a profile with none is written as 2 (see
/// [`format_of`]), so they still read the rest. 4 added synced settings,
/// which format 3 builds would let each person's own settings win over.
pub const SYNC_FORMAT: u32 = 4;

/// The format a profile with optional folders, but no synced settings, is
/// written as.
const FORMAT_WITHOUT_SYNCED: u32 = 3;

/// The format a profile with no optional folders is written as.
const FORMAT_WITHOUT_OPTIONAL: u32 = 2;

/// The newest value of each key; see the [module docs](self).
pub type Entries = BTreeMap<String, Vec<u8>>;

pub const FORMAT: &str = "format";
pub const PROFILE: &str = "profile";
pub const ORDER: &str = "order";
/// Format 1's plugin load order.
pub const PLUGINS: &str = "plugins";
pub const MOD: &str = "mod/";
pub const LOCK: &str = "lock/";
pub const LOCK_ENV: &str = "lock-env";
pub const EXT: &str = "ext/";
pub const CONFIG: &str = "config/";
pub const SYNCED: &str = "synced/";
pub const FOLDER: &str = "folder/";
pub const ACCEPT: &str = "accept/";
pub const WITHOUT: &str = "without/";
pub const WITH: &str = "with/";
pub const NOT_NEEDED: &str = "not-needed/";
pub const OFF: &str = "off/";
pub const PIN: &str = "pin/";
pub const STARTING_FILES: &str = "starting-files";
/// Keys the sync layer keeps for itself.
pub const FILE: &str = "file/";
pub const PEER: &str = "peer/";
pub const MOVED: &str = "moved";
/// The value of a removed mod, locked mod or extension's state.
pub const REMOVED: &[u8] = b"null";

#[derive(Serialize, Deserialize)]
struct FormatEntry {
    format: u32,
}

/// One of a file's rules in a `synced/<path>` entry: a [`SyncRule`]
/// without its file, which the key says.
#[derive(Serialize, Deserialize)]
struct SyncedEntry {
    #[serde(flatten)]
    at: Spot,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    except: Vec<Spot>,
}

#[derive(Serialize, Deserialize)]
struct FolderEntry {
    name: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    optional: bool,
}

#[derive(Serialize, Deserialize)]
struct ProfileEntry {
    id: Uuid,
    game: String,
    name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    hidden_tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    shown_tags: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    env: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Channel::is_release")]
    channel: Channel,
}

/// A profile and its lockfile, as they were synced.
#[derive(Debug, Clone)]
pub struct Synced {
    pub profile: Profile,
    /// `None` if nothing's been locked.
    pub lock: Option<Lockfile>,
}

/// `profile` and its lockfile as entries.
pub fn to_entries(profile: &Profile, lock: Option<&Lockfile>) -> Entries {
    let mut entries = Entries::new();
    entries.insert(
        FORMAT.to_owned(),
        json(&FormatEntry {
            format: format_of(profile),
        }),
    );
    let meta = ProfileEntry {
        id: profile.id,
        game: profile.game.clone(),
        name: profile.name.clone(),
        hidden_tags: profile.hidden_tags.clone(),
        shown_tags: profile.shown_tags.clone(),
        env: profile.env.clone(),
        channel: profile.channel,
    };
    entries.insert(PROFILE.to_owned(), json(&meta));
    let order: Vec<String> = profile.mods.iter().map(key_of).collect();
    entries.insert(ORDER.to_owned(), json(&order));
    for (id, state) in &profile.ext {
        entries.insert(format!("{EXT}{id}"), json(state));
    }
    for m in &profile.mods {
        let value = match profile.optional_folder(m) {
            // each person's opt-in turns it on, not what's published
            Some(_) if m.enabled => json(&ProfileMod {
                enabled: false,
                ..m.clone()
            }),
            _ => json(m),
        };
        entries.insert(format!("{MOD}{}", key_of(m)), value);
    }
    for (path, edits) in &profile.config {
        entries.insert(format!("{CONFIG}{path}"), json(edits));
    }
    for (path, rules) in synced::by_file(&profile.synced) {
        let rules: Vec<SyncedEntry> = rules
            .into_iter()
            .map(|r| SyncedEntry {
                at: r.at,
                except: r.except,
            })
            .collect();
        entries.insert(format!("{SYNCED}{path}"), json(&rules));
    }
    for (key, accepted) in &profile.accepts {
        entries.insert(format!("{ACCEPT}{key}"), json(accepted));
    }
    for (key, without) in &profile.without {
        entries.insert(format!("{WITHOUT}{key}"), json(without));
    }
    for (key, with) in &profile.with {
        entries.insert(format!("{WITH}{key}"), json(with));
    }
    for (key, ids) in &profile.not_needed {
        entries.insert(format!("{NOT_NEEDED}{key}"), json(ids));
    }
    for key in &profile.disabled_dependencies {
        entries.insert(format!("{OFF}{key}"), json(&true));
    }
    for (key, version) in &profile.dependency_versions {
        entries.insert(format!("{PIN}{key}"), json(version));
    }
    for f in &profile.folders {
        let entry = FolderEntry {
            name: f.name.clone(),
            optional: f.optional,
        };
        entries.insert(format!("{FOLDER}{}", f.id), json(&entry));
    }
    if let Some(hash) = &profile.starting_files {
        entries.insert(STARTING_FILES.to_owned(), json(hash));
    }
    if let Some(lock) = lock {
        entries.insert(LOCK_ENV.to_owned(), json(&lock.game.env));
    }
    for m in lock.into_iter().flat_map(|l| &l.mods) {
        entries.insert(format!("{LOCK}{}", m.key()), json(m));
    }
    entries
}

/// The profile and lockfile `entries` describe.
pub fn from_entries(entries: &Entries) -> Result<Synced> {
    check_format(entries)?;
    let meta: ProfileEntry =
        decode(entries, PROFILE)?.ok_or_else(|| Error::invalid(tr!("sync-not-arrived")))?;

    let mut mods: BTreeMap<String, ProfileMod> = BTreeMap::new();
    let mut locked: HashMap<String, LockedMod> = HashMap::new();
    let mut ext = BTreeMap::new();
    let mut config = BTreeMap::new();
    let mut synced = Vec::new();
    let mut accepts = BTreeMap::new();
    let mut without = BTreeMap::new();
    let mut with = BTreeMap::new();
    let mut not_needed = BTreeMap::new();
    let mut disabled_dependencies = BTreeSet::new();
    let mut dependency_versions = BTreeMap::new();
    let mut folders = Vec::new();
    for key in entries.keys() {
        if let Some(path) = key.strip_prefix(CONFIG) {
            // A path this build can't read is someone else's business.
            if let (Ok(path), Some(edits)) = (path.parse::<Dest>(), decode(entries, key)?) {
                config.insert(path, edits);
            }
        } else if let Some(path) = key.strip_prefix(SYNCED) {
            if let (Ok(path), Some(rules)) = (
                path.parse::<Dest>(),
                decode::<Vec<SyncedEntry>>(entries, key)?,
            ) {
                synced.extend(rules.into_iter().map(|r| SyncRule {
                    file: path.clone(),
                    at: r.at,
                    except: r.except,
                }));
            }
        } else if let Some(id) = key.strip_prefix(FOLDER) {
            // like config paths, an id this build can't read is skipped
            if let (Ok(id), Some(entry)) = (id.parse(), decode::<FolderEntry>(entries, key)?) {
                folders.push(Folder {
                    id,
                    name: entry.name,
                    optional: entry.optional,
                });
            }
        } else if let Some(mod_key) = key.strip_prefix(ACCEPT) {
            if let Some(accepted) = decode(entries, key)? {
                accepts.insert(mod_key.to_owned(), accepted);
            }
        } else if let Some(mod_key) = key.strip_prefix(WITHOUT) {
            if let Some(deps) = decode(entries, key)? {
                without.insert(mod_key.to_owned(), deps);
            }
        } else if let Some(mod_key) = key.strip_prefix(WITH) {
            if let Some(deps) = decode(entries, key)? {
                with.insert(mod_key.to_owned(), deps);
            }
        } else if let Some(mod_key) = key.strip_prefix(NOT_NEEDED) {
            if let Some(ids) = decode(entries, key)? {
                not_needed.insert(mod_key.to_owned(), ids);
            }
        } else if let Some(dep_key) = key.strip_prefix(OFF) {
            if decode::<bool>(entries, key)? == Some(true) {
                disabled_dependencies.insert(dep_key.to_owned());
            }
        } else if let Some(dep_key) = key.strip_prefix(PIN) {
            if let Some(version) = decode::<String>(entries, key)? {
                dependency_versions.insert(dep_key.to_owned(), version);
            }
        } else if let Some(id) = key.strip_prefix(EXT) {
            if let Some(state) = decode(entries, key)? {
                ext.insert(id.to_owned(), state);
            }
        } else if let Some(mod_key) = key.strip_prefix(MOD) {
            if let Some(m) = decode(entries, key)? {
                mods.insert(mod_key.to_owned(), m);
            }
        } else if let Some(mod_key) = key.strip_prefix(LOCK)
            && let Some(m) = decode(entries, key)?
        {
            locked.insert(mod_key.to_owned(), m);
        }
    }

    // in the synced order, then any it doesn't know about
    let order: Vec<String> = decode(entries, ORDER)?.unwrap_or_default();
    let mut ordered = Vec::with_capacity(mods.len());
    for key in order {
        if let Some(m) = mods.remove(&key) {
            ordered.push(m);
        }
    }
    ordered.extend(mods.into_values());
    // Format 1's, unless it's been replaced (or removed) since
    if !entries.contains_key(&format!("{EXT}{}", LEGACY_PLUGINS.0)) {
        upgrade_plugins(&mut ext, decode(entries, PLUGINS)?.unwrap_or_default());
    }

    let mut profile = Profile {
        schema: PROFILE_SCHEMA,
        id: meta.id,
        game: meta.game.clone(),
        name: meta.name,
        hidden_tags: meta.hidden_tags,
        shown_tags: meta.shown_tags,
        env: meta.env,
        channel: meta.channel,
        starting_files: decode(entries, STARTING_FILES)?,
        folders: dedupe_folder_names(folders),
        // synced profiles can't include sets yet
        includes: Vec::new(),
        mods: dedupe_names(ordered),
        ext,
        accepts,
        without,
        with,
        not_needed,
        disabled_dependencies,
        dependency_versions,
        config,
        synced,
        personal_config: Default::default(),
        naming: Default::default(),
    };
    synced::tidy(&mut profile.synced);
    // two machines' moves can leave a folder's mods apart
    profile.group_folders();
    // A lockfile with no mods still has its env (a Minecraft profile's
    // loader and version, say); dropping it would make every sync undo it.
    let env: Option<BTreeMap<String, String>> = decode(entries, LOCK_ENV)?;
    let lock = (!locked.is_empty() || env.is_some()).then(|| Lockfile {
        schema: LOCK_SCHEMA,
        game: LockedGame {
            id: meta.game,
            env: env.unwrap_or_default(),
        },
        mods: reachable(&profile, locked),
    });
    Ok(Synced { profile, lock })
}

/// What to write so that entries that were `base` become `now`: changed
/// values, and [`REMOVED`] for mods, locked mods, extensions' state and
/// the rest that are gone.
pub fn changes(base: &Entries, now: &Entries) -> Vec<(String, Vec<u8>)> {
    let mut changed: Vec<(String, Vec<u8>)> = now
        .iter()
        .filter(|(k, v)| base.get(*k) != Some(v))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    changed.extend(
        base.iter()
            .filter(|(k, v)| {
                (k.starts_with(MOD)
                    || k.starts_with(LOCK)
                    || k.starts_with(EXT)
                    || k.starts_with(CONFIG)
                    || k.starts_with(SYNCED)
                    || k.starts_with(FOLDER)
                    || k.starts_with(ACCEPT)
                    || k.starts_with(WITHOUT)
                    || k.starts_with(WITH)
                    || k.starts_with(NOT_NEEDED)
                    || k.starts_with(OFF)
                    || k.starts_with(PIN)
                    || *k == PLUGINS
                    || *k == STARTING_FILES)
                    && v.as_slice() != REMOVED
                    && !now.contains_key(*k)
            })
            .map(|(k, _)| (k.clone(), REMOVED.to_vec())),
    );
    changed
}

/// The names of `profile`'s mods that `lock` doesn't have, which happens
/// when one machine removes a mod while another changes it, or when the
/// machine that added one couldn't lock it.
pub fn unlocked<'a>(profile: &'a Profile, lock: Option<&Lockfile>) -> Vec<&'a str> {
    let locked: HashSet<String> = lock
        .into_iter()
        .flat_map(|l| &l.mods)
        .map(|m| m.key())
        .collect();
    profile
        .mods
        .iter()
        .filter(|m| !locked.contains(&key_of(m)))
        .map(|m| m.name.as_str())
        .collect()
}

/// The format `profile` is written as: the oldest that has everything in
/// it, so builds that would get it wrong refuse it, but the rest still
/// read it.
fn format_of(profile: &Profile) -> u32 {
    if !profile.synced.is_empty() {
        SYNC_FORMAT
    } else if profile.folders.iter().any(|f| f.optional) {
        FORMAT_WITHOUT_SYNCED
    } else {
        FORMAT_WITHOUT_OPTIONAL
    }
}

/// Fails if `entries` were written in a layout this build can't read.
pub fn check_format(entries: &Entries) -> Result<()> {
    let Some(found) = decode::<FormatEntry>(entries, FORMAT)? else {
        return Err(Error::invalid(tr!("sync-not-arrived")));
    };
    if found.format > SYNC_FORMAT {
        return Err(Error::invalid(tr!(
            "sync-newer-format",
            found = found.format,
            supported = SYNC_FORMAT
        )));
    }
    Ok(())
}

/// The locked mods of `profile`'s mods and of their dependencies, mods
/// first in load order and then their dependencies a level at a time, like
/// a lock leaves them.
fn reachable(profile: &Profile, mut locked: HashMap<String, LockedMod>) -> Vec<LockedMod> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut level: Vec<(String, Option<&str>)> = profile
        .mods
        .iter()
        .map(|m| (key_of(m), Some(m.name.as_str())))
        .collect();
    while !level.is_empty() {
        let mut next = Vec::new();
        for (key, name) in level {
            if !seen.insert(key.clone()) {
                continue;
            }
            let Some(mut m) = locked.remove(&key) else {
                continue;
            };
            if let Some(name) = name {
                m.name = name.to_owned();
            }
            next.extend(m.dependencies.iter().map(|d| (d.clone(), None)));
            out.push(m);
        }
        level = next;
    }
    out
}

/// Mod names have to be unique within a profile, which two people adding
/// different mods under one name at once don't keep to.
pub(crate) fn dedupe_names(mods: Vec<ProfileMod>) -> Vec<ProfileMod> {
    let mut taken = HashSet::new();
    mods.into_iter()
        .map(|mut m| {
            let base = m.name.clone();
            let mut n = 2;
            while !taken.insert(m.name.clone()) {
                m.name = format!("{base}-{n}");
                n += 1;
            }
            m
        })
        .collect()
}

/// Folder names have to be unique within a profile too, ignoring case.
pub(crate) fn dedupe_folder_names(folders: Vec<Folder>) -> Vec<Folder> {
    let mut taken: HashSet<String> = HashSet::new();
    folders
        .into_iter()
        .map(|mut f| {
            let base = f.name.clone();
            let mut n = 2;
            while !taken.insert(f.name.to_lowercase()) {
                f.name = format!("{base} {n}");
                n += 1;
            }
            f
        })
        .collect()
}

fn key_of(m: &ProfileMod) -> String {
    crate::lock::mod_key(&m.source, &m.id)
}

fn json(value: &impl Serialize) -> Vec<u8> {
    serde_json::to_vec(value).expect("synced values always serialize")
}

/// The value of `key`, or `None` if there isn't one or it was removed.
fn decode<T: for<'de> Deserialize<'de>>(entries: &Entries, key: &str) -> Result<Option<T>> {
    match entries.get(key) {
        None => Ok(None),
        Some(v) if v.as_slice() == REMOVED => Ok(None),
        Some(v) => serde_json::from_slice(v).map(Some).map_err(|e| {
            Error::invalid(tr!(
                "sync-bad-entry",
                key = key.to_string(),
                error = e.to_string()
            ))
        }),
    }
}

#[cfg(test)]
mod tests;
