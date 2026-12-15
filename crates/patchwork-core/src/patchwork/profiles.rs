//! Creating, finding, loading and removing profiles, and where their files
//! live.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::Patchwork;
use super::personal::keep_added;
use crate::deploy::DeployTarget;
use crate::error::IoContext;
use crate::fsutil;
use crate::lock::Lockfile;
use crate::personal::{self, Personal};
use crate::profile::{
    Include, Naming, PROFILE_SCHEMA, Profile, ProfileRef, SCHEMA_WITHOUT_INCLUDES, profile_name,
};
use crate::set;
use crate::{Error, Result, tr};

#[derive(Debug, Default, Serialize, Deserialize)]
struct State {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    current_profile: Option<String>,
    /// The profile last used for each game, so the GUI can reopen it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    last_profiles: BTreeMap<String, String>,
    /// When each profile's game was last started from patchwork, in
    /// seconds since the Unix epoch, by profile id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    played: BTreeMap<String, u64>,
}

impl Patchwork {
    pub fn current_profile(&self) -> Result<Option<ProfileRef>> {
        let state: State = fsutil::read_toml(&self.paths.state_file())?.unwrap_or_default();
        state.current_profile.map(|p| p.parse()).transpose()
    }

    /// The profile last used for each game, by game id.
    pub fn last_profiles(&self) -> Result<BTreeMap<String, ProfileRef>> {
        let state: State = fsutil::read_toml(&self.paths.state_file())?.unwrap_or_default();
        Ok(state
            .last_profiles
            .into_iter()
            .filter_map(|(game, p)| Some((game, p.parse().ok()?)))
            .collect())
    }

    /// Makes `profile` the current one, and the last one used for its game.
    pub fn use_profile(&self, profile: &ProfileRef) -> Result<()> {
        let loaded = self.load_profile(profile)?;
        let mut state: State = fsutil::read_toml(&self.paths.state_file())?.unwrap_or_default();
        state.current_profile = Some(profile.to_string());
        state.last_profiles.insert(loaded.game, profile.to_string());
        fsutil::write_toml(&self.paths.state_file(), &state)
    }

    /// When each profile's game was last started from patchwork, in seconds
    /// since the Unix epoch.
    pub fn last_played(&self) -> Result<BTreeMap<ProfileRef, u64>> {
        let state: State = fsutil::read_toml(&self.paths.state_file())?.unwrap_or_default();
        Ok(state
            .played
            .into_iter()
            .filter_map(|(p, at)| Some((p.parse().ok()?, at)))
            .collect())
    }

