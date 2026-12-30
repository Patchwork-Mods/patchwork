//! CurseForge's modpack format, which its app and Prism Launcher read: a
//! zip holding `manifest.json`, which lists the pack's mods by CurseForge
//! project and file id and says which Minecraft and mod loader it's for,
//! alongside a folder of files copied into the instance as they are
//! (`overrides/`, unless the manifest names another).
//!
//! On import, the mods become CurseForge mods pinned to the file the pack
//! has (which the source words as the file's name), off if the pack says
//! they aren't required. The overrides become local mods and starting
//! files, as a Modrinth modpack's do. Only imports.
use std::collections::BTreeMap;
use std::io::Cursor;

use async_trait::async_trait;
use patchwork_core::Result;
use patchwork_core::game::{EnvDefs, GameDef};
use patchwork_core::profile::ProfileMod;
use patchwork_core::share::{FormatContext, ProfileFormat, SharedProfile};
use patchwork_core::source::ModSpec;
use serde::Deserialize;

use crate::mrpack::{self, LOADER, LOADER_VERSION, name_mods, new_mod};
use crate::read_zip_entry;

const ID: &str = "curseforge";
const MANIFEST: &str = "manifest.json";
/// What `manifestType` says in a Minecraft modpack's manifest.
const MINECRAFT_PACK: &str = "minecraftModpack";
/// The source whose mods these are.
const CURSEFORGE: &str = "curseforge";
/// Where the files copied in as they are go, if the manifest doesn't say.
const OVERRIDES: &str = "overrides";
/// The loaders a pack can need, by the names its manifest gives them before
/// their version (`neoforge-21.1.172`), which are the `loader` they are.
const LOADERS: &[&str] = &["forge", "neoforge", "fabric", "quilt"];

