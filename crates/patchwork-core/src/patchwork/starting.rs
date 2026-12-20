//! A profile's starting files (see [`crate::starting`]): copying them into
//! its instance, and turning what profiles imported before them had (a
//! local mod of the game's `instance` kind) into them.

use std::fs;
use std::path::Path;

use serde::Serialize;

use super::Patchwork;
use super::local::LOCAL;
use crate::deploy::{DeployTarget, DeployedFile, changed_since_deployed};
use crate::error::IoContext;
use crate::fsutil;
use crate::hash::ContentHash;
use crate::lock::{LockedMod, mod_key};
use crate::profile::{ProfileMod, ProfileRef};
use crate::relpath::RelPath;
use crate::source::{ArtifactFormat, ArtifactLocation};
use crate::starting::{self, Content};
use crate::{Result, tr};

/// The kind of mod profiles imported from a modpack used to have their
/// pack's files in.
pub(super) const INSTANCE_KIND: &str = "instance";

/// A profile's starting files, as [`Patchwork::starting_files`] tells of
/// them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartingFiles {
    pub hash: ContentHash,
    /// How many there are, and their size, if they're here yet (they may
    /// still be on their way from another computer).
    pub files: Option<usize>,
    pub bytes: Option<u64>,
    /// Whether the profile uses an instance of its own here, the only
    /// place they're copied into.
    pub instance: bool,
}

impl Patchwork {
    /// What `profile` has for starting files, if it has any.
    pub fn starting_files(&self, profile: &ProfileRef) -> Result<Option<StartingFiles>> {
        let loaded = self.load_profile(profile)?;
        let Some(hash) = loaded.starting_files else {
            return Ok(None);
        };
        let here = self.store.contains(&hash, ArtifactFormat::Dir);
        let tree = self.store.path(&hash, ArtifactFormat::Dir);
        let files = here
            .then(|| crate::store::list_tree(&tree))
            .transpose()?
            .map(|f| f.len());
        Ok(Some(StartingFiles {
            hash,
            files,
            bytes: here.then(|| super::cleanup::size_of(&tree)),
            instance: self.uses_instance(&loaded)?,
        }))
    }

    /// Sets `profile`'s starting files to the tree `hash` (which has to be
    /// in the store), or with `None` forgets them. What's been copied into
    /// its instance stays.
    pub fn set_starting_files(
        &self,
        profile: &ProfileRef,
        hash: Option<ContentHash>,
    ) -> Result<()> {
        if let Some(hash) = &hash
            && !self.store.contains(hash, ArtifactFormat::Dir)
        {
            return Err(crate::Error::invalid(tr!("starting-files-not-here")));
        }
        let mut loaded = self.load_profile(profile)?;
        loaded.starting_files = hash;
        self.save_profile(profile, &loaded)
    }

    /// Copies `profile`'s starting files into its instance again, where
    /// they're missing (deleted, say). Returns how many it copied.
    pub fn copy_starting_files(&self, profile: &ProfileRef) -> Result<usize> {
        let loaded = self.load_profile(profile)?;
        let Some(hash) = loaded.starting_files else {
            return Ok(0);
        };
        if !self.uses_instance(&loaded)? {
            return Err(crate::Error::invalid(tr!("starting-files-no-instance")));
        }
        if !self.store.contains(&hash, ArtifactFormat::Dir) {
            return Err(crate::Error::invalid(tr!("starting-files-not-here")));
        }
        let root = self.instance_dir(profile);
        fs::create_dir_all(&root).at(&root)?;
        let copied = starting::seed(&self.store.path(&hash, ArtifactFormat::Dir), &root)?;
        starting::mark_seeded(&root, &hash)?;
        Ok(copied)
    }

    /// Gives `root`, `profile`'s instance's folder, its starting files if
    /// it hasn't had these yet (a new instance, or new starting files).
    /// Only what's missing is copied, so nothing of the user's is ever
    /// replaced. Starting files still on their way from another computer
    /// are left for a later deploy.
    pub(super) fn seed_instance(&self, profile: &ProfileRef, root: &Path) -> Result<()> {
        let Some(hash) = self.load_profile(profile)?.starting_files else {
            return Ok(());
        };
        if starting::seeded(root) == Some(hash) || !self.store.contains(&hash, ArtifactFormat::Dir)
        {
            return Ok(());
        }
        starting::seed(&self.store.path(&hash, ArtifactFormat::Dir), root)?;
        starting::mark_seeded(root, &hash)
    }

