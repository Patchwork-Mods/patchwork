//! Instances exported from Prism Launcher (or MultiMC, which it's a fork
//! of): a zip of the instance's folder, sometimes inside a folder of its
//! own, holding `mmc-pack.json` (the Minecraft and mod loader it's for),
//! `instance.cfg` (its name, among the launcher's settings) and the game's
//! folder, `minecraft/` (`.minecraft/` in older ones).
//!
//! Mods, resource packs and shader packs Prism downloaded have a
//! packwiz-style `.index/<name>.pw.toml` beside them saying where they're
//! from; those become mods from their sources, pinned to the version the
//! instance has. CurseForge's say only the project and file ids, and become
//! CurseForge mods if the game has that source (its file's id is the
//! version, which the source words as the file's name). Other files in `mods/`, `resourcepacks/` and
//! `shaderpacks/` become local mods, and the rest of the game's folder (its
//! settings and such, but not what the game writes as it runs, like logs)
//! become the profile's starting files, as a modpack's overrides do. Only
//! imports: Prism reads Modrinth modpacks, which profiles export as.
use std::collections::{BTreeMap, BTreeSet};
use std::io::Cursor;

use async_trait::async_trait;
use patchwork_core::Result;
use patchwork_core::game::{EnvDefs, GameDef};
use patchwork_core::profile::ProfileMod;
use patchwork_core::share::{Bundled, FormatContext, ProfileFormat, SharedProfile};
use patchwork_core::source::{ArtifactFormat, ModSpec};
use patchwork_core::store;
use serde::Deserialize;

use crate::mrpack::{
    self, LOADER, LOADER_VERSION, LOCAL, MODRINTH, file_name, link_spec, name_mods, new_mod,
    same_mod, unpack,
};
use crate::read_zip_entry;

const ID: &str = "prism";
const PACK: &str = "mmc-pack.json";
const CONFIG: &str = "instance.cfg";
/// Where the game's folder is in the instance's, newest first.
const GAME_DIRS: &[&str] = &["minecraft/", ".minecraft/"];
/// The folders in the game's whose files Prism keeps an index of, and the
/// kind of mod that a file in them is.
const FOLDERS: &[(&str, &str)] = &[
    ("mods", "mod"),
    ("resourcepacks", "resourcepack"),
    ("shaderpacks", "shader"),
];
/// The folder of mod files that aren't from anywhere patchwork knows
/// become local mods.
const MODS: &str = "mods/";
/// Where Prism keeps each folder's index, in it.
const INDEX: &str = ".index/";
/// What a disabled file's name ends with.
const DISABLED: &str = ".disabled";
/// The game's components in `mmc-pack.json`, and the loaders they are.
const LOADERS: &[(&str, &str)] = &[
    ("net.fabricmc.fabric-loader", "fabric"),
    ("org.quiltmc.quilt-loader", "quilt"),
    ("net.minecraftforge", "forge"),
    ("net.neoforged", "neoforge"),
];
const MINECRAFT: &str = "net.minecraft";
/// The source of mods whose index has only CurseForge's ids.
const CURSEFORGE: &str = "curseforge";

fn error(message: impl Into<String>) -> patchwork_core::Error {
    crate::error(ID, message)
}