fn error(message: impl Into<String>) -> patchwork_core::Error {
    crate::error(ID, message)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    #[serde(default)]
    manifest_type: String,
    minecraft: Minecraft,
    #[serde(default)]
    name: String,
    #[serde(default)]
    files: Vec<PackFile>,
    #[serde(default)]
    overrides: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Minecraft {
    version: String,
    #[serde(default)]
    mod_loaders: Vec<ModLoader>,
}

#[derive(Debug, Deserialize)]
struct ModLoader {
    /// The loader and its version, like `neoforge-21.1.172`.
    id: String,
    #[serde(default)]
    primary: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PackFile {
    #[serde(rename = "projectID")]
    project_id: u64,
    #[serde(rename = "fileID")]
    file_id: u64,
    #[serde(default = "yes")]
    required: bool,
}

fn yes() -> bool {
    true
}

/// The manifest in `input`, if it's a zip with a Minecraft modpack's.
fn manifest(input: &[u8]) -> Option<Manifest> {
    let text = crate::zip_entry(input, MANIFEST)?;
    serde_json::from_str::<Manifest>(&text)
        .ok()
        .filter(|m| m.manifest_type == MINECRAFT_PACK)
}

/// A CurseForge modpack.
pub struct CurseForgePack;

#[async_trait]
impl ProfileFormat for CurseForgePack {
    fn id(&self) -> &str {
        ID
    }

    fn description(&self) -> String {
        tr!("cfpack-description")
    }

    fn extension(&self) -> Option<&str> {
        Some("zip")
    }

    fn supports(&self, game: &GameDef) -> bool {
        game.sources.contains_key(CURSEFORGE)
            && game.env.get(EnvDefs::VERSION).is_some()
            && game.env.get(LOADER).is_some()
    }

    fn exports(&self) -> bool {
        false
    }

    fn needs_instance(&self) -> bool {
        true
    }

    fn detect(&self, input: &[u8]) -> bool {
        manifest(input).is_some()
    }

    fn name(&self, input: &[u8]) -> Option<String> {
        manifest(input).map(|m| m.name).filter(|n| !n.is_empty())
    }

    async fn export(&self, _ctx: &FormatContext<'_>, _shared: &SharedProfile) -> Result<Vec<u8>> {
        Err(error(tr!("cfpack-no-export")))
    }

    async fn import(&self, ctx: &FormatContext<'_>, input: &[u8]) -> Result<SharedProfile> {
        let mut zip = zip::ZipArchive::new(Cursor::new(input)).map_err(|e| error(e.to_string()))?;
        let text = read_zip_entry(&mut zip, MANIFEST)
            .map_err(error)?
            .ok_or_else(|| error(tr!("cfpack-not-a-pack", file = MANIFEST)))?;
        let manifest: Manifest =
            serde_json::from_str(&text).map_err(|e| error(format!("{MANIFEST}: {e}")))?;
        if manifest.manifest_type != MINECRAFT_PACK {
            return Err(error(tr!("cfpack-not-a-pack", file = MANIFEST)));
        }
        if ctx.source(CURSEFORGE)?.is_none() {
            return Err(error(tr!("cfpack-no-source")));
        }
        let env = pack_env(&manifest.minecraft)?;

        let prefix = format!(
            "{}/",
            manifest
                .overrides
                .as_deref()
                .map(|o| o.trim_matches('/'))
                .filter(|o| !o.is_empty())
                .unwrap_or(OVERRIDES)
        );
        let overrides = mrpack::overrides(ctx, &mut zip, &[&prefix], |_| false)?;

        let mut specs = Vec::new();
        let mut optional = Vec::new();
        for file in &manifest.files {
            let id = file.project_id.to_string();
            if specs.iter().any(|(s, _): &(ModSpec, _)| s.id == id) {
                continue;
            }
            if !file.required {
                optional.push(id.clone());
            }
            specs.push((
                ModSpec {
                    source: CURSEFORGE.to_owned(),
                    id: id.clone(),
                    version: Some(file.file_id.to_string()),
                },
                id,
            ));
        }

        let mut bundled = BTreeMap::new();
        let mut mods: Vec<ProfileMod> = name_mods(ctx, specs)
            .await
            .into_iter()
            .map(|(spec, name)| {
                let enabled = !optional.contains(&spec.id);
                ProfileMod {
                    enabled,
                    ..new_mod(None, name, spec)
                }
            })
            .collect();
        for (m, hash, files) in overrides.mods {
            mods.push(m);
            bundled.insert(hash, files);
        }
        Ok(SharedProfile {
            name: Some(manifest.name).filter(|n| !n.is_empty()),
            mods,
            env: Some(env),
            bundled,
            starting_files: overrides.starting_files,
            ..Default::default()
        })
    }
}

/// What the profile picks for the Minecraft and mod loader the pack says
/// it needs: its primary loader (or its only one), or `vanilla` if none.
fn pack_env(minecraft: &Minecraft) -> Result<BTreeMap<String, String>> {
    let mut env = BTreeMap::new();
    if minecraft.version.trim().is_empty() {
        return Err(error(tr!("cfpack-no-minecraft", file = MANIFEST)));
    }
    env.insert(EnvDefs::VERSION.to_owned(), minecraft.version.clone());
    let loader = minecraft
        .mod_loaders
        .iter()
        .find(|l| l.primary)
        .or(minecraft.mod_loaders.first());
    match loader {
        None => {
            env.insert(LOADER.to_owned(), "vanilla".to_owned());
        }
        Some(l) => {
            let (name, version) = split_loader(&l.id)
                .ok_or_else(|| error(tr!("cfpack-unknown-loader", loader = l.id.as_str())))?;
            env.insert(LOADER.to_owned(), name.to_owned());
            if !version.is_empty() {
                env.insert(LOADER_VERSION.to_owned(), version.to_owned());
            }
        }
    }
    Ok(env)
}

/// `("neoforge", "21.1.172")` from `neoforge-21.1.172`.
fn split_loader(id: &str) -> Option<(&str, &str)> {
    let (name, version) = id.split_once('-').unwrap_or((id, ""));
    let name = LOADERS.iter().find(|l| l.eq_ignore_ascii_case(name))?;
    Some((name, version))
}

#[cfg(test)]
mod tests;
