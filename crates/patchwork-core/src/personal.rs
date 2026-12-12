//! The personal layer of a synced profile: mods a person adds on top of a
//! profile they share with friends or follow, which stay with them rather
//! than going to everyone (see `docs/design/folders.md`). It follows them
//! to their own linked computers, as a [`Layer`] (patchwork-sync's
//! `personal`), but never goes to anyone else.
//!
//! It's kept like a shared set (see [`crate::set`]) that only its profile
//! includes, whose id is the profile's own, in
//! `<data>/profile-state/<id>/personal.toml`:
//!
//! ```toml
//! schema = 1
//! game = "lethal-company"
//! after = "SomeSharedMod"   # where it goes in the order, like an include
//! disabled = ["Minimap"]    # its mods that are off
//!
//! [[mod]]
//! # ProfileMods
//! ```
//!
//! The person can include shared sets in it too: those includes are kept
//! here rather than in the profile's file, so the sets' mods are only on
//! their computers as well. With any, it's schema 2, and the layer's own
//! place is an include among them (see [`Personal::includes`]):
//!
//! ```toml
//! schema = 2
//! game = "lethal-company"
//!
//! [[include]]
//! set = "<the profile's id>"   # its own mods
//! after = "SomeSharedMod"
//!
//! [[include]]
//! set = "<a shared set's id>"
//! after = "SomeSharedMod"
//! disabled = ["Shaders"]
//! ```
//!
//! It can change settings in config files too (`[config."<file>"]`, as a
//! set's), with schema 3: the person's own settings, which win over the
//! profile's shared ones and those of every set it includes, since they're
//! the person's own choice on top of what everyone has. They follow the
//! person to their linked computers with the rest of the layer.
//!
//! It keeps which of the profile's optional folders (see
//! [`crate::profile::Folder::optional`]) the person has opted into, with
//! schema 4, since those go to everyone and each person picks:
//!
//! ```toml
//! [[optional]]
//! folder = "<the folder's id>"
//! disabled = ["Shaders"]   # its mods the person still has off
//! ```
//!
//! With schema 5, it keeps where settings changed in game go for
//! particular config files, when the person has picked that for a mod
//! (see [`Personal::sharing`]); the rest go by [`in_game`]:
//!
//! ```toml
//! [sharing]
//! "BepInEx/config/fast.cfg" = "everyone"
//! ```
//!
//! Loading a profile includes it, so its mods show as a linked folder,
//! "Personal", and everything that reads a profile sees them. Syncing
//! leaves it out ([`without`]), and so does what's synced of the lockfile:
//! what only the personal layer needs is kept in its own lockfile,
//! `personal.lock` beside it ([`split_lock`]), and locked on top of the
//! shared one without changing it.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::config::{FileEdits, overlay, same_dest};
use crate::deploy::Dest;
use crate::lock::{LockedMod, Lockfile, mod_key};
use crate::profile::{Include, Profile, ProfileMod};
use crate::set::{Set, merge_config, own_config};

/// The newest schema of `personal.toml` this build reads. Schema 2 added
/// `include`, 3 `config`, 4 `optional` and 5 `sharing`; a layer is saved as the oldest
/// that has everything in it (see [`Personal::saved_schema`]), so builds
/// that would drop them don't open ones that do.
pub const PERSONAL_SCHEMA: u32 = 5;

/// The schema a personal layer that picks where no file's settings go,
/// but opts into optional folders, is saved as.
const SCHEMA_WITHOUT_SHARING: u32 = 4;

/// The schema a personal layer that opts into no optional folders, but
/// changes settings, is saved as.
const SCHEMA_WITHOUT_OPTIONAL: u32 = 3;

/// The schema a personal layer that includes sets, but changes no
/// settings, is saved as.
const SCHEMA_WITHOUT_CONFIG: u32 = 2;

/// The schema a personal layer that includes no sets is saved as.
const SCHEMA_WITHOUT_INCLUDES: u32 = 1;

/// What the personal layer's linked folder is called.
pub const PERSONAL_NAME: &str = "Personal";

/// Where settings the game changes in a synced profile's config files (a
/// shader pack's sliders, a mod's in-game menu) are kept when they're read
/// back: `in-game-settings` in `<config>/app.toml`, for every profile.
/// Those a set changes go back to it either way; this is for the rest.
/// Profiles that aren't synced have nowhere personal to keep them, so
/// theirs are always the profile's.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum InGame {
    /// In the personal layer, so they're only on this person's computers.
    #[default]
    JustMe,
    /// In the profile, for everyone it's synced with.
    Everyone,
}