    /// Turns a profile's local mods of the game's `instance` kind, which
    /// imports of modpacks made before there were starting files, into
    /// what an import makes now: the shader packs, resource packs and mods
    /// in them become mods of their own, and the rest the profile's
    /// starting files. What's in the game's folder stays as it is: the
    /// files patchwork deployed from them are no longer its to put back or
    /// take out, apart from the content's, which its new mods take over.
    /// Profiles that can't be read, or whose mods' files aren't here yet,
    /// are left for another time.
    pub(super) fn migrate_instance_files(&self, profile: &ProfileRef) -> Result<()> {
        let Ok(loaded) = self.load_profile(profile) else {
            return Ok(());
        };
        let old: Vec<ProfileMod> = loaded
            .mods
            .iter()
            .filter(|m| {
                m.source == LOCAL
                    && m.kind.as_deref() == Some(INSTANCE_KIND)
                    && !loaded.is_linked(m)
            })
            .cloned()
            .collect();
        if old.is_empty() {
            return Ok(());
        }
        let Ok(Some(mut lock)) = self.load_lock(profile) else {
            return Ok(());
        };
        let Ok(game) = self.registry().game(&loaded.game).map(|g| g.value.clone()) else {
            return Ok(());
        };
        let mut trees = Vec::new();
        for m in &old {
            let key = mod_key(&m.source, &m.id);
            let Some(locked) = lock.mods.iter().find(|l| l.has_key(&key)) else {
                return Ok(());
            };
            if locked.format != ArtifactFormat::Dir
                || !self.store.contains(&locked.hash, locked.format)
            {
                return Ok(());
            }
            trees.push(self.store.path(&locked.hash, locked.format));
        }

        // The config files deployed from them stop being patchwork's to
        // read back, so what the game changed in them since is read back
        // now; the profile's settings for them then go on applying to them
        // as the game's own files.
        let instance = DeployTarget::Instance {
            game: loaded.game.clone(),
            profile: profile.clone(),
        };
        let targets = [instance, DeployTarget::Game(loaded.game.clone())];
        for target in &targets {
            self.read_back_config(target)?;
        }
        let mut loaded = self.load_profile(profile)?;

        // the starting files there already, then each mod's, later ones
        // winning as they did when deployed
        let scratch = self.paths.data.join("starting.tmp");
        if scratch.exists() {
            fs::remove_dir_all(&scratch).at(&scratch)?;
        }
        let files = scratch.join("files");
        fs::create_dir_all(&files).at(&files)?;
        if let Some(hash) = loaded.starting_files
            && self.store.contains(&hash, ArtifactFormat::Dir)
        {
            copy_tree(&self.store.path(&hash, ArtifactFormat::Dir), &files)?;
        }
        for tree in &trees {
            copy_tree(tree, &files)?;
        }
        let content = starting::split(&game, &files, &scratch.join("content"))?;

        let place = loaded
            .mods
            .iter()
            .position(|m| m.name == old[0].name)
            .unwrap_or(loaded.mods.len());
        let mut added = Vec::new();
        for c in &content {
            self.store.ingest_path(&c.path, c.format)?;
            let id = c.hash.to_string();
            if loaded.mods.iter().any(|m| m.source == LOCAL && m.id == id) {
                continue;
            }
            added.push(ProfileMod {
                kind: Some(c.kind.clone()),
                name: c.name.clone(),
                source: LOCAL.to_owned(),
                id,
                version: None,
                seen: None,
                ignore_updates: false,
                channel: None,
                enabled: c.enabled && old[0].enabled,
                priority: 0,
                game_versions: None,
                ext: Default::default(),
                replaces: Vec::new(),
                ignores: Vec::new(),
                edits: Default::default(),
                folder: old[0].folder,
            });
            if !lock.mods.iter().any(|l| l.hash == c.hash) {
                lock.mods.push(bundled_lock(c));
            }
        }
        let rest = crate::store::list_tree(&files)?;
        loaded.starting_files = match rest.is_empty() {
            true => None,
            false => Some(self.store.ingest_path(&files, ArtifactFormat::Dir)?),
        };
        let mut seen = std::collections::HashSet::new();
        added.retain(|m| seen.insert(m.id.clone()));
        loaded.mods.splice(place..place, added);
        let gone: Vec<String> = old.iter().map(|m| mod_key(&m.source, &m.id)).collect();
        loaded
            .mods
            .retain(|m| !(m.source == LOCAL && gone.contains(&mod_key(&m.source, &m.id))));
        let used: std::collections::HashSet<String> = loaded
            .mods
            .iter()
            .map(|m| mod_key(&m.source, &m.id))
            .collect();
        lock.mods
            .retain(|l| !gone.contains(&l.key()) || used.contains(&l.key()));
        self.save_profile(profile, &loaded)?;
        self.save_lock(profile, &lock)?;

        let names: Vec<&str> = old.iter().map(|m| m.name.as_str()).collect();
        for target in &targets {
            self.let_go_of(profile, target, &names, &content)?;
        }
        // what's in the instance now is where it starts from
        let root = self.instance_dir(profile);
        if let Some(hash) = &loaded.starting_files
            && root.is_dir()
        {
            starting::mark_seeded(&root, hash)?;
        }
        fs::remove_dir_all(&scratch).at(&scratch)
    }

