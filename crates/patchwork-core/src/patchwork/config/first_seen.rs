//! What config files in a game's folders had when patchwork first saw
//! them, standing in for the defaults the files don't name.
//!
//! Most mods write their config file the first time they run, with every
//! setting at its default, and many of those files (most of Minecraft's)
//! don't say what the defaults are. So the first time patchwork sees a
//! file there, before anything of patchwork's is deployed into it, it
//! keeps each setting's value, and a setting a mod update adds later is
//! kept the first time it's seen too. They might not be the defaults (the
//! file could have been changed before patchwork saw it, in game say), so
//! frontends call them what the mod first wrote, not its defaults.
//!
//! They're kept per game and file, on this computer only
//! ([`Paths::first_seen`](crate::paths::Paths::first_seen)): a mod writes
//! the same defaults whichever profile it's in. What a profile's starting
//! files put in a file is a pack's, not the mod's, so it's left out.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::{Base, Setup, read};
use crate::Result;
use crate::config::Edits;
use crate::deploy::Dest;
use crate::fsutil;
use crate::hash::ContentHash;
use crate::patchwork::Patchwork;
use crate::profile::{Profile, ProfileRef};
use crate::source::ArtifactFormat;

/// One game's files, by [`key`].
#[derive(Debug, Default, Serialize, Deserialize)]
struct Seen {
    #[serde(default)]
    files: BTreeMap<String, SeenFile>,
}

#[derive(Debug, Serialize, Deserialize)]
struct SeenFile {
    /// The file as it was last looked at, so it's only read again once
    /// it's changed.
    hash: ContentHash,
    /// Each setting's value when it was first seen.
    values: Edits,
}

/// How a file's named in a [`Seen`]: ignoring case, as
/// [`same_dest`](crate::config::same_dest) matches them.
fn key(dest: &Dest) -> String {
    dest.to_string().to_lowercase()
}

impl Patchwork {
    fn first_seen_file(&self, game: &str) -> PathBuf {
        self.paths.first_seen().join(format!("{game}.json"))
    }

    /// What's been seen of `game`'s files. One that can't be read is
    /// started again: it's only ever a stand-in.
    fn seen(&self, game: &str) -> Seen {
        fsutil::read_json(&self.first_seen_file(game))
            .ok()
            .flatten()
            .unwrap_or_default()
    }

    /// What the file deployed to `dest` had when it was first seen, for
    /// `game`'s profiles on this computer.
    pub(super) fn first_seen(&self, game: &str, dest: &Dest) -> Edits {
        self.seen(game)
            .files
            .get(&key(dest))
            .map(|f| f.values.clone())
            .unwrap_or_default()
    }

    /// Notes what the files of `bases` that patchwork hasn't changed have
    /// now, for settings not seen before. Done whenever they're read, and
    /// once a game's exited (see [`Patchwork::note_config_defaults`]), so
    /// what a mod writes on its first run is seen as soon as can be.
    pub(super) fn note_first_seen<'a>(
        &self,
        loaded: &Profile,
        setup: &Setup<'_>,
        bases: impl IntoIterator<Item = (&'a Dest, &'a Base)>,
    ) -> Result<()> {
        let file = self.first_seen_file(&loaded.game);
        let mut seen: Option<Seen> = None;
        let mut changed = false;
        for (dest, base) in bases {
            let Some(src) = &base.untouched else {
                continue;
            };
            let Ok(hash) = ContentHash::of_file(src) else {
                continue;
            };
            let seen = match &mut seen {
                Some(seen) => seen,
                None => seen.insert(self.seen(&loaded.game)),
            };
            let known = seen.files.get(&key(dest));
            if known.is_some_and(|f| f.hash == hash) {
                continue;
            }
            let Some(mut values) = self.values_in(setup, dest, base, src) else {
                continue;
            };
            // what a pack's starting files set isn't the mod's
            if let Some(start) = self.starting_copy(loaded, dest)
                && let Some(pack) = self.values_in(setup, dest, base, &start)
            {
                for (group, fields) in &pack {
                    if let Some(ours) = values.get_mut(group) {
                        ours.retain(|id, _| !fields.contains_key(id));
                    }
                }
                values.retain(|_, fields| !fields.is_empty());
            }
            let entry = seen.files.entry(key(dest)).or_insert_with(|| SeenFile {
                hash,
                values: Edits::new(),
            });
            entry.hash = hash;
            for (group, fields) in values {
                let known = entry.values.entry(group).or_default();
                for (id, value) in fields {
                    known.entry(id).or_insert(value);
                }
            }
            changed = true;
        }
        if changed && let Some(seen) = seen {
            fsutil::write_json(&file, &seen)?;
        }
        Ok(())
    }

    /// Notes what `profile`'s config files have that hasn't been seen
    /// before (see [`Patchwork::note_first_seen`]): worth doing once its
    /// game exits, since that's when mods have written theirs.
    pub fn note_config_defaults(&self, profile: &ProfileRef) -> Result<()> {
        let loaded = self.load_profile(profile)?;
        let registry = self.registry();
        let game = &registry.game(&loaded.game)?.value;
        let setup = self.config_setup(game)?;
        if setup.defs.is_empty() {
            return Ok(());
        }
        let bases = self.config_bases(&loaded, &setup)?;
        self.note_first_seen(&loaded, &setup, &bases)
    }

    /// The settings in `src`, read as the file deployed to `dest`, or
    /// `None` if it can't be.
    fn values_in(
        &self,
        setup: &Setup<'_>,
        dest: &Dest,
        base: &Base,
        src: &std::path::Path,
    ) -> Option<Edits> {
        let def = setup.defs.find(dest)?;
        let hook = self.config_format(&def.format).ok()?;
        let bytes = fs::read(src).ok()?;
        let contents = read(hook, setup, dest, base.beside.as_ref(), &bytes).ok()?;
        Some(contents.values())
    }

    /// The copy of the file deployed to `dest` in `loaded`'s starting
    /// files, if they have one.
    fn starting_copy(&self, loaded: &Profile, dest: &Dest) -> Option<PathBuf> {
        let hash = loaded.starting_files?;
        if !dest.root.is_game() || !self.store.contains(&hash, ArtifactFormat::Dir) {
            return None;
        }
        let tree = self.store.path(&hash, ArtifactFormat::Dir);
        Some(dest.path.under(&tree)).filter(|p| p.is_file())
    }
}
