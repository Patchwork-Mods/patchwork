//! A profile's starting files: what a modpack brings along besides its
//! mods (its `options.txt`, mods' settings and such), to start an instance
//! off with.
//!
//! They're not a mod: they're kept with the profile (see
//! [`Profile::starting_files`](crate::profile::Profile::starting_files)), as
//! one tree in the store, so they sync and export with it. They're copied
//! into the profile's instance once, only where there isn't a file already
//! (see [`seed`]), and from then on they're the game's and the user's, like
//! files the game made itself: deploying never puts them back, and
//! undeploying never takes them out. A new instance (a new machine, or one
//! whose folder was deleted) gets them again.
//!
//! What in a pack's files is content of a kind the game has (a shader pack
//! in `shaderpacks/`, say) is split out of them first, by [`split`], so it
//! becomes a mod on its tab.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::error::IoContext;
use crate::game::GameDef;
use crate::hash::ContentHash;
use crate::relpath::RelPath;
use crate::source::ArtifactFormat;
use crate::store::{hash_path, list_tree};
use crate::{Error, Result};

/// What a file that's off ends with, as launchers leave it.
pub const DISABLED: &str = ".disabled";

/// The file in an instance's folder that says which starting files it's
/// been given (their hash), so they're only copied in once.
pub const SEEDED: &str = ".patchwork-starting-files";

/// A folder of an instance whose entries are mods of a kind of their own:
/// files whose names end with one of `files` ([`DISABLED`] after it meaning
/// it's off), and folders with `marker` in them (a `/` at its end meaning
/// it's a folder).
struct ContentFolder {
    folder: &'static str,
    kind: &'static str,
    files: &'static [&'static str],
    marker: Option<&'static str>,
}

/// The kinds of mod an instance's files can be, by the folder they're in;
/// only those whose kind the game has count. Zips are kept whole: a pack's
/// settings name them (Iris's `config/iris.properties` and a shader pack's
/// `<pack>.zip.txt`; `resourcePacks` in `options.txt`).
const CONTENT: &[ContentFolder] = &[
    ContentFolder {
        folder: "mods",
        kind: "mod",
        files: &[".jar"],
        marker: None,
    },
    ContentFolder {
        folder: "resourcepacks",
        kind: "resourcepack",
        files: &[".zip"],
        marker: Some("pack.mcmeta"),
    },
    ContentFolder {
        folder: "shaderpacks",
        kind: "shader",
        files: &[".zip"],
        marker: Some("shaders/"),
    },
];

/// A mod split out of an instance's files; see [`split`].
#[derive(Debug, Clone)]
pub struct Content {
    /// The game's kind of mod it is.
    pub kind: String,
    /// What to call it: its file's name without the extension, or its
    /// folder's.
    pub name: String,
    /// Its file's or folder's name, without [`DISABLED`].
    pub file_name: String,
    /// Where it was moved to.
    pub path: PathBuf,
    /// How it's kept in the store: zips whole, as a file.
    pub format: ArtifactFormat,
    pub hash: ContentHash,
    /// Whether it's on (it didn't end with [`DISABLED`]).
    pub enabled: bool,
    /// Where it was among the instance's files.
    pub at: RelPath,
}