const IN_GAME_KEY: &str = "in-game-settings";

/// Where settings changed in game go, as picked in `<config>/app.toml`.
/// Anything it can't read is the default.
pub fn in_game(paths: &crate::paths::Paths) -> InGame {
    let file: Option<toml::Table> =
        crate::fsutil::read_toml(&crate::i18n::app_toml(paths)).unwrap_or_default();
    file.and_then(|mut f| f.remove(IN_GAME_KEY))
        .and_then(|v| v.try_into().ok())
        .unwrap_or_default()
}

/// Saves where settings changed in game go in `<config>/app.toml`,
/// keeping anything else that's there.
pub fn set_in_game(paths: &crate::paths::Paths, to: InGame) -> crate::Result<()> {
    let path = crate::i18n::app_toml(paths);
    let mut file: toml::Table = crate::fsutil::read_toml(&path)?.unwrap_or_default();
    match to {
        InGame::JustMe => file.remove(IN_GAME_KEY),
        InGame::Everyone => file.insert(IN_GAME_KEY.into(), "everyone".into()),
    };
    crate::fsutil::write_toml(&path, &file)
}

/// A profile's personal layer, as kept in `personal.toml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Personal {
    pub schema: u32,
    pub game: String,
    /// The profile's own mod its mods come after, as
    /// [`Include::after`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    /// Its mods that are off, as [`Include::disabled`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub disabled: Vec<String>,
    /// The shared sets the person includes in the profile, in order. Once
    /// there are any, the layer's own mods' place is among them, as an
    /// include of the profile's own id, rather than `after` and
    /// `disabled`. See [`Personal::includes`].
    #[serde(default, rename = "include", skip_serializing_if = "Vec::is_empty")]
    pub includes: Vec<Include>,
    /// In load order, as a set's are.
    #[serde(default, rename = "mod")]
    pub mods: Vec<ProfileMod>,
    /// The person's own settings in config files, as a set's
    /// [`config`](Set::config), over everything else the profile has.
    #[serde(default, skip_serializing_if = "FileEdits::is_empty")]
    pub config: FileEdits,
    /// The profile's optional folders the person has opted into.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub optional: Vec<OptIn>,
    /// Where settings changed in game go for config files the person has
    /// picked that for (by mod, in the window), over [`in_game`]. Keyed
    /// as [`FileEdits`] are; see [`Personal::sharing_of`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sharing: BTreeMap<Dest, InGame>,
}

/// A person's opting into one of a synced profile's optional folders (see
/// [`crate::profile::Folder::optional`]): its mods are on for them, but
/// those they've turned off. A mod added to the folder later is on. Not
/// having one for a folder is having all its mods off, so turning them all
/// off opts out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OptIn {
    pub folder: Uuid,
    /// Its mods that are off for the person, by name, as
    /// [`Include::disabled`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub disabled: Vec<String>,
}

impl Personal {
    pub fn new(game: &str) -> Self {
        Self {
            schema: PERSONAL_SCHEMA,
            game: game.to_owned(),
            after: None,
            disabled: Vec::new(),
            includes: Vec::new(),
            mods: Vec::new(),
            config: FileEdits::new(),
            optional: Vec::new(),
            sharing: BTreeMap::new(),
        }
    }

    /// Where the person picked settings changed in game in the config file
    /// deployed to `path` go, if they have.
    pub fn sharing_of(&self, path: &Dest) -> Option<InGame> {
        self.sharing
            .iter()
            .find(|(p, _)| same_dest(p, path))
            .map(|(_, to)| *to)
    }

    /// Picks where settings changed in game in `path` go.
    pub fn set_sharing(&mut self, path: &Dest, to: InGame) {
        self.sharing.retain(|p, _| !same_dest(p, path));
        self.sharing.insert(path.clone(), to);
    }

    /// Whether there's nothing in the profile `id`'s layer: no mods or
    /// settings of its own, no sets, no optional folders opted into and
    /// nothing picked about where settings go.
    pub fn is_empty(&self, id: Uuid) -> bool {
        !self.has_own()
            && self.includes.iter().all(|i| i.set == id)
            && self.optional.is_empty()
            && self.sharing.is_empty()
    }

    /// Whether it has mods or settings of its own, so it's included
    /// itself (see [`Personal::includes`]).
    fn has_own(&self) -> bool {
        !self.mods.is_empty() || !self.config.is_empty()
    }

