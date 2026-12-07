//! Folders: groups of a profile's mods (see [`Profile::folders`]).

use uuid::Uuid;

use super::Patchwork;
use crate::profile::{Folder, Profile, ProfileRef, no_such_mod};
use crate::{Error, Result, tr};

impl Patchwork {
    /// Adds a folder called `name` and puts `mods` in it, where the first
    /// of them is. With no mods it's empty, and shown after the rest until
    /// a mod goes in.
    pub fn add_folder(&self, profile: &ProfileRef, name: &str, mods: &[String]) -> Result<Folder> {
        let mut loaded = self.load_profile(profile)?;
        let name = folder_name(&loaded, name, None)?;
        let folder = Folder::new(&name);
        for name in mods {
            let label = loaded.label();
            loaded
                .find_mut(name)
                .ok_or_else(|| no_such_mod(&label, name))?
                .folder = Some(folder.id);
        }
        loaded.folders.push(folder.clone());
        self.save_profile(profile, &loaded)?;
        Ok(folder)
    }

    /// Renames the folder `folder` names (see [`Profile::find_folder`]).
    /// A linked folder's set is renamed, for every profile that includes it.
    pub fn rename_folder(&self, profile: &ProfileRef, folder: &str, name: &str) -> Result<()> {
        let mut loaded = self.load_profile(profile)?;
        let id = loaded.find_folder(folder)?.id;
        if id == loaded.id {
            return Err(personal_folder(&loaded));
        }
        let name = folder_name(&loaded, name, Some(id))?;
        if loaded.include(id).is_some() {
            return self.rename_set(id, &name);
        }
        let f = loaded.folders.iter_mut().find(|f| f.id == id);
        f.expect("just found").name = name;
        self.save_profile(profile, &loaded)
    }

    /// Removes a folder. Its mods stay where they are, in no folder.
    pub fn remove_folder(&self, profile: &ProfileRef, folder: &str) -> Result<()> {
        let mut loaded = self.load_profile(profile)?;
        let found = loaded.find_folder(folder)?;
        let id = found.id;
        if id == loaded.id {
            return Err(personal_folder(&loaded));
        }
        if loaded.include(id).is_some() {
            return Err(Error::invalid(tr!(
                "folder-is-set",
                name = found.name.as_str()
            )));
        }
        loaded.folders.retain(|f| f.id != id);
        for m in loaded.mods.iter_mut().filter(|m| m.folder == Some(id)) {
            m.folder = None;
        }
        self.save_profile(profile, &loaded)
    }

    /// Puts mod `name` in `folder`, at its end, or with `None` takes it
    /// out of the folder it's in, to just after it.
    pub fn set_mod_folder(
        &self,
        profile: &ProfileRef,
        name: &str,
        folder: Option<&str>,
    ) -> Result<()> {
        self.set_mods_folder(profile, &[name.to_owned()], folder)
    }

    /// Moves all of `names` as [`Self::set_mod_folder`] does, in one change,
    /// keeping their order among themselves.
    pub fn set_mods_folder(
        &self,
        profile: &ProfileRef,
        names: &[String],
        folder: Option<&str>,
    ) -> Result<()> {
        let mut loaded = self.load_profile(profile)?;
        let id = folder
            .map(|f| loaded.find_folder(f))
            .transpose()?
            .map(|f| f.id);
        // in the order they're listed, since each goes to the end of the
        // folder, or, taken out, the other way, since each goes just after it
        let mut ordered: Vec<&String> = names.iter().collect();
        ordered.sort_by_key(|n| loaded.mods.iter().position(|m| &m.name == *n));
        if id.is_none() {
            ordered.reverse();
        }
        let mut moved = false;
        for name in ordered {
            moved |= move_to_folder(&mut loaded, name, id)?;
        }
        if moved {
            self.save_profile(profile, &loaded)?;
        }
        Ok(())
    }