/// Moves what in `dir` (files in an instance's layout) is a mod of one of
/// the game's kinds (see [`CONTENT`]) out of it, each into a folder of its
/// own under `out`, and returns them, by folder and then name. Two with the
/// same files are kept once. What's left in `dir` is the starting files.
pub fn split(game: &GameDef, dir: &Path, out: &Path) -> Result<Vec<Content>> {
    let files = if dir.is_dir() {
        list_tree(dir)?
    } else {
        Vec::new()
    };
    let folders: BTreeSet<(usize, &str)> = files
        .iter()
        .filter_map(|(rel, _)| {
            let (top, inner) = rel.as_str().split_once('/')?;
            let (name, inside) = inner.split_once('/')?;
            CONTENT.iter().enumerate().find_map(|(i, c)| {
                let marker = c.marker?;
                let found = match marker.strip_suffix('/') {
                    Some(folder) => inside.starts_with(&format!("{folder}/")),
                    None => inside == marker,
                };
                (c.folder == top && found).then_some((i, name))
            })
        })
        .collect();

    // each entry by its folder and name without `.disabled`: whether it's
    // a file, whether it's on, and where it is
    let mut found: BTreeMap<(usize, String), (bool, bool, String)> = BTreeMap::new();
    for (rel, _) in &files {
        let Some((i, name, file)) = content_of(game, rel.as_str(), &folders) else {
            continue;
        };
        let (bare, on) = match name.strip_suffix(DISABLED).filter(|_| file) {
            Some(bare) => (bare, false),
            None => (name, true),
        };
        let at = format!("{}/{name}", CONTENT[i].folder);
        found.entry((i, bare.to_owned())).or_insert((file, on, at));
    }

    let mut split = Vec::new();
    let mut hashes = BTreeSet::new();
    for (n, ((i, file_name), (file, enabled, at))) in found.into_iter().enumerate() {
        let from = dir.join(&at);
        let to = out.join(n.to_string()).join(&file_name);
        fs::create_dir_all(to.parent().expect("under `out`")).at(out)?;
        fs::rename(&from, &to).at(&from)?;
        let format = if file {
            ArtifactFormat::File
        } else {
            ArtifactFormat::Dir
        };
        let hash = hash_path(&to, format)?;
        if !hashes.insert(hash) {
            continue;
        }
        let name = match file_name.rsplit_once('.') {
            Some((stem, _)) if file && !stem.is_empty() => stem.to_owned(),
            _ => file_name.clone(),
        };
        split.push(Content {
            kind: CONTENT[i].kind.to_owned(),
            name,
            file_name,
            path: to,
            format,
            hash,
            enabled,
            at: RelPath::new(&at).map_err(Error::Invalid)?,
        });
    }
    remove_empty_dirs(dir)?;
    Ok(split)
}

/// Which of [`CONTENT`]'s mods `rel` (a path in the instance) is part of,
/// if any: the content folder, the entry's name in it, and whether it's a
/// file of its own (rather than in a folder). `folders` are the content
/// folders' entries that have their marker in them.
fn content_of<'a>(
    game: &GameDef,
    rel: &'a str,
    folders: &BTreeSet<(usize, &str)>,
) -> Option<(usize, &'a str, bool)> {
    let (top, inner) = rel.split_once('/')?;
    let i = CONTENT
        .iter()
        .position(|c| c.folder == top && game.kinds.contains_key(c.kind))?;
    match inner.split_once('/') {
        None => {
            let name = inner.strip_suffix(DISABLED).unwrap_or(inner);
            let ends = |ext: &&str| {
                name.len() > ext.len()
                    && name.is_char_boundary(name.len() - ext.len())
                    && name[name.len() - ext.len()..].eq_ignore_ascii_case(ext)
            };
            CONTENT[i]
                .files
                .iter()
                .any(ends)
                .then_some((i, inner, true))
        }
        Some((dir, _)) => folders.contains(&(i, dir)).then_some((i, dir, false)),
    }
}

/// Removes the folders under `dir` that have nothing in them.
fn remove_empty_dirs(dir: &Path) -> Result<()> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Ok(());
    };
    for entry in entries {
        let path = entry.at(dir)?.path();
        if path.is_dir() && !path.is_symlink() {
            remove_empty_dirs(&path)?;
            // only goes if it's now empty
            let _ = fs::remove_dir(&path);
        }
    }
    Ok(())
}

/// Copies the files in `tree` (starting files, in the store) into `root`
/// (an instance's folder) where there's nothing at their path yet, as
/// files the user can change. Returns how many it copied.
pub fn seed(tree: &Path, root: &Path) -> Result<usize> {
    let mut copied = 0;
    for (rel, src) in list_tree(tree)? {
        let target = rel.under(root);
        if target.symlink_metadata().is_ok() {
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).at(parent)?;
        }
        fs::copy(&src, &target).at(&src)?;
        // the store's copies are read-only
        let mut perms = fs::metadata(&target).at(&target)?.permissions();
        if perms.readonly() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                perms.set_mode(perms.mode() | 0o200);
            }
            #[cfg(not(unix))]
            #[allow(clippy::permissions_set_readonly_false)]
            perms.set_readonly(false);
            fs::set_permissions(&target, perms).at(&target)?;
        }
        copied += 1;
    }
    Ok(copied)
}

/// The starting files `root` (an instance's folder) was last given, if
/// any; see [`SEEDED`].
pub fn seeded(root: &Path) -> Option<ContentHash> {
    fs::read_to_string(root.join(SEEDED))
        .ok()?
        .trim()
        .parse()
        .ok()
}

/// Notes that `root` has been given the starting files `hash`.
pub fn mark_seeded(root: &Path, hash: &ContentHash) -> Result<()> {
    let path = root.join(SEEDED);
    fs::write(&path, format!("{hash}\n")).at(&path)
}

#[cfg(test)]
mod tests;
