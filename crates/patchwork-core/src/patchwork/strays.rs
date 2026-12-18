//! Mods in a game's mod folders that patchwork didn't put there (see
//! [`crate::deploy::strays`]): copied in by hand, or left by another mod
//! manager. The game loads them with the profile's, so deploying points
//! them out, and offers to set them aside (moved into the backups, from
//! where they can be put back by hand) or keep them, which it remembers
//! for that game's folder (or instance).

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use super::Patchwork;
use crate::deploy::{self, DeployContext, DeployTarget, Dest, Roots};
use crate::error::IoContext;
use crate::fix::{Blocker, Fix};
use crate::fsutil;
use crate::i18n::and_list_more;
use crate::profile::ProfileRef;
use crate::{Error, Result, tr};

impl Patchwork {
    /// What's in `target`'s mod folders besides `ours` and what the user
    /// said to keep.
    pub(super) fn strays_in<'a>(
        &self,
        target: &DeployTarget,
        roots: &Roots,
        ours: impl IntoIterator<Item = &'a Dest>,
    ) -> Result<Vec<Dest>> {
        let registry = self.registry();
        let game = &registry.game(target.game())?.value;
        let deployer = self.deployer(&game.deployer.kind)?;
        let (config, _, _) = self.deploy_config(game)?;
        let ctx = DeployContext {
            game,
            config: &config,
            registry: &registry,
        };
        let folders = deployer.mod_folders(&ctx)?;
        if folders.folders.is_empty() {
            return Ok(Vec::new());
        }
        let kept = self.kept_strays(target)?;
        let mut found = deploy::strays(roots, &folders, ours)?;
        found.retain(|d| !kept.contains(&d.to_string()));
        Ok(found)
    }

    /// What's in the mod folders `profile` deploys to that patchwork
    /// didn't put there, and the user hasn't said to keep. Only for the
    /// profile that's deployed there: until then, deploying it says.
    pub fn stray_mods(&self, profile: &ProfileRef) -> Result<Vec<Dest>> {
        let loaded = self.load_profile(profile)?;
        let target = self.deploy_target(&loaded)?;
        let state = self.deploy_state(&target)?;
        if state.profile.as_deref() != Some(profile.to_string().as_str()) {
            return Ok(Vec::new());
        }
        self.strays_in(&target, &state.roots(), state.files.keys())
    }

    /// The error deploying stops with when `strays` are in the way.
    pub(super) fn strays_blocker(&self, game: &str, strays: &[Dest]) -> Result<Error> {
        let name = self.registry().game(game)?.value.name.clone();
        let names = stray_names(strays);
        let folders = stray_folders(strays);
        let message = tr!(
            "strays",
            count = strays.len(),
            names = and_list_more(&names, 3),
            game = name.as_str()
        );
        let blocker = Blocker::with_fixes(
            tr!("strays-title", count = strays.len(), game = name.as_str()),
            tr!(
                "strays-detail",
                count = strays.len(),
                names = and_list_more(&names, 5),
                folders = crate::i18n::and_list(&folders),
                game = name.as_str()
            ),
            strays_fixes(strays),
        );
        Ok(Error::blocked_by(message, blocker))
    }

    /// Moves `paths` (as [`Dest`]s are written) out of the folders
    /// `profile` deploys to, into a new folder in the backups, which it
    /// returns. Not while the game's running there.
    pub fn set_aside_strays(&self, profile: &ProfileRef, paths: &[String]) -> Result<PathBuf> {
        let loaded = self.load_profile(profile)?;
        let target = self.deploy_target(&loaded)?;
        self.not_while_running(&target)?;
        let roots = self
            .target_roots(&target)?
            .ok_or_else(|| Error::invalid(tr!("strays-not-set-up")))?;
        let stamp = jiff::Zoned::now().strftime("%Y-%m-%d %H%M%S").to_string();
        let dir = self
            .paths
            .backups()
            .join("set-aside")
            .join(target.key())
            .join(stamp);
        for path in paths {
            let dest: Dest = path.parse().map_err(Error::Invalid)?;
            let from = roots.path(&dest)?;
            if from.symlink_metadata().is_err() {
                continue;
            }
            let to = dest.path.under(&dir.join(dest.root.as_str()));
            if let Some(parent) = to.parent() {
                fs::create_dir_all(parent).at(parent)?;
            }
            move_any(&from, &to)?;
        }
        Ok(dir)
    }

    /// Stops pointing out `paths` (as [`Dest`]s are written) in the folders
    /// `profile` deploys to.
    pub fn keep_strays(&self, profile: &ProfileRef, paths: &[String]) -> Result<()> {
        let target = self.deploy_target(&self.load_profile(profile)?)?;
        let mut kept = self.kept_strays(&target)?;
        kept.extend(paths.iter().cloned());
        fsutil::write_json(&self.kept_strays_file(&target), &kept)
    }

    fn kept_strays(&self, target: &DeployTarget) -> Result<BTreeSet<String>> {
        Ok(fsutil::read_json(&self.kept_strays_file(target))?.unwrap_or_default())
    }

    fn kept_strays_file(&self, target: &DeployTarget) -> PathBuf {
        self.paths
            .kept_strays()
            .join(format!("{}.json", target.key()))
    }
}

/// The fixes for `strays`: set them aside, or keep them.
pub(crate) fn strays_fixes(strays: &[Dest]) -> Vec<Fix> {
    let paths: Vec<String> = strays.iter().map(Dest::to_string).collect();
    let names = stray_names(strays);
    vec![
        Fix::SetAsideStrays {
            paths: paths.clone(),
            names: names.clone(),
        },
        Fix::KeepStrays { paths, names },
    ]
}

/// What `strays` are called: their file or folder names.
pub(crate) fn stray_names(strays: &[Dest]) -> Vec<String> {
    strays
        .iter()
        .map(|d| d.path.file_name().to_owned())
        .collect()
}

/// The folders `strays` are in, each once.
pub(crate) fn stray_folders(strays: &[Dest]) -> Vec<String> {
    let folders: BTreeSet<String> = strays
        .iter()
        .filter_map(|d| d.parent())
        .map(|d| d.to_string())
        .collect();
    folders.into_iter().collect()
}

/// Moves a file or folder, copying it where it can't be renamed (onto
/// another filesystem, most likely).
fn move_any(from: &Path, to: &Path) -> Result<()> {
    if fs::rename(from, to).is_ok() {
        return Ok(());
    }
    let meta = from.symlink_metadata().at(from)?;
    if meta.is_dir() {
        fsutil::copy_dir(from, to)?;
        fs::remove_dir_all(from).at(from)?;
    } else {
        fs::copy(from, to).at(from)?;
        fs::remove_file(from).at(from)?;
    }
    Ok(())
}