    /// The oldest schema that has everything in it: [`PERSONAL_SCHEMA`] if
    /// it picks where some file's settings go, the one from before it could
    /// if it opts into optional folders, otherwise the one from before it
    /// could if it changes settings, or from before it could, or from
    /// before it could include sets if it includes none.
    pub fn saved_schema(&self) -> u32 {
        if !self.sharing.is_empty() {
            PERSONAL_SCHEMA
        } else if !self.optional.is_empty() {
            SCHEMA_WITHOUT_SHARING
        } else if !self.config.is_empty() {
            SCHEMA_WITHOUT_OPTIONAL
        } else if !self.includes.is_empty() {
            SCHEMA_WITHOUT_CONFIG
        } else {
            SCHEMA_WITHOUT_INCLUDES
        }
    }

    /// The private set it is for the profile `id`.
    pub fn set(&self, id: Uuid) -> Set {
        Set {
            id,
            mods: self.mods.clone(),
            config: self.config.clone(),
            ..Set::new(&self.game, PERSONAL_NAME)
        }
    }

    /// The profile `id`'s personal includes, in order: the sets included
    /// personally, and the layer's own (the private set whose id is the
    /// profile's) if it has mods or settings, first unless it's been put
    /// among them.
    pub fn includes(&self, id: Uuid) -> Vec<Include> {
        let mut includes = self.includes.clone();
        if !includes.iter().any(|i| i.set == id) {
            includes.insert(
                0,
                Include {
                    after: self.after.clone(),
                    disabled: self.disabled.clone(),
                    ..Include::new(id)
                },
            );
        }
        if !self.has_own() {
            includes.retain(|i| i.set != id);
        }
        for include in &mut includes {
            include.personal = true;
            include.linked = None;
        }
        includes
    }

    /// Keeps `includes` (as [`Personal::includes`] gives them) as the
    /// profile `id`'s personal includes: the layer's own place in `after`
    /// and `disabled` if there are no others, so it's saved as it was
    /// before sets could be included, or among them if there are.
    pub fn set_includes(&mut self, id: Uuid, includes: Vec<Include>) {
        let includes: Vec<Include> = includes
            .into_iter()
            .map(|i| Include {
                linked: None,
                personal: false,
                ..i
            })
            .collect();
        if includes.iter().all(|i| i.set == id) {
            let own = includes.into_iter().next();
            self.after = own.as_ref().and_then(|i| i.after.clone());
            self.disabled = own.map(|i| i.disabled).unwrap_or_default();
            self.includes = Vec::new();
        } else {
            self.after = None;
            self.disabled = Vec::new();
            self.includes = includes;
        }
    }
}

/// A profile's personal layer with what only it needs locked, as it's
/// kept in step between the person's own computers.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Layer {
    pub personal: Personal,
    /// What `personal.lock` has: the locked mods only it needs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub locked: Vec<LockedMod>,
}

impl Layer {
    /// As it's put in the devices document. The same layer always gives
    /// the same bytes, so they tell whether it's changed.
    pub fn to_bytes(&self) -> Vec<u8> {
        // nothing in it can fail to serialize
        serde_json::to_vec(self).unwrap_or_default()
    }

    pub fn from_bytes(bytes: &[u8]) -> serde_json::Result<Self> {
        serde_json::from_slice(bytes)
    }

    /// Two computers' layers for one profile that have never been in step
    /// (each had personal mods before they were linked): `theirs`, with
    /// the mods only `ours` has after its own, so neither loses any.
    pub fn merge(theirs: Layer, ours: Layer) -> Layer {
        let key = |m: &ProfileMod| mod_key(&m.source, &m.id);
        let mut personal = theirs.personal;
        let keys: HashSet<String> = personal.mods.iter().map(key).collect();
        for m in ours.personal.mods {
            if keys.contains(&key(&m)) {
                continue;
            }
            if ours.personal.disabled.contains(&m.name) && !personal.disabled.contains(&m.name) {
                personal.disabled.push(m.name.clone());
            }
            personal.mods.push(m);
        }
        for include in ours.personal.includes {
            if !personal.includes.iter().any(|i| i.set == include.set) {
                personal.includes.push(include);
            }
        }
        for opt_in in ours.personal.optional {
            if !personal.optional.iter().any(|o| o.folder == opt_in.folder) {
                personal.optional.push(opt_in);
            }
        }
        for (path, to) in ours.personal.sharing {
            if personal.sharing_of(&path).is_none() {
                personal.sharing.insert(path, to);
            }
        }
        // theirs win where both change a setting
        let mut config = ours.personal.config;
        overlay(&mut config, &personal.config);
        personal.config = config;
        let mut locked = theirs.locked;
        let have: HashSet<String> = locked.iter().map(LockedMod::key).collect();
        locked.extend(ours.locked.into_iter().filter(|m| !have.contains(&m.key())));
        // What the sets included need can't be told without them, so then
        // it's left to the next lock to tidy.
        if personal.includes.is_empty() {
            let needed = reachable(personal.mods.iter().map(key), &locked);
            locked.retain(|m| needed.contains(&m.key()));
        }
        Layer { personal, locked }
    }
}