#[derive(Debug, Deserialize)]
struct Pack {
    #[serde(default)]
    components: Vec<Component>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Component {
    uid: String,
    version: Option<String>,
    cached_version: Option<String>,
}

impl Component {
    fn version(&self) -> Option<&str> {
        self.version.as_deref().or(self.cached_version.as_deref())
    }
}

/// A `.pw.toml` in a folder's index.
#[derive(Debug, Deserialize)]
struct Indexed {
    filename: String,
    name: Option<String>,
    #[serde(default)]
    download: Download,
    #[serde(default)]
    update: Update,
}

#[derive(Debug, Default, Deserialize)]
struct Download {
    url: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct Update {
    modrinth: Option<ModrinthUpdate>,
    curseforge: Option<CurseForgeUpdate>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct ModrinthUpdate {
    mod_id: String,
    version: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct CurseForgeUpdate {
    project_id: u64,
    file_id: u64,
}

/// A Prism Launcher or MultiMC instance.
pub struct Prism;

#[async_trait]
impl ProfileFormat for Prism {
    fn id(&self) -> &str {
        ID
    }

    fn description(&self) -> String {
        tr!("prism-description")
    }

    fn extension(&self) -> Option<&str> {
        Some("zip")
    }

    fn supports(&self, game: &GameDef) -> bool {
        game.env.get(EnvDefs::VERSION).is_some() && game.env.get(LOADER).is_some()
    }

    fn exports(&self) -> bool {
        false
    }

    fn detect(&self, input: &[u8]) -> bool {
        zip::ZipArchive::new(Cursor::new(input)).is_ok_and(|zip| instance_root(&zip).is_some())
    }

    fn name(&self, input: &[u8]) -> Option<String> {
        let mut zip = zip::ZipArchive::new(Cursor::new(input)).ok()?;
        let root = instance_root(&zip)?;
        named(&mut zip, &root).ok().flatten()
    }

    async fn export(&self, _ctx: &FormatContext<'_>, _shared: &SharedProfile) -> Result<Vec<u8>> {
        Err(error(tr!("prism-no-export")))
    }

    async fn import(&self, ctx: &FormatContext<'_>, input: &[u8]) -> Result<SharedProfile> {
        let mut zip = zip::ZipArchive::new(Cursor::new(input)).map_err(|e| error(e.to_string()))?;
        let root = instance_root(&zip).ok_or_else(|| error(tr!("prism-not-an-instance")))?;
        let text = read_zip_entry(&mut zip, &format!("{root}{PACK}"))
            .map_err(error)?
            .ok_or_else(|| error(tr!("prism-not-an-instance")))?;
        let pack: Pack = serde_json::from_str(&text).map_err(|e| error(format!("{PACK}: {e}")))?;
        let env = pack_env(&pack)?;
        let name = named(&mut zip, &root)
            .map_err(error)?
            .unwrap_or_else(|| "Prism instance".to_owned());

        let names: Vec<String> = zip
            .file_names()
            .filter_map(|n| n.ok().map(|n| n.into_owned()))
            .collect();
        let Some(game_dir) = GAME_DIRS
            .iter()
            .map(|dir| format!("{root}{dir}"))
            .find(|dir| names.iter().any(|n| n.starts_with(dir.as_str())))
        else {
            // nothing but the launcher's settings: no mods, but the right
            // game
            return Ok(SharedProfile {
                name: Some(name),
                env: Some(env),
                ..Default::default()
            });
        };
        // the files in the game's folder, by their path in it
        let files: BTreeSet<&str> = names
            .iter()
            .filter_map(|n| n.strip_prefix(game_dir.as_str()))
            .filter(|n| !n.is_empty() && !n.ends_with('/'))
            .collect();

        // what each folder's index says, for the files it has
        let mut specs: Vec<(ModSpec, String)> = Vec::new();
        let mut enabled: Vec<bool> = Vec::new();
        let mut handled: BTreeSet<String> = BTreeSet::new();
        // the names of files taken as they are that the index has
        let mut named: BTreeMap<String, String> = BTreeMap::new();
        for (folder, _) in FOLDERS {
            let index = format!("{folder}/{INDEX}");
            for path in files.iter().filter(|f| f.starts_with(&index)) {
                if !path.ends_with(".pw.toml") {
                    continue;
                }
                let text = read_zip_entry(&mut zip, &format!("{game_dir}{path}"))
                    .map_err(error)?
                    .unwrap_or_default();
                let indexed: Indexed =
                    toml::from_str(&text).map_err(|e| error(format!("{path}: {e}")))?;
                let file = format!("{folder}/{}", indexed.filename);
                let disabled = format!("{file}{DISABLED}");
                let on = !files.contains(disabled.as_str()) || files.contains(file.as_str());
                // CurseForge's have an empty link
                let url = indexed.download.url.filter(|url| !url.is_empty());
                let update = &indexed.update;
                let spec = match (url, &update.modrinth, &update.curseforge) {
                    (Some(url), _, _) => Some(link_spec(ctx, &file, &[url])?),
                    (None, Some(m), _) => Some(ModSpec {
                        source: MODRINTH.to_owned(),
                        id: m.mod_id.clone(),
                        version: m.version.clone(),
                    }),
                    (None, None, Some(c)) if ctx.sources.contains_key(CURSEFORGE) => {
                        Some(ModSpec {
                            source: CURSEFORGE.to_owned(),
                            id: c.project_id.to_string(),
                            version: Some(c.file_id.to_string()),
                        })
                    }
                    _ => None,
                };
                let shown = indexed.name.clone().unwrap_or_else(|| file_name(&file));
                let Some(spec) = spec else {
                    // from somewhere patchwork can't download from (CurseForge,
                    // for a game without that source, or nowhere it says);
                    // its file is taken as it is, if it's here
                    if !files.contains(file.as_str()) && !files.contains(disabled.as_str()) {
                        ctx.warn(tr!("prism-no-file", name = shown.as_str()));
                    }
                    named.insert(indexed.filename, shown);
                    continue;
                };
                handled.insert(file);
                handled.insert(disabled);
                if !specs.iter().any(|(s, _)| same_mod(s, &spec)) {
                    specs.push((spec, shown));
                    enabled.push(on);
                }
            }
        }
        let mut mods: Vec<ProfileMod> = name_mods(ctx, specs)
            .await
            .into_iter()
            .zip(enabled)
            .map(|((spec, name), on)| ProfileMod {
                enabled: on,
                ..new_mod(None, name, spec)
            })
            .collect();

        // the other files in `mods/`, as local mods
        let mut bundled = BTreeMap::new();
        let local: Vec<String> = files
            .iter()
            .filter(|f| {
                f.strip_prefix(MODS).is_some_and(|rest| !rest.contains('/'))
                    && !handled.contains(**f)
            })
            .map(|f| (*f).to_owned())
            .collect();
        for (i, path) in local.iter().enumerate() {
            let file = path.strip_prefix(MODS).expect("filtered");
            let (file, on) = match file.strip_suffix(DISABLED) {
                Some(file) => (file, false),
                None => (file, true),
            };
            let target = ctx.scratch.join("mods").join(i.to_string()).join(file);
            let mut entry = zip
                .by_name(&format!("{game_dir}{path}"))
                .map_err(|e| error(e.to_string()))?;
            unpack(&mut entry, &target)?;
            let hash = store::hash_path(&target, ArtifactFormat::of_path(&target))?;
            if bundled.contains_key(&hash) {
                continue;
            }
            bundled.insert(
                hash,
                Bundled {
                    path: target,
                    name: file.to_owned(),
                    format: None,
                },
            );
            let spec = ModSpec {
                source: LOCAL.to_owned(),
                id: hash.to_string(),
                version: None,
            };
            mods.push(ProfileMod {
                enabled: on,
                ..new_mod(
                    Some("mod"),
                    named.remove(file).unwrap_or_else(|| file_name(file)),
                    spec,
                )
            });
        }

        // and the rest as it is
        let skip = |rest: &str| {
            handled.contains(rest)
                || local.iter().any(|l| l == rest)
                || FOLDERS
                    .iter()
                    .any(|(folder, _)| rest.starts_with(&format!("{folder}/{INDEX}")))
        };
        let overrides = mrpack::overrides(ctx, &mut zip, &[game_dir.as_str()], skip)?;
        for (m, hash, files) in overrides.mods {
            if bundled.contains_key(&hash) {
                continue;
            }
            mods.push(m);
            bundled.insert(hash, files);
        }
        Ok(SharedProfile {
            name: Some(name),
            mods,
            env: Some(env),
            bundled,
            starting_files: overrides.starting_files,
            ..Default::default()
        })
    }
}

/// Where the instance's files are in `zip`: at the top, or in the one
/// folder there.
fn instance_root<R: std::io::Read + std::io::Seek>(zip: &zip::ZipArchive<R>) -> Option<String> {
    zip.file_names().find_map(|name| {
        let name = name.ok()?;
        let root = name.strip_suffix(PACK)?;
        let inner = root.strip_suffix('/').unwrap_or(root);
        (root.is_empty() || (root.ends_with('/') && !inner.contains('/'))).then(|| root.to_owned())
    })
}

/// The instance's name: its `instance.cfg`'s, or else the folder it's in.
fn named(zip: &mut zip::ZipArchive<Cursor<&[u8]>>, root: &str) -> Result<Option<String>, String> {
    Ok(read_zip_entry(zip, &format!("{root}{CONFIG}"))?
        .and_then(|cfg| instance_name(&cfg))
        .or_else(|| {
            root.strip_suffix('/')
                .filter(|r| !r.is_empty())
                .map(str::to_owned)
        }))
}

/// The instance's name, from its `instance.cfg`.
fn instance_name(cfg: &str) -> Option<String> {
    cfg.lines()
        .find_map(|line| line.trim().strip_prefix("name="))
        .map(|name| name.trim().trim_matches('"').to_owned())
        .filter(|name| !name.is_empty())
}

/// What the profile picks for the Minecraft and mod loader the instance
/// has: `vanilla` if it has no loader.
fn pack_env(pack: &Pack) -> Result<BTreeMap<String, String>> {
    let mut env = BTreeMap::new();
    let minecraft = pack
        .components
        .iter()
        .find(|c| c.uid == MINECRAFT)
        .and_then(Component::version)
        .ok_or_else(|| error(tr!("prism-no-minecraft", file = PACK)))?;
    env.insert(EnvDefs::VERSION.to_owned(), minecraft.to_owned());
    let mut loaders = pack.components.iter().filter_map(|c| {
        let (_, loader) = LOADERS.iter().find(|(uid, _)| *uid == c.uid)?;
        Some((*loader, c.version()))
    });
    match (loaders.next(), loaders.next()) {
        (Some((loader, version)), None) => {
            env.insert(LOADER.to_owned(), loader.to_owned());
            if let Some(version) = version {
                env.insert(LOADER_VERSION.to_owned(), version.to_owned());
            }
        }
        (None, _) => {
            env.insert(LOADER.to_owned(), "vanilla".to_owned());
        }
        (Some((a, _)), Some((b, _))) => {
            return Err(error(tr!("prism-two-loaders", first = a, second = b)));
        }
    }
    Ok(env)
}

#[cfg(test)]
mod tests;
