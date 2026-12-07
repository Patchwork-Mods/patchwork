//! Copying mods from one profile into another of the same game, as they
//! are: pinned versions, options, edits, priorities and the folders
//! they're in come along.

use std::collections::HashSet;

use serde::Serialize;

use super::Patchwork;
use super::sets::folder_name;
use crate::lock::mod_key;
use crate::profile::{Folder, ProfileRef, no_such_mod};
use crate::set::unused_name;
use crate::{Error, Result, tr};

/// What [`Patchwork::copy_mods`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Copied {
    /// The mods copied in, by the names they have there, in the order
    /// they were asked for.
    pub added: Vec<String>,
    /// The mods (by their names in `from`) left out because the profile
    /// has them already.
    pub already: Vec<String>,
}

impl Patchwork {
    /// Copies the mods `names` from the profile `from` to the end of
    /// `to`, as they are in `from`, leaving `from` as it is. Each keeps
    /// its folder: one of `to`'s own with the same name, or a new one of
    /// that name. A mod from a shared folder or the personal layer becomes
    /// `to`'s own; one whose name `to` uses already gets `from`'s name
    /// after it. Mods `to` has already are left out.
    pub fn copy_mods(
        &self,
        from: &ProfileRef,
        names: &[String],
        to: &ProfileRef,
    ) -> Result<Copied> {
        let source = self.load_profile(from)?;
        let mut loaded = self.load_profile(to)?;
        if source.game != loaded.game {
            return Err(Error::invalid(tr!(
                "profile-other-game",
                profile = source.label(),
                theirs = source.game.as_str(),
                game = loaded.game.as_str()
            )));
        }
        let mut picked = Vec::new();
        for name in names {
            let m = source
                .find(name)
                .ok_or_else(|| no_such_mod(&source.label(), name))?;
            picked.push(m.clone());
        }
        let mut keys: HashSet<String> = loaded
            .mods
            .iter()
            .map(|m| mod_key(&m.source, &m.id))
            .collect();
        let mut taken: HashSet<String> = loaded.mods.iter().map(|m| m.name.clone()).collect();
        let mut copied = Copied::default();
        for mut m in picked {
            if !keys.insert(mod_key(&m.source, &m.id)) {
                copied.already.push(m.name);
                continue;
            }
            let folder = source
                .folder_of(&m)
                .filter(|f| f.id != source.id)
                .map(|f| f.name.clone());
            m.folder = folder.map(|name| {
                let own = loaded
                    .folders
                    .iter()
                    .find(|f| f.name.eq_ignore_ascii_case(&name));
                match own {
                    Some(f) => f.id,
                    None => {
                        let f = Folder::new(&folder_name(&loaded, &name));
                        let id = f.id;
                        loaded.folders.push(f);
                        id
                    }
                }
            });
            if taken.contains(&m.name) {
                m.name = unused_name(&format!("{} ({})", m.name, source.name), &taken);
            }
            taken.insert(m.name.clone());
            copied.added.push(m.name.clone());
            loaded.mods.push(m);
        }
        if !copied.added.is_empty() {
            self.save_profile(to, &loaded)?;
        }
        Ok(copied)
    }
}
