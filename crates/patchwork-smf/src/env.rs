//! What mods' conditions are decided by: the other mods being deployed and
//! the game. SMF 2's (see [`crate::condition`]) only see the load order;
//! SMF 3's (see [`crate::condition3`]) see each mod's version and options
//! too, and which platform the game's for.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::Path;

use patchwork_core::deploy::InstalledMod;
use semver::Version;
use serde_json::{Map, Value};

use crate::manifest::{Manifest, Options};
use crate::options;
use crate::version::{parse_version, refers_to};

/// The store the game's from, as SMF 3's conditions ask with
/// `game.platform`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Steam,
    Epic,
    /// One patchwork can't tell, or a game that isn't set up.
    Unknown,
}

impl Platform {
    /// The platform the game in `root` is from, by the store's DLL beside
    /// its executable.
    pub fn of(root: &Path) -> Self {
        let retail = root.join("Retail");
        if retail.join("steam_api64.dll").is_file() {
            Platform::Steam
        } else if retail.join("EOSSDK-Win64-Shipping.dll").is_file() {
            Platform::Epic
        } else {
            Platform::Unknown
        }
    }

    /// Its name, as in SMF 3's game names (`h3-steam`).
    pub fn name(self) -> Option<&'static str> {
        match self {
            Platform::Steam => Some("steam"),
            Platform::Epic => Some("epic"),
            Platform::Unknown => None,
        }
    }
}

/// A mod being deployed, as other mods' conditions see it.
#[derive(Debug, Clone, Default)]
pub struct ModState {
    pub version: Option<Version>,
    /// Its options' settings, by id, as SMF 3 keeps them in its config
    /// (SMF 3 mods only; see [`crate::manifest3::Options3::stored_values`]).
    pub values: Map<String, Value>,
}

#[derive(Debug, Clone)]
pub struct Env {
    /// What SMF 2's `config.loadOrder` would have: the mods' manifest ids,
    /// or the names of mods without one.
    pub load_order: HashSet<String>,
    /// The mods with manifests, by manifest id.
    pub mods: BTreeMap<String, ModState>,
    /// Their ids in the order they're deployed, as SMF 3's
    /// `config.deploy_order`.
    pub order: Vec<String>,
    pub platform: Platform,
}

impl Default for Env {
    fn default() -> Self {
        Self {
            load_order: HashSet::new(),
            mods: BTreeMap::new(),
            order: Vec::new(),
            platform: Platform::Unknown,
        }
    }
}

impl Env {
    /// The environment `mods` are deployed in, to the game in `root`.
    ///
    /// Other mods' options are as they're set, or their defaults, without
    /// working out their own conditions (which could depend on this mod's
    /// in turn).
    pub fn of(mods: &[InstalledMod], root: Option<&Path>) -> Self {
        let mut env = Env {
            platform: root.map_or(Platform::Unknown, Platform::of),
            ..Env::default()
        };
        for m in mods {
            let manifests = options::manifests(m);
            if manifests.is_empty() {
                env.load_order.insert(m.name.clone());
            }
            for file in manifests {
                // One that can't be read fails when it's deployed.
                let Some(manifest) = fs::read_to_string(&file.src)
                    .ok()
                    .and_then(|text| Manifest::parse(&text).ok())
                else {
                    continue;
                };
                env.load_order.insert(manifest.id.clone());
                let values = match &manifest.options {
                    Options::V2(_) => Map::new(),
                    Options::V3(options) => {
                        let saved = options::picked(m).ok().flatten().map(|s| s.values());
                        options.stored_values(&options.settings(saved.as_ref()).0)
                    }
                };
                let state = ModState {
                    version: manifest.version.as_deref().and_then(parse_version),
                    values,
                };
                env.order.push(manifest.id.clone());
                env.mods.insert(manifest.id, state);
            }
        }
        env
    }

    /// The mod `reference` (`Id@range`) is to, if it's being deployed.
    pub fn find(&self, reference: &str) -> Option<(&str, &ModState)> {
        let (id, _) = crate::version::split_ref(reference);
        let (id, state) = self.mods.get_key_value(id)?;
        refers_to(reference, id, state.version.as_ref()).then_some((id.as_str(), state))
    }
}