    /// Turns all of a folder's mods on or off.
    pub fn set_folder_enabled(
        &self,
        profile: &ProfileRef,
        folder: &str,
        enabled: bool,
    ) -> Result<()> {
        let mut loaded = self.load_profile(profile)?;
        let id = loaded.find_folder(folder)?.id;
        for m in loaded.mods.iter_mut().filter(|m| m.folder == Some(id)) {
            m.enabled = enabled;
        }
        self.save_profile(profile, &loaded)
    }

    /// Makes one of a synced profile's own folders optional, so that
    /// everyone it's synced with gets its mods but each person opts in for
    /// themselves, or with `optional` false required again (see
    /// [`Folder::optional`]). Whether its mods are on for this person stays
    /// as it is: making it optional opts them in if any are on, and making
    /// it required gives everyone the mods as they have them.
    ///
    /// Only a profile that's shared from here can have one made optional,
    /// and only its own folders (not one that's in other profiles too, or
    /// the personal layer's) can be. One can be made required anywhere, as
    /// in a profile that's stopped being synced.
    pub fn set_folder_optional(
        &self,
        profile: &ProfileRef,
        folder: &str,
        optional: bool,
    ) -> Result<()> {
        let mut loaded = self.load_profile(profile)?;
        let found = loaded.find_folder(folder)?.clone();
        if found.optional == optional {
            return Ok(());
        }
        if found.id == loaded.id {
            return Err(Error::invalid(tr!(
                "folder-personal-optional",
                profile = loaded.label()
            )));
        }
        if loaded.include(found.id).is_some() {
            return Err(Error::invalid(tr!(
                "folder-shared-optional",
                name = found.name.as_str()
            )));
        }
        if self.is_followed(profile)? {
            return Err(Error::invalid(tr!(
                "folder-followed-optional",
                profile = loaded.label()
            )));
        }
        if optional && !self.is_synced(profile) {
            return Err(Error::invalid(tr!(
                "folder-unsynced-optional",
                profile = loaded.label(),
                name = found.name.as_str()
            )));
        }
        let f = loaded.folders.iter_mut().find(|f| f.id == found.id);
        f.expect("just found").optional = optional;
        self.save_profile(profile, &loaded)
    }
}

/// The personal layer's folder (see [`crate::personal`]) isn't one to
/// rename or remove: it's there while it has mods.
fn personal_folder(loaded: &Profile) -> Error {
    Error::invalid(tr!(
        "folder-personal-share",
        profile = loaded.label(),
        name = crate::personal::PERSONAL_NAME
    ))
}

/// Puts mod `name` in folder `id`, at its end, or with `None` takes it out
/// of the folder it's in, to just after it. Returns whether that changed
/// anything.
pub(super) fn move_to_folder(loaded: &mut Profile, name: &str, id: Option<Uuid>) -> Result<bool> {
    let from = loaded
        .mods
        .iter()
        .position(|m| m.name == name)
        .ok_or_else(|| no_such_mod(&loaded.label(), name))?;
    if loaded.mods[from].folder == id {
        return Ok(false);
    }
    let mut moving = loaded.mods.remove(from);
    // after the last mod of the folder it's going into, or taken out,
    // of the one it was in; where it was if there's none
    let after = id.or(moving.folder);
    moving.folder = id;
    let to = after
        .and_then(|f| loaded.mods.iter().rposition(|m| m.folder == Some(f)))
        .map_or(from, |last| last + 1);
    loaded.mods.insert(to, moving);
    Ok(true)
}

/// `name` trimmed, if it isn't blank and no folder of `profile` but
/// `except` has it (ignoring case).
fn folder_name(profile: &Profile, name: &str, except: Option<Uuid>) -> Result<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::invalid(tr!("folder-needs-name")));
    }
    let taken = profile
        .all_folders()
        .any(|f| Some(f.id) != except && f.name.eq_ignore_ascii_case(name));
    if taken {
        return Err(Error::invalid(tr!(
            "folder-name-taken",
            profile = profile.label(),
            name = name.to_string()
        )));
    }
    Ok(name.to_owned())
}