/// Turns the mods of `profile`'s optional folders on or off as the
/// person's opt-ins have them, as it's loaded.
pub fn apply_opt_ins(profile: &mut Profile, optional: &[OptIn]) {
    let folders: HashSet<Uuid> = profile
        .folders
        .iter()
        .filter(|f| f.optional)
        .map(|f| f.id)
        .collect();
    for m in &mut profile.mods {
        let Some(id) = m.folder.filter(|id| folders.contains(id)) else {
            continue;
        };
        m.enabled = optional
            .iter()
            .find(|o| o.folder == id)
            .is_some_and(|o| !o.disabled.contains(&m.name));
    }
}

/// The person's opt-ins, from which of `loaded`'s optional folders' mods
/// are on: a folder with any on is opted into, with the rest off.
pub fn opt_ins(loaded: &Profile) -> Vec<OptIn> {
    loaded
        .folders
        .iter()
        .filter(|f| f.optional)
        .filter_map(|f| {
            let mods: Vec<&ProfileMod> = loaded
                .mods
                .iter()
                .filter(|m| m.folder == Some(f.id))
                .collect();
            mods.iter().any(|m| m.enabled).then(|| OptIn {
                folder: f.id,
                disabled: mods
                    .iter()
                    .filter(|m| !m.enabled)
                    .map(|m| m.name.clone())
                    .collect(),
            })
        })
        .collect()
}

/// Turns the mods of `profile`'s optional folders off, as they're stored
/// and published: whether they're on is each person's.
pub fn clear_opt_ins(profile: &mut Profile) {
    apply_opt_ins(profile, &[]);
}

/// `loaded` without its personal layer: what's synced of it. The config
/// edits of sets included personally go with them.
pub fn without(loaded: &Profile) -> Profile {
    let mut shared = loaded.clone();
    shared.mods.retain(|m| !loaded.is_personal(m));
    shared.includes.retain(|i| !i.personal);
    merge_config(&mut shared, &own_config(loaded));
    shared
}

/// The keys (`source:id`) of `roots` and everything they depend on in
/// `mods`.
pub fn reachable(roots: impl IntoIterator<Item = String>, mods: &[LockedMod]) -> HashSet<String> {
    let mut seen = HashSet::new();
    let mut todo: Vec<String> = roots.into_iter().collect();
    while let Some(key) = todo.pop() {
        if !seen.insert(key.clone()) {
            continue;
        }
        if let Some(m) = mods.iter().find(|m| m.has_key(&key)) {
            todo.extend(m.dependencies.iter().cloned());
        }
    }
    seen
}

/// Splits `loaded`'s lockfile into what's synced and what only its
/// personal layer needs: locked mods that only its personal mods lead to.
/// What neither leads to stays with the synced part, as it would without
/// a personal layer.
pub fn split_lock(loaded: &Profile, lock: Lockfile) -> (Lockfile, Vec<LockedMod>) {
    let key = |m: &ProfileMod| mod_key(&m.source, &m.id);
    let shared = reachable(
        loaded
            .mods
            .iter()
            .filter(|m| !loaded.is_personal(m))
            .map(key),
        &lock.mods,
    );
    let personal = reachable(
        loaded
            .mods
            .iter()
            .filter(|m| loaded.is_personal(m))
            .map(key),
        &lock.mods,
    );
    let (personal, shared): (Vec<LockedMod>, Vec<LockedMod>) =
        lock.mods.into_iter().partition(|m| {
            let key = m.key();
            !shared.contains(&key) && personal.contains(&key)
        });
    (
        Lockfile {
            mods: shared,
            ..lock
        },
        personal,
    )
}

