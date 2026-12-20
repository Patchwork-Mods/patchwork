//! The mods a profile's jars say they need that aren't in it
//! (`minecraft.needs`): what a Fabric mod's `fabric.mod.json` lists under
//! `depends`, a Quilt mod's `quilt.mod.json` under `depends`, and a Forge
//! or NeoForge mod's `mods.toml` as dependencies of type `required`.
//! Sources only know what authors told them, and some leave out a library
//! the jar needs: the mod loader won't start the game without it. Each is
//! a problem that names the missing mod's id, so core offers to find it
//! and add it.
//!
//! Only what the profile's mod loader reads counts (a jar for both Fabric
//! and NeoForge says what each needs), and only if the profile says which
//! loader it's for. What the user has said a mod doesn't need
//! ([`CheckContext::not_needed`]) isn't pointed out for it: [`BUILT_IN`]
//! can't name everything that's there some other way.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use patchwork_core::check::{Check, CheckContext, Problem};
use patchwork_core::deploy::InstalledMod;
use patchwork_core::i18n::and_list_more;

use crate::clashes::{Jar, Jars, Loader, Meta};

/// The `minecraft.needs` check.
#[derive(Default)]
pub struct Needs {
    jars: Arc<Jars>,
}

impl Needs {
    /// The check, reading jars through `jars`.
    pub(crate) fn new(jars: Arc<Jars>) -> Self {
        Self { jars }
    }
}

/// Ids that aren't mods in the profile: the game, Java, the mod loaders
/// themselves, and libraries they come with.
const BUILT_IN: &[&str] = &[
    "minecraft",
    "java",
    "fabricloader",
    "fabric-loader",
    "quilt_loader",
    "forge",
    "neoforge",
    "fml",
    "javafml",
    "lowcodefml",
    "mixinextras",
];

impl Check for Needs {
    fn check(&self, ctx: &CheckContext<'_>, mods: &[InstalledMod]) -> Vec<Problem> {
        let Some(loader) = ctx.env().and_then(|env| env.get("loader")) else {
            return Vec::new();
        };
        let all: Vec<(&InstalledMod, Vec<Arc<Jar>>)> =
            mods.iter().map(|m| (m, self.jars.of(m))).collect();
        // what's there: every id any of them goes by, whichever loader
        // it's for, so nothing's said that might not be so
        let mut there: HashSet<&str> = BUILT_IN.iter().copied().collect();
        for jar in all.iter().flat_map(|(_, jars)| jars) {
            there.extend(jar.metas.iter().flat_map(|m| &m.ids).map(String::as_str));
            there.extend(jar.bundled.iter().map(String::as_str));
        }
        // the missing ones, with the mods that need each
        let mut missing: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (m, jars) in &all {
            for jar in jars {
                for id in read_by(loader, &jar.metas).flat_map(|meta| &meta.needs) {
                    if there.contains(id.as_str()) || ctx.not_needed(m, id) {
                        continue;
                    }
                    let by = missing.entry(id).or_default();
                    if !by.contains(&m.name.as_str()) {
                        by.push(&m.name);
                    }
                }
            }
        }
        missing
            .into_iter()
            .map(|(id, by)| {
                let message = tr!(
                    "needs-missing",
                    mods = and_list_more(&by, 3),
                    count = by.len(),
                    id = id
                );
                by.iter()
                    .fold(Problem::error(message), |p, name| p.about_mod(*name))
                    .needing(id)
            })
            .collect()
    }

    /// What each mod's jars say it goes by, for whichever loader: its
    /// `modId`s and what they provide, not the jars they carry, which may
    /// be another project's.
    fn ids(&self, mods: &[InstalledMod]) -> Vec<(usize, Vec<String>)> {
        mods.iter()
            .enumerate()
            .filter_map(|(i, m)| {
                let mut ids: Vec<String> = Vec::new();
                for jar in self.jars.of(m) {
                    for id in jar.metas.iter().flat_map(|meta| &meta.ids) {
                        if !BUILT_IN.contains(&id.as_str()) && !ids.contains(id) {
                            ids.push(id.clone());
                        }
                    }
                }
                (!ids.is_empty()).then_some((i, ids))
            })
            .collect()
    }
}

/// Which of a jar's `metas` mod loader `loader` (as the profile picks it)
/// reads: Quilt reads a Fabric mod's when there's no Quilt one, and
/// NeoForge a Forge one's when there's no NeoForge one. None for a loader
/// it doesn't know, or none at all.
fn read_by<'a>(loader: &str, metas: &'a [Meta]) -> impl Iterator<Item = &'a Meta> {
    let has = |l: Loader| metas.iter().any(|m| m.loader == l);
    let wanted = match loader {
        "fabric" => Some(Loader::Fabric),
        "quilt" if has(Loader::Quilt) => Some(Loader::Quilt),
        "quilt" => Some(Loader::Fabric),
        "forge" => Some(Loader::Forge),
        "neoforge" if has(Loader::NeoForge) => Some(Loader::NeoForge),
        "neoforge" => Some(Loader::Forge),
        _ => None,
    };
    metas.iter().filter(move |m| Some(m.loader) == wanted)
}

#[cfg(test)]
mod tests;