    /// Forgets the files deployed to `target` from the mods called
    /// `names`, leaving them in the game's folder as the user's own, apart
    /// from those in `content`, which mods of their own take over. A file
    /// still as deployed is made a copy of its own (it may be a link into
    /// the store), or, if deploying it moved the user's file aside, that's
    /// put back, as starting files never replace one.
    fn let_go_of(
        &self,
        profile: &ProfileRef,
        target: &DeployTarget,
        names: &[&str],
        content: &[Content],
    ) -> Result<()> {
        let path = self.deploy_state_file(target);
        if !path.exists() {
            return Ok(());
        }
        let mut state = self.deploy_state(target)?;
        if state.profile.as_deref() != Some(profile.to_string().as_str()) {
            return Ok(());
        }
        let roots = state.roots();
        let taken_over = |path: &RelPath| {
            content.iter().any(|c| {
                path.as_str() == c.at.as_str()
                    || path.as_str().starts_with(&format!("{}/", c.at))
                    // a pack that was off, which is still off
                    || path.as_str() == format!("{}{}", c.at, starting::DISABLED)
            })
        };
        let mut dropped: Vec<(std::path::PathBuf, DeployedFile)> = Vec::new();
        state.files.retain(|dst, entry| {
            let ours = names.contains(&entry.mod_name.as_str());
            if !ours || (dst.root.is_game() && taken_over(&dst.path)) {
                return true;
            }
            match roots.path(dst) {
                Ok(file) => {
                    dropped.push((file, entry.clone()));
                    false
                }
                Err(_) => true,
            }
        });
        if dropped.is_empty() {
            return Ok(());
        }
        for (file, entry) in dropped {
            let as_deployed =
                file.symlink_metadata().is_ok() && !changed_since_deployed(&file, &entry);
            match (&entry.backup, as_deployed) {
                (Some(backup), true) if backup.symlink_metadata().is_ok() => {
                    fs::remove_file(&file).at(&file)?;
                    fs::rename(backup, &file).at(backup)?;
                }
                (backup, _) => {
                    if as_deployed {
                        own_copy(&file)?;
                    }
                    if let Some(backup) = backup
                        && backup.symlink_metadata().is_ok()
                    {
                        fs::remove_file(backup).at(backup)?;
                    }
                }
            }
        }
        state.inputs = None;
        state.profile_inputs = None;
        fsutil::write_json(&path, &state)
    }
}

/// A lock for `c`, which came with nothing else to lock it by.
pub(super) fn bundled_lock(c: &Content) -> LockedMod {
    LockedMod {
        name: c.name.clone(),
        source: LOCAL.to_owned(),
        id: c.hash.to_string(),
        requested: None,
        version: None,
        hash: c.hash,
        format: c.format,
        artifact: ArtifactLocation::Local {
            name: c.file_name.clone(),
        },
        dependencies: Vec::new(),
        replaced: Default::default(),
        without: Vec::new(),
        added: Vec::new(),
        requires: Default::default(),
        soft_dependencies: Vec::new(),
        incompatible: Default::default(),
        game_versions: None,
        env: Default::default(),
        kind: None,
    }
}

/// Copies the files of `from` into `to`, replacing what's there.
fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    for (rel, src) in crate::store::list_tree(from)? {
        let target = rel.under(to);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).at(parent)?;
        }
        if target.exists() {
            fs::remove_file(&target).at(&target)?;
        }
        fs::copy(&src, &target).at(&src)?;
    }
    Ok(())
}

/// Makes `file` a writable file of its own, if it's a link (into the
/// store, say) or read-only.
fn own_copy(file: &Path) -> Result<()> {
    let tmp = file.with_extension("patchwork.tmp");
    fs::copy(file, &tmp).at(file)?;
    let mut perms = fs::metadata(&tmp).at(&tmp)?.permissions();
    if perms.readonly() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            perms.set_mode(perms.mode() | 0o200);
        }
        #[cfg(not(unix))]
        #[allow(clippy::permissions_set_readonly_false)]
        perms.set_readonly(false);
        fs::set_permissions(&tmp, perms).at(&tmp)?;
    }
    fs::rename(&tmp, file).at(file)
}