    /// Notes that `profile`'s game was started just now, for
    /// [`Self::last_played`].
    pub fn mark_played(&self, profile: &ProfileRef) -> Result<()> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let mut state: State = fsutil::read_toml(&self.paths.state_file())?.unwrap_or_default();
        state.played.insert(profile.to_string(), now);
        fsutil::write_toml(&self.paths.state_file(), &state)
    }

    /// Creates `<game>/<name>`, which must not already exist.
    pub fn create_profile(&self, game: &str, name: &str) -> Result<ProfileRef> {
        self.create_profile_with(game, name, &BTreeMap::new())
    }

    /// Creates `<game>/<name>`, which must not already exist, picking
    /// `env` for the game's `[env]` axes (as a new profile's are asked
    /// for: see [`Self::new_profile_axes`]). The rest are left unpicked.
    pub fn create_profile_with(
        &self,
        game: &str,
        name: &str,
        env: &BTreeMap<String, String>,
    ) -> Result<ProfileRef> {
        let mut profile = Profile::new(game, &profile_name(name)?);
        {
            let registry = self.registry();
            let def = &registry.game(game)?.value;
            for (axis, value) in env {
                profile
                    .env
                    .insert(axis.clone(), def.env.check(axis, value)?);
            }
        }
        self.check_new_name(&profile)?;
        let profile_ref = profile.reference();
        self.save_profile(&profile_ref, &profile)?;
        Ok(profile_ref)
    }

    /// Renames a profile within its game. Everything else refers to it by
    /// id, so nothing else has to change. A synced profile is only renamed
    /// for the person (here and on their linked computers: see [`Naming`])
    /// unless they `suggest` the name to everyone it's shared with, which
    /// makes it the name it's shared under, for each of them to take or
    /// not (see [`Patchwork::take_shared_name`]). Followers can't suggest
    /// one.
    pub fn rename_profile(&self, profile: &ProfileRef, name: &str, suggest: bool) -> Result<()> {
        let name = profile_name(name)?;
        let mut loaded = self.load_profile(profile)?;
        if suggest && self.is_followed(profile)? {
            return Err(Error::invalid(tr!(
                "rename-followed",
                profile = loaded.label()
            )));
        }
        let shared = loaded.naming.shared.clone().unwrap_or(loaded.name.clone());
        let nothing = loaded.name == name
            && match suggest {
                true => shared == name,
                // renaming it to its own name settles a suggestion
                false => loaded.naming.suggested().is_none(),
            };
        if nothing {
            return Ok(());
        }
        loaded.name = name;
        loaded.naming = match suggest || !self.is_synced(profile) || shared == loaded.name {
            true => Naming::default(),
            // what everyone else calls it stays as it is, and doesn't ask
            false => Naming {
                kept: Some(shared.clone()),
                shared: Some(shared),
            },
        };
        self.check_new_name(&loaded)?;
        self.save_profile(profile, &loaded)
    }

    /// Takes the name a synced profile is shared under, which someone
    /// suggested (see [`Naming::suggested`]), in place of the person's own.
    pub fn take_shared_name(&self, profile: &ProfileRef) -> Result<()> {
        let mut loaded = self.load_profile(profile)?;
        let Some(shared) = loaded.naming.shared.take() else {
            return Ok(());
        };
        loaded.name = shared;
        loaded.naming = Naming::default();
        self.check_new_name(&loaded)?;
        self.save_profile(profile, &loaded)
    }

    /// Keeps the person's own name for a synced profile over the one
    /// someone suggested (see [`Naming::suggested`]), so they aren't asked
    /// about it again.
    pub fn keep_own_name(&self, profile: &ProfileRef) -> Result<()> {
        let mut loaded = self.load_profile(profile)?;
        if loaded.naming.suggested().is_none() {
            return Ok(());
        }
        loaded.naming.kept = loaded.naming.shared.clone();
        self.save_profile(profile, &loaded)
    }

    /// Copies a profile to `<game>/<name>` with a new id: its mods, its
    /// lockfile and whether it uses an instance, but not what's in it. The copy hasn't been deployed, so it has nothing to revert
    /// to.
    pub fn duplicate_profile(&self, profile: &ProfileRef, name: &str) -> Result<ProfileRef> {
        let mut copy = self.load_profile(profile)?;
        // the copy isn't synced, so its personal mods are its own
        super::personal::fold_personal(&mut copy, profile.uuid);
        copy.id = Uuid::new_v4();
        copy.name = profile_name(name)?;
        copy.naming = Naming::default();
        self.check_new_name(&copy)?;
        let copy_ref = copy.reference();
        let lock = self.load_lock(profile)?;
        self.save_profile(&copy_ref, &copy)?;
        if let Some(lock) = lock {
            self.save_lock(&copy_ref, &lock)?;
        }
        self.copy_local_settings(profile, &copy_ref)?;
        Ok(copy_ref)
    }

    /// `profile`'s name if no other profile for its game has it, else the
    /// first free one numbered after it ("Name 2"), for one that arrives
    /// under a name that's taken here.
    pub(super) fn free_name(&self, profile: &Profile) -> Result<String> {
        let profiles = self.profiles()?;
        let taken = |name: &str| {
            profiles
                .iter()
                .any(|(r, p)| r.uuid != profile.id && p.is_named(&profile.game, name))
        };
        Ok(match taken(&profile.name) {
            true => numbered_name(&profile.name, taken),
            false => profile.name.clone(),
        })
    }

    /// Fails if another profile for `profile`'s game already has its name,
    /// ignoring case. The name itself has been through [`profile_name`].
    pub(super) fn check_new_name(&self, profile: &Profile) -> Result<()> {
        if let Some((_, taken)) = self
            .profiles()?
            .into_iter()
            .find(|(r, p)| r.uuid != profile.id && p.is_named(&profile.game, &profile.name))
        {
            return Err(Error::invalid(tr!(
                "profile-exists",
                profile = taken.label()
            )));
        }
        Ok(())
    }

    /// Removes the profile and everything kept with it: its lockfile, what
    /// was recorded when it was deployed, and its instance folder with
    /// whatever the game keeps there (see [`Patchwork::instance_contents`]).
    /// The sets it included are settled (see [`Patchwork::settle_set`]).
    /// Mods deployed anywhere but its instance folder have to be undeployed
    /// first, so they aren't left in the game with nothing keeping track of
    /// them. If it was the current profile, there's no current profile
    /// afterwards.
    pub fn remove_profile(&self, profile: &ProfileRef) -> Result<()> {
        let removing = self.removing.lock().unwrap();
        let loaded = self.load_profile(profile)?;
        let target = self.deploy_target(&loaded)?;
        let deployed = self.deploy_state(&target)?.profile;
        if deployed.as_deref() == Some(profile.to_string().as_str())
            && !self.all_in_instance(&target)?
        {
            let label = loaded.label();
            return Err(self.undeploy_first(
                &target,
                tr!("delete-deployed", profile = label.as_str()),
                &tr!("delete-deployed-why", profile = label.as_str()),
            )?);
        }
        self.remove_instance(profile, &loaded.game)?;
        let came_from = self.sets_folders_came_from(profile)?;
        let dir = self.profile_dir(profile);
        fs::remove_dir_all(&dir).at(&dir)?;
        let state = self.profile_state_dir(profile);
        if state.exists() {
            fs::remove_dir_all(&state).at(&state)?;
        }
        let mut state: State = fsutil::read_toml(&self.paths.state_file())?.unwrap_or_default();
        let id = profile.to_string();
        let before = state.last_profiles.len();
        state.last_profiles.retain(|_, p| *p != id);
        // both, not `||`, which would skip the second once the first is true
        let played = state.played.remove(&id).is_some();
        let forgotten = state.last_profiles.len() != before || played;
        if state.current_profile.as_deref() == Some(id.as_str()) {
            state.current_profile = None;
            fsutil::write_toml(&self.paths.state_file(), &state)?;
        } else if forgotten {
            fsutil::write_toml(&self.paths.state_file(), &state)?;
        }
        drop(removing);
        // so that it stops being synced, rather than coming back
        self.profile_changed(profile, false);
        // a set it shared with just one other profile is that one's own now
        for include in loaded.shared_includes() {
            self.settle_set(include.set)?;
        }
        for set in came_from {
            self.settle_set(set)?;
        }
        Ok(())
    }

    /// Every profile on this machine, sorted by game then name.
    pub fn profiles(&self) -> Result<Vec<(ProfileRef, Profile)>> {
        let mut profiles = Vec::new();
        let Ok(entries) = fs::read_dir(self.paths.profiles()) else {
            return Ok(profiles);
        };
        for entry in entries.filter_map(|e| e.ok()) {
            let Ok(profile_ref) = entry.file_name().to_string_lossy().parse::<ProfileRef>() else {
                continue;
            };
            if self.profile_file(&profile_ref).is_file() {
                let loaded = self.load_profile(&profile_ref)?;
                profiles.push((profile_ref, loaded));
            }
        }
        profiles.sort_by(|(_, a), (_, b)| (&a.game, &a.name).cmp(&(&b.game, &b.name)));
        Ok(profiles)
    }

    /// Looks up a profile by `<game>/<name>` or by its id.
    pub fn find_profile(&self, query: &str) -> Result<ProfileRef> {
        if let Ok(profile_ref) = query.parse::<ProfileRef>()
            && self.profile_file(&profile_ref).is_file()
        {
            return Ok(profile_ref);
        }
        self.profiles()?
            .into_iter()
            .find(|(_, p)| p.label() == query)
            .map(|(r, _)| r)
            .ok_or_else(|| Error::invalid(tr!("profile-not-found", name = query.to_string())))
    }

    /// Moves profiles from `profiles/<game>/<name>/` (schema 1) to
    /// `profiles/<id>/`, giving each one an id.
    pub(super) fn migrate_profiles(&self) -> Result<()> {
        let Ok(games) = fs::read_dir(self.paths.profiles()) else {
            return Ok(());
        };
        let mut state: State = fsutil::read_toml(&self.paths.state_file())?.unwrap_or_default();
        let mut state_changed = false;
        for game in games.filter_map(|e| e.ok()) {
            let game_dir = game.path();
            let game_id = game.file_name().to_string_lossy().into_owned();
            if game_id.parse::<ProfileRef>().is_ok() || !game_dir.is_dir() {
                continue;
            }
            for entry in fs::read_dir(&game_dir)
                .at(&game_dir)?
                .filter_map(|e| e.ok())
            {
                let old_dir = entry.path();
                let old_file = old_dir.join("profile.toml");
                let Some(mut table) = fsutil::read_toml::<toml::Table>(&old_file)? else {
                    continue;
                };
                let name = entry.file_name().to_string_lossy().into_owned();
                let id = Uuid::new_v4();
                table.insert("schema".into(), (SCHEMA_WITHOUT_INCLUDES as i64).into());
                table.insert("id".into(), id.to_string().into());
                table.insert("name".into(), name.clone().into());
                let profile_ref = ProfileRef { uuid: id };
                let new_dir = self.profile_dir(&profile_ref);
                fs::rename(&old_dir, &new_dir).at(&old_dir)?;
                fsutil::write_toml(&self.profile_file(&profile_ref), &table)?;

                let label = format!("{game_id}/{name}");
                if state.current_profile.as_deref() == Some(label.as_str()) {
                    state.current_profile = Some(profile_ref.to_string());
                    state_changed = true;
                }
                // Profiles only shared their game's target back then.
                let target = DeployTarget::Game(game_id.clone());
                let mut deployed = self.deploy_state(&target)?;
                if deployed.profile.as_deref() == Some(label.as_str()) {
                    deployed.profile = Some(profile_ref.to_string());
                    fsutil::write_json(&self.deploy_state_file(&target), &deployed)?;
                }
            }
            // Only goes if it's now empty.
            let _ = fs::remove_dir(&game_dir);
        }
        if state_changed {
            fsutil::write_toml(&self.paths.state_file(), &state)?;
        }
        Ok(())
    }

    /// Moves what only this machine knows about each profile out of the
    /// profile's folder, and gives local mods ids that work anywhere; both
    /// came about so profiles could be kept in step between machines.
    pub(super) fn migrate_profile_state(&self) -> Result<()> {
        let Ok(entries) = fs::read_dir(self.paths.profiles()) else {
            return Ok(());
        };
        for entry in entries.filter_map(|e| e.ok()) {
            let Ok(profile) = entry.file_name().to_string_lossy().parse::<ProfileRef>() else {
                continue;
            };
            if !self.profile_file(&profile).is_file() {
                continue;
            }
            let old_dir = self.profile_dir(&profile);
            let new_dir = self.profile_state_dir(&profile);
            let mut moved = false;
            for name in ["deployed.toml", "history"] {
                let old = old_dir.join(name);
                if old.exists() {
                    let new = new_dir.join(name);
                    fs::create_dir_all(&new_dir).at(&new_dir)?;
                    fs::rename(&old, &new).at(&old)?;
                    moved = true;
                }
            }
            if moved {
                self.migrate_history_local_mods(&profile)?;
            }
            self.migrate_local_mods(&profile)?;
            // not worth failing to start over
            if let Err(e) = self.migrate_instance_files(&profile) {
                self.reporter
                    .report(crate::event::Event::Warning(e.to_string()));
            }
        }
        Ok(())
    }

    pub fn load_profile(&self, profile: &ProfileRef) -> Result<Profile> {
        let path = self.profile_file(profile);
        let mut loaded: Profile = fsutil::read_toml(&path)?
            .ok_or_else(|| Error::invalid(tr!("profile-no-id", id = profile.to_string())))?;
        if loaded.schema > PROFILE_SCHEMA {
            return Err(Error::Schema {
                kind: "profile",
                path,
                found: loaded.schema,
                supported: PROFILE_SCHEMA,
            });
        }
        // Whatever an older schema had has been moved where it is now, so
        // it's saved as the current one (see `Profile::saved_schema`).
        loaded.schema = PROFILE_SCHEMA;
        // its personal layer is included like a set, with the sets it
        // includes personally (see `crate::personal`)
        let personal = self.load_personal(profile)?;
        if let Some(personal) = &personal {
            loaded.includes.extend(personal.includes(profile.uuid));
            // what the person calls it, over the name it's shared under
            if let Some(name) = personal.name.as_ref().filter(|n| **n != loaded.name) {
                let shared = std::mem::replace(&mut loaded.name, name.clone());
                loaded.naming = Naming {
                    shared: Some(shared),
                    kept: personal.kept_name.clone(),
                };
            }
        }
        // the optional folders' mods are on as the person's opted in
        personal::apply_opt_ins(
            &mut loaded,
            personal.as_ref().map_or(&[], |p| p.optional.as_slice()),
        );
        let mut failed = None;
        set::expand(&mut loaded, |id| match self.load_set(id) {
            Ok(found) => found,
            Err(e) => {
                failed.get_or_insert(e);
                None
            }
        });
        match failed {
            Some(e) => Err(e),
            None => Ok(loaded),
        }
    }

    /// Saves a profile as [`Patchwork::load_profile`] gives it: its own
    /// mods to its file, and the mods of the sets it includes to those
    /// sets, if they've changed (see [`set::collapse`]). Its personal
    /// layer is saved to its own file, or removed if the profile no longer
    /// includes it, with which of the optional folders' mods are on (see
    /// [`personal::OptIn`]), since those are stored off. A set it no longer includes is settled (see
    /// [`Patchwork::settle_set`]): one only one profile still includes
    /// becomes that profile's own folder.
    pub(super) fn save_profile(&self, profile: &ProfileRef, value: &Profile) -> Result<()> {
        // a reorder may have taken a folder's mods apart
        let grouped;
        let value = if value.mods.iter().any(|m| m.folder.is_some()) {
            let mut copy = value.clone();
            copy.group_folders();
            grouped = copy;
            &grouped
        } else {
            value
        };
        // what a follower adds stays on their computers (see `is_followed`)
        let kept;
        let mut moved = false;
        let value = match self.followed_base(profile)? {
            Some(base) => {
                let mut copy = value.clone();
                moved = keep_added(&mut copy, &base)?;
                kept = copy;
                &kept
            }
            None => value,
        };
        let (mut stored, changed) = set::collapse(value);
        // the file has the name it's shared under; the person's own goes
        // in the personal layer (see `Naming`)
        if let Some(shared) = &value.naming.shared {
            stored.name = shared.clone();
        }
        let optional = personal::opt_ins(value);
        personal::clear_opt_ins(&mut stored);
        // the personal layer's, and sets included personally, are kept with it
        let personal: Vec<Include>;
        (personal, stored.includes) = std::mem::take(&mut stored.includes)
            .into_iter()
            .partition(|i| i.personal || i.set == profile.uuid);
        stored.schema = stored.saved_schema();
        let mut personal_mods = None;
        for (id, mods) in changed {
            if id == profile.uuid {
                personal_mods = Some(mods);
                continue;
            }
            let mut found = self.load_set(id)?.ok_or_else(|| {
                Error::invalid(tr!(
                    "set-gone",
                    id = id.to_string(),
                    profile = value.label()
                ))
            })?;
            found.mods = mods;
            self.save_set(&found)?;
            for other in self.profiles_including(id)? {
                if other != *profile {
                    self.profile_changed(&other, false);
                }
            }
        }
        let before = self.stored_includes(profile)?;
        let mut saved = self
            .load_personal(profile)?
            .unwrap_or_else(|| Personal::new(&value.game));
        if !personal.iter().any(|i| i.set == profile.uuid) {
            saved.mods = Vec::new();
            saved.config = Default::default();
        }
        if let Some(mods) = personal_mods {
            saved.mods = mods;
        }
        saved.set_includes(profile.uuid, personal.clone());
        saved.optional = optional;
        (saved.name, saved.kept_name) = match value.name != stored.name {
            true => (Some(value.name.clone()), value.naming.kept.clone()),
            false => (None, None),
        };
        // removed if there's nothing in it
        self.save_personal(profile, &saved)?;
        fsutil::write_toml(&self.profile_file(profile), &stored)?;
        self.profile_changed(profile, false);
        // a set no longer shared is a folder again (see `settle_set`)
        for id in before {
            if stored.include(id).is_none() && !personal.iter().any(|i| i.set == id) {
                self.settle_set(id)?;
            }
        }
        self.forget_gone_folders(profile, &stored)?;
        if moved {
            self.split_lock_again(profile)?;
        }
        Ok(())
    }

    /// Saves the profile's lockfile. What only its personal layer needs
    /// goes in a lockfile of its own (see [`personal::split_lock`]), so the lockfile
    /// is what's synced.
    pub(super) fn save_lock(&self, profile: &ProfileRef, lock: &Lockfile) -> Result<()> {
        let loaded = self.load_profile(profile)?;
        let (shared, mine) = match loaded.has_personal() {
            true => personal::split_lock(&loaded, lock.clone()),
            false => (lock.clone(), Vec::new()),
        };
        let mine = Lockfile {
            mods: mine,
            ..shared.clone()
        };
        fsutil::write_toml(&self.lock_file(profile), &shared)?;
        self.save_personal_lock(profile, &mine)?;
        self.profile_changed(profile, false);
        Ok(())
    }

    pub(super) fn profile_dir(&self, profile: &ProfileRef) -> PathBuf {
        self.paths.profiles().join(profile.uuid.to_string())
    }

    pub(super) fn profile_file(&self, profile: &ProfileRef) -> PathBuf {
        self.profile_dir(profile).join("profile.toml")
    }

    pub(super) fn lock_file(&self, profile: &ProfileRef) -> PathBuf {
        self.profile_dir(profile).join("profile.lock")
    }

    /// Where what only this machine knows about the profile is kept.
    pub(super) fn profile_state_dir(&self, profile: &ProfileRef) -> PathBuf {
        self.paths.profile_state().join(profile.uuid.to_string())
    }

    /// The profile's mods and lockfile as they were at its last deploy, for
    /// [`Patchwork::revert`].
    pub(super) fn deployed_file(&self, profile: &ProfileRef) -> PathBuf {
        self.profile_state_dir(profile).join("deployed.toml")
    }
}

/// The first of `name` numbered from 2 ("Name 2") that isn't `taken`,
/// shortened to fit if need be.
pub(super) fn numbered_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    (2..)
        .map(|n| {
            let suffix = format!(" {n}");
            let room = crate::profile::MAX_NAME - suffix.chars().count();
            let base: String = name.chars().take(room).collect();
            format!("{}{suffix}", base.trim_end())
        })
        .find(|name| !taken(name))
        .expect("there's always a free name")
}
