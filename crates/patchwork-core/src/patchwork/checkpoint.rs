//! Undo for any change to profiles and shared sets, without each change
//! saying how to take itself back.
//!
//! A [`Checkpoint`] is the files that hold every profile and set as they
//! are at one moment: `profile.toml` and `profile.lock`, the personal
//! layer's `personal.toml` and `personal.lock`, and each set's `set.toml`.
//! A checkpoint from before a change and [`Patchwork::edit_since`] after
//! it make an [`Edit`], just the files that changed, both ways, which
//! [`Patchwork::undo_edit`] and [`Patchwork::redo_edit`] write back. So
//! whatever a change does to those files, a shared set and the other
//! profiles that include it among them, is undone with it, and a new kind
//! of change can be undone without any code of its own.
//!
//! What only this machine keeps about a profile apart from its personal
//! layer (deploy history, sync bookkeeping) isn't part of it: an undo is
//! a change like any other, and synced as one.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use uuid::Uuid;

use super::Patchwork;
use crate::error::IoContext;
use crate::fsutil;
use crate::profile::ProfileRef;
use crate::{Error, Result, tr};

/// The files a profile's folder has that a checkpoint keeps.
const PROFILE_FILES: [&str; 2] = ["profile.toml", "profile.lock"];
/// Likewise its folder in `profile-state/`, its personal layer.
const STATE_FILES: [&str; 2] = ["personal.toml", "personal.lock"];
/// Likewise a set's folder.
const SET_FILES: [&str; 1] = ["set.toml"];

/// Every profile's and set's files as they were at one moment.
#[derive(Debug, Clone, Default)]
pub struct Checkpoint {
    files: BTreeMap<PathBuf, Vec<u8>>,
}

/// What a change did to the files a [`Checkpoint`] keeps.
#[derive(Debug, Clone)]
pub struct Edit {
    files: Vec<FileEdit>,
}

#[derive(Debug, Clone)]
struct FileEdit {
    path: PathBuf,
    /// What a file was before and after, `None` where it wasn't there.
    before: Option<Vec<u8>>,
    after: Option<Vec<u8>>,
}

impl FileEdit {
    /// Lockfiles only say what the rest resolved to, so one changed since
    /// (by locking the mods again, say) is written over rather than keeping
    /// the change from being undone.
    fn guarded(&self) -> bool {
        self.path.extension().is_none_or(|e| e != "lock")
    }
}

impl Edit {
    /// The profiles whose own files it changes.
    pub fn profiles(&self) -> BTreeSet<ProfileRef> {
        self.files
            .iter()
            .filter(|f| !is_set_file(&f.path))
            .filter_map(|f| owner(&f.path))
            .map(|uuid| ProfileRef { uuid })
            .collect()
    }

    /// The sets whose files it changes.
    fn sets(&self) -> BTreeSet<Uuid> {
        self.files
            .iter()
            .filter(|f| is_set_file(&f.path))
            .filter_map(|f| owner(&f.path))
            .collect()
    }
}

/// Whether `path` is a set's file rather than a profile's.
fn is_set_file(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|n| SET_FILES.iter().any(|s| n == *s))
}

/// The profile or set `path` belongs to: its folder's name.
fn owner(path: &Path) -> Option<Uuid> {
    path.parent()?.file_name()?.to_str()?.parse().ok()
}

impl Patchwork {
    /// Every profile's and set's files as they are now.
    pub fn checkpoint(&self) -> Result<Checkpoint> {
        let mut files = BTreeMap::new();
        for (dir, names) in [
            (self.paths.profiles(), &PROFILE_FILES[..]),
            (self.paths.profile_state(), &STATE_FILES[..]),
            (self.paths.sets(), &SET_FILES[..]),
        ] {
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.filter_map(|e| e.ok()) {
                if entry.file_name().to_string_lossy().parse::<Uuid>().is_err() {
                    continue;
                }
                for name in names {
                    let path = entry.path().join(name);
                    if let Some(bytes) = read(&path)? {
                        files.insert(path, bytes);
                    }
                }
            }
        }
        Ok(Checkpoint { files })
    }

    /// What's changed since `before` was taken, or `None` if nothing has.
    pub fn edit_since(&self, before: &Checkpoint) -> Result<Option<Edit>> {
        let mut after = self.checkpoint()?.files;
        let mut files = Vec::new();
        for (path, was) in &before.files {
            match after.remove(path) {
                Some(now) if now == *was => {}
                now => files.push(FileEdit {
                    path: path.clone(),
                    before: Some(was.clone()),
                    after: now,
                }),
            }
        }
        // what's left is new
        files.extend(after.into_iter().map(|(path, now)| FileEdit {
            path,
            before: None,
            after: Some(now),
        }));
        Ok((!files.is_empty()).then_some(Edit { files }))
    }

    /// Puts the files `edit` changed back as they were before it.
    pub fn undo_edit(&self, edit: &Edit) -> Result<()> {
        self.apply_edit(edit, false)
    }

    /// Puts the files `edit` changed back as they were after it, once it's
    /// been undone.
    pub fn redo_edit(&self, edit: &Edit) -> Result<()> {
        self.apply_edit(edit, true)
    }

    fn apply_edit(&self, edit: &Edit, redo: bool) -> Result<()> {
        fn sides(f: &FileEdit, redo: bool) -> (&Option<Vec<u8>>, &Option<Vec<u8>>) {
            match redo {
                true => (&f.before, &f.after),
                false => (&f.after, &f.before),
            }
        }
        // Nothing's written unless all of it can be: one changed since
        // by something else (a sync, another window) would be lost.
        for file in edit.files.iter().filter(|f| f.guarded()) {
            let (from, _) = sides(file, redo);
            if read(&file.path)? != *from {
                let (what, name) = self.what_changed(&file.path);
                return Err(Error::invalid(tr!(
                    "checkpoint-changed",
                    what = what,
                    name = name,
                    redo = if redo { "redo" } else { "undo" }
                )));
            }
        }
        // the profiles that include a set as it was, before it's put back
        let mut changed = edit.profiles();
        for set in edit.sets() {
            changed.extend(self.profiles_including(set)?);
        }
        for file in &edit.files {
            let (_, to) = sides(file, redo);
            match to {
                Some(bytes) => fsutil::atomic_write(&file.path, bytes)?,
                None => remove(&file.path)?,
            }
        }
        for set in edit.sets() {
            changed.extend(self.profiles_including(set)?);
        }
        for profile in &changed {
            self.profile_changed(profile, false);
        }
        Ok(())
    }

    /// What the profile or set `path` is one of the files of is, for
    /// `checkpoint-changed`'s `$what`, and its name if it's known.
    fn what_changed(&self, path: &Path) -> (&'static str, String) {
        let Some(uuid) = owner(path) else {
            return ("unknown", String::new());
        };
        if is_set_file(path) {
            return match self.load_set(uuid) {
                Ok(Some(set)) => ("set", set.name),
                _ => ("shared", String::new()),
            };
        }
        match self.load_profile(&ProfileRef { uuid }) {
            Ok(p) => ("profile", p.label()),
            Err(_) => ("unknown", String::new()),
        }
    }
}

/// A file's contents, or `None` if it isn't there.
fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).at(path),
    }
}

/// Removes a file that wasn't there before, and its folder if that's left
/// empty (a profile's or set's that the change made).
fn remove(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e).at(path),
    }
    if let Some(dir) = path.parent()
        && fs::read_dir(dir).is_ok_and(|mut d| d.next().is_none())
    {
        let _ = fs::remove_dir(dir);
    }
    Ok(())
}