/// The lockfile with the personal layer's locked mods after the synced
/// ones, leaving out any the synced lockfile has.
pub fn merge_lock(shared: Option<Lockfile>, personal: Option<Lockfile>) -> Option<Lockfile> {
    let Some(personal) = personal else {
        return shared;
    };
    let Some(mut lock) = shared else {
        return Some(personal);
    };
    let keys: HashSet<String> = lock.mods.iter().map(LockedMod::key).collect();
    lock.mods.extend(
        personal
            .mods
            .into_iter()
            .filter(|m| !keys.contains(&m.key())),
    );
    Some(lock)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hash::ContentHash;
    use crate::lock::{LOCK_SCHEMA, LockedGame};
    use crate::source::{ArtifactFormat, ArtifactLocation};

    fn locked(id: &str, deps: &[&str]) -> LockedMod {
        LockedMod {
            name: id.to_owned(),
            source: "s".to_owned(),
            id: id.to_owned(),
            requested: None,
            version: None,
            hash: ContentHash::of(id.as_bytes()),
            format: ArtifactFormat::File,
            artifact: ArtifactLocation::Url {
                url: format!("https://example.com/{id}"),
            },
            dependencies: deps.iter().map(|d| format!("s:{d}")).collect(),
            replaced: Default::default(),
            without: Vec::new(),
            requires: Default::default(),
            soft_dependencies: Vec::new(),
            incompatible: Default::default(),
            game_versions: None,
            env: Default::default(),
            kind: None,
        }
    }

    fn profile_mod(id: &str) -> ProfileMod {
        toml::from_str(&format!("name = \"{id}\"\nsource = \"s\"\nid = \"{id}\"")).unwrap()
    }

    #[test]
    fn what_only_personal_mods_need_is_split_off() {
        let mut profile = Profile::new("g", "p");
        profile.includes.push(Include {
            personal: true,
            ..Include::new(profile.id)
        });
        let mut mine = profile_mod("mine");
        mine.folder = Some(profile.id);
        profile.mods = vec![profile_mod("shared"), mine];
        let lock = Lockfile {
            schema: LOCK_SCHEMA,
            game: LockedGame {
                id: "g".to_owned(),
                env: Default::default(),
            },
            mods: vec![
                locked("shared", &["lib"]),
                locked("mine", &["lib", "own-lib"]),
                locked("lib", &[]),
                locked("own-lib", &[]),
                locked("stale", &[]),
            ],
        };
        let (shared, personal) = split_lock(&profile, lock);
        let ids = |mods: &[LockedMod]| mods.iter().map(|m| m.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&shared.mods), ["shared", "lib", "stale"]);
        assert_eq!(ids(&personal), ["mine", "own-lib"]);

        let merged = merge_lock(
            Some(shared.clone()),
            Some(Lockfile {
                mods: [personal, vec![locked("lib", &[])]].concat(),
                ..shared
            }),
        )
        .unwrap();
        assert_eq!(
            ids(&merged.mods),
            ["shared", "lib", "stale", "mine", "own-lib"]
        );
        assert_eq!(without(&profile).mods.len(), 1);
        assert!(without(&profile).includes.is_empty());
    }

    #[test]
    fn its_own_place_is_kept_among_the_sets_it_includes() {
        let id = Uuid::new_v4();
        let set = Uuid::new_v4();
        let mut personal = Personal {
            mods: vec![profile_mod("mine")],
            ..Personal::new("g")
        };
        let at = |after: &str, set| Include {
            after: Some(after.to_owned()),
            ..Include::new(set)
        };
        // with no sets, it's kept as before there were any
        personal.set_includes(id, vec![at("a", id)]);
        assert_eq!(personal.after.as_deref(), Some("a"));
        assert_eq!(personal.saved_schema(), 1);
        let sets = |p: &Personal| p.includes(id).iter().map(|i| i.set).collect::<Vec<_>>();
        assert_eq!(sets(&personal), [id]);
        assert!(personal.includes(id).iter().all(|i| i.personal));

        // with one, after its own mods
        personal.set_includes(id, vec![at("a", set), at("a", id)]);
        assert_eq!(personal.after, None);
        assert_eq!(personal.saved_schema(), 2);
        assert_eq!(sets(&personal), [set, id]);
        assert!(!personal.is_empty(id));
        // which aren't there once there are none
        personal.mods.clear();
        assert_eq!(sets(&personal), [set]);
        assert!(!personal.is_empty(id));
        personal.set_includes(id, Vec::new());
        assert!(personal.is_empty(id));
    }

    #[test]
    fn opt_ins_are_kept_with_a_schema_that_has_them() {
        let id = Uuid::new_v4();
        let folder = Uuid::new_v4();
        let mut personal = Personal::new("g");
        assert!(personal.is_empty(id));
        personal.optional.push(OptIn {
            folder,
            disabled: Vec::new(),
        });
        assert!(!personal.is_empty(id));
        assert_eq!(personal.saved_schema(), SCHEMA_WITHOUT_SHARING);
        // they don't make the layer a folder of its own
        assert!(personal.includes(id).is_empty());

        let other = Uuid::new_v4();
        let layer = |optional: Vec<OptIn>| Layer {
            personal: Personal {
                optional,
                ..Personal::new("g")
            },
            locked: Vec::new(),
        };
        let theirs = layer(vec![OptIn {
            folder,
            disabled: vec!["a".to_owned()],
        }]);
        let ours = layer(vec![
            OptIn {
                folder,
                disabled: Vec::new(),
            },
            OptIn {
                folder: other,
                disabled: Vec::new(),
            },
        ]);
        let merged = Layer::merge(theirs, ours).personal.optional;
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].disabled, ["a"]);
    }

    #[test]
    fn where_files_settings_go_is_kept_with_a_schema_that_has_it() {
        let id = Uuid::new_v4();
        let path: Dest = "config:BepInEx/config/Fast.cfg".parse().unwrap();
        let same: Dest = "config:bepinex/config/fast.cfg".parse().unwrap();
        let mut personal = Personal::new("g");
        personal.set_sharing(&path, InGame::Everyone);
        assert!(!personal.is_empty(id));
        assert!(personal.includes(id).is_empty());
        assert_eq!(personal.saved_schema(), PERSONAL_SCHEMA);
        // matched as config files are, ignoring case
        assert_eq!(personal.sharing_of(&same), Some(InGame::Everyone));
        personal.set_sharing(&same, InGame::JustMe);
        assert_eq!(personal.sharing.len(), 1);
        assert_eq!(personal.sharing_of(&path), Some(InGame::JustMe));

        // and it reads back as it was saved
        let text = toml::to_string(&personal).unwrap();
        assert_eq!(toml::from_str::<Personal>(&text).unwrap(), personal);

        // theirs win where both computers picked
        let other: Dest = "config:BepInEx/config/Slow.cfg".parse().unwrap();
        let layer = |picks: &[(&Dest, InGame)]| {
            let mut personal = Personal::new("g");
            for (path, to) in picks {
                personal.set_sharing(path, *to);
            }
            Layer {
                personal,
                locked: Vec::new(),
            }
        };
        let theirs = layer(&[(&path, InGame::Everyone)]);
        let ours = layer(&[(&same, InGame::JustMe), (&other, InGame::Everyone)]);
        let merged = Layer::merge(theirs, ours).personal;
        assert_eq!(merged.sharing.len(), 2);
        assert_eq!(merged.sharing_of(&path), Some(InGame::Everyone));
        assert_eq!(merged.sharing_of(&other), Some(InGame::Everyone));
    }

    #[test]
    fn merging_layers_keeps_both_computers_mods() {
        let layer = |ids: &[&str], disabled: &[&str], locked: Vec<LockedMod>| Layer {
            personal: Personal {
                disabled: disabled.iter().map(|d| d.to_string()).collect(),
                mods: ids.iter().map(|id| profile_mod(id)).collect(),
                ..Personal::new("g")
            },
            locked,
        };
        let theirs = layer(
            &["a", "both"],
            &[],
            vec![
                locked("a", &[]),
                locked("both", &["lib"]),
                locked("lib", &[]),
            ],
        );
        let ours = layer(
            &["both", "b"],
            &["b"],
            vec![
                locked("both", &[]),
                locked("b", &["own-lib"]),
                locked("own-lib", &[]),
                locked("gone", &[]),
            ],
        );
        let merged = Layer::merge(theirs, ours);
        let names: Vec<&str> = merged
            .personal
            .mods
            .iter()
            .map(|m| m.name.as_str())
            .collect();
        assert_eq!(names, ["a", "both", "b"]);
        assert_eq!(merged.personal.disabled, ["b"]);
        let ids: Vec<&str> = merged.locked.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["a", "both", "lib", "b", "own-lib"]);

        let bytes = merged.to_bytes();
        assert_eq!(Layer::from_bytes(&bytes).unwrap().to_bytes(), bytes);
    }
}
