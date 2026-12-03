//! Modrinth's modpack format (`.mrpack`), which Prism Launcher, the
//! Modrinth App and others also read: a zip holding `modrinth.index.json`,
//! which lists the pack's files with links to download them and says which
//! Minecraft and mod loader it's for, alongside `overrides/` (and
//! `client-overrides/`), files copied into the instance as they are.
//!
//! On import, files on Modrinth's CDN become Modrinth mods pinned to the
//! version the pack has; others become mods from their links. The
//! overrides come along as one local mod of the game's `instance` kind,
//! which goes into the instance as it is.
//!
//! On export, the pack holds what deploying the profile would put in the
//! instance. A mod whose one file goes in as it was downloaded is listed
//! with its link; everything else (local mods, archives that are
//! unpacked, instance files) is copied into `overrides/`. The mod loader's
//! version is the one patchwork sets the instance up with, if the profile
//! doesn't pick one.
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Cursor, Read, Seek, Write};
use std::path::Path;

use async_trait::async_trait;
use futures_util::{StreamExt, stream};
use patchwork_core::Result;
use patchwork_core::event::Event;
use patchwork_core::game::{EnvDefs, GameDef};
use patchwork_core::hash::ContentHash;
use patchwork_core::profile::ProfileMod;
use patchwork_core::relpath::RelPath;
use patchwork_core::share::{Bundled, FormatContext, Placed, ProfileFormat, SharedProfile};
use patchwork_core::source::{ArtifactFormat, ArtifactLocation, ModSpec};
use patchwork_core::store;
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use sha2::Sha512;
use zip::write::SimpleFileOptions;

use crate::{read_zip_entry, zip_contains};

const ID: &str = "mrpack";
const INDEX: &str = "modrinth.index.json";
/// The source whose packs these are.
const MODRINTH: &str = "modrinth";
/// The source that takes any download link.
const FALLBACK: &str = "url";
/// What the profile picks a mod loader with, and its version (see the
/// `minecraft` game definition's `[env]`).
const LOADER: &str = "loader";
const LOADER_VERSION: &str = "loader-version";
/// The loaders a pack can need, by the names packs use, and the
/// `loader` they are.
const LOADERS: &[(&str, &str)] = &[
    ("fabric-loader", "fabric"),
    ("quilt-loader", "quilt"),
    ("forge", "forge"),
    ("neoforge", "neoforge"),
];
/// How many mods' names are looked up at once.
const LOOKUPS: usize = 8;
/// The folders of files copied into the instance as they are, the ones
/// later in the list winning.
const OVERRIDES: &[&str] = &["overrides/", "client-overrides/"];
/// Where exports put the files copied in as they are.
const EXPORT_OVERRIDES: &str = "overrides/";
/// The game's kind of mod (see `GameDef::kinds`) that goes into the
/// instance as it is.
const INSTANCE_KIND: &str = "instance";
/// The local source, which the overrides become a mod of.
const LOCAL: &str = "local";

fn error(message: impl Into<String>) -> patchwork_core::Error {
    crate::error(ID, message)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Index {
    format_version: u32,
    game: String,
    name: String,
    #[serde(default)]
    files: Vec<PackFile>,
    #[serde(default)]
    dependencies: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
struct PackFile {
    /// Where it goes in the instance, like `mods/sodium.jar`.
    path: String,
    #[serde(default)]
    downloads: Vec<String>,
    /// Whether the client and the server need it: `required`, `optional`
    /// or `unsupported`. Left out, both need it.
    #[serde(default)]
    env: Option<FileEnv>,
}

#[derive(Debug, Deserialize)]
struct FileEnv {
    client: String,
}

/// `modrinth.index.json` as exports write it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ExportIndex {
    format_version: u32,
    game: &'static str,
    version_id: String,
    name: String,
    files: Vec<ExportFile>,
    dependencies: BTreeMap<String, String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ExportFile {
    path: String,
    hashes: FileHashes,
    downloads: Vec<String>,
    file_size: u64,
}

#[derive(Debug, Serialize)]
struct FileHashes {
    sha1: String,
    sha512: String,
}

/// A Modrinth modpack (`.mrpack`).
pub struct Mrpack;

#[async_trait]
impl ProfileFormat for Mrpack {
    fn id(&self) -> &str {
        ID
    }

    fn description(&self) -> &str {
        "a Modrinth modpack (.mrpack), for Minecraft"
    }

    fn extension(&self) -> Option<&str> {
        Some(ID)
    }

    fn supports(&self, game: &GameDef) -> bool {
        game.sources.contains_key(MODRINTH)
            && game.env.get(EnvDefs::VERSION).is_some()
            && game.env.get(LOADER).is_some()
    }

    fn needs_instance(&self) -> bool {
        true
    }

    fn detect(&self, input: &[u8]) -> bool {
        zip_contains(input, INDEX)
    }

    async fn export(&self, ctx: &FormatContext<'_>, shared: &SharedProfile) -> Result<Vec<u8>> {
        let lock = shared
            .lock
            .as_ref()
            .ok_or_else(|| error("the profile has to be locked to export it"))?;
        let dependencies = export_dependencies(ctx.game()?, shared)?;
        if shared.config.as_ref().is_some_and(|c| !c.is_empty()) {
            ctx.warn(
                "the settings the profile changes on the Config tab aren't in the pack; \
                 deploy it and copy the instance's config folder in to keep them",
            );
        }

        // the file that ends up at each place in the instance: the last
        // one placed there
        let mut winners: BTreeMap<&RelPath, &Placed> = BTreeMap::new();
        for p in &shared.placed {
            if p.dst.root.is_game() {
                winners.insert(&p.dst.path, p);
            } else {
                ctx.warn(format!(
                    "left out {}, which goes outside the instance",
                    p.dst
                ));
            }
        }
        let mut by_mod: BTreeMap<ContentHash, Vec<(&RelPath, &Placed)>> = BTreeMap::new();
        for (path, p) in &winners {
            by_mod.entry(p.hash).or_default().push((path, p));
        }

        let mut files = Vec::new();
        let mut overrides: Vec<(&RelPath, &Placed)> = Vec::new();
        for m in &lock.mods {
            let Some(placed) = by_mod.remove(&m.hash) else {
                continue;
            };
            match (&m.artifact, m.format, placed.as_slice()) {
                // its one file, as it was downloaded
                (ArtifactLocation::Url { url }, ArtifactFormat::File, [(path, p)]) => {
                    let (hashes, file_size) = file_hashes(&p.src)?;
                    files.push(ExportFile {
                        path: path.to_string(),
                        hashes,
                        downloads: vec![url.clone()],
                        file_size,
                    });
                }
                _ => overrides.extend(placed),
            }
        }
        // mods that share a hash with one already handled
        overrides.extend(by_mod.into_values().flatten());
        overrides.sort_by_key(|(path, _)| *path);

        let index = ExportIndex {
            format_version: 1,
            game: "minecraft",
            version_id: jiff::Zoned::now().strftime("%Y.%m.%d").to_string(),
            name: shared
                .name
                .clone()
                .unwrap_or_else(|| "Patchwork profile".to_owned()),
            files,
            dependencies,
        };
        let zip_error = |e: zip::result::ZipError| error(e.to_string());
        let write_error = |e: io::Error| error(e.to_string());
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default().large_file(true);
        let text = serde_json::to_string_pretty(&index).map_err(|e| error(e.to_string()))?;
        zip.start_file(INDEX, options).map_err(zip_error)?;
        zip.write_all(text.as_bytes()).map_err(write_error)?;
        for (path, p) in overrides {
            zip.start_file(format!("{EXPORT_OVERRIDES}{path}"), options)
                .map_err(zip_error)?;
            let mut file =
                fs::File::open(&p.src).map_err(|e| error(format!("{}: {e}", p.src.display())))?;
            io::copy(&mut file, &mut zip).map_err(write_error)?;
        }
        Ok(zip.finish().map_err(zip_error)?.into_inner())
    }

    async fn import(&self, ctx: &FormatContext<'_>, input: &[u8]) -> Result<SharedProfile> {
        let mut zip = zip::ZipArchive::new(Cursor::new(input)).map_err(|e| error(e.to_string()))?;
        let text = read_zip_entry(&mut zip, INDEX)
            .map_err(error)?
            .ok_or_else(|| error(format!("not a modpack (no {INDEX})")))?;
        let index: Index =
            serde_json::from_str(&text).map_err(|e| error(format!("{INDEX}: {e}")))?;
        if index.format_version != 1 {
            return Err(error(format!(
                "{INDEX} is format {}, and only format 1 can be read",
                index.format_version
            )));
        }
        if index.game != "minecraft" {
            return Err(error(format!("that's a modpack for {}", index.game)));
        }
        let env = pack_env(&index.dependencies)?;

        let overrides = self.overrides(ctx, &mut zip, &index.name)?;

        let mut specs = Vec::new();
        let mut server_only = 0;
        for file in &index.files {
            match file.env.as_ref().map(|e| e.client.as_str()) {
                Some("unsupported") => {
                    server_only += 1;
                    continue;
                }
                // Packs offer these to choose from; they're kept on, as
                // they are on Modrinth's own app.
                Some("optional") | Some("required") | None => {}
                Some(other) => {
                    ctx.warn(format!("{}: unknown env `{other}`; kept", file.path));
                }
            }
            let spec = file_spec(ctx, file)?;
            if !specs.iter().any(|(s, _): &(ModSpec, _)| same_mod(s, &spec)) {
                specs.push((spec, file_name(&file.path)));
            }
        }
        if server_only > 0 {
            ctx.warn(format!(
                "left out {server_only} file{} only servers need",
                if server_only == 1 { "" } else { "s" }
            ));
        }

        // Each mod is named as its source has it, if it can say, and pinned
        // by version number rather than by the id its link has.
        let named: Vec<(ModSpec, String)> = stream::iter(specs)
            .map(|(mut spec, fallback)| async move {
                let name = match ctx.source(&spec.source) {
                    Ok(Some((source, source_ctx))) => {
                        ctx.reporter.report(Event::Resolving {
                            name: fallback.clone(),
                        });
                        if let Some(version) = &spec.version
                            && let Ok(Some(number)) =
                                source.version_number(&source_ctx, &spec.id, version).await
                        {
                            spec.version = Some(number);
                        }
                        source
                            .summary(&source_ctx, &spec.id)
                            .await
                            .ok()
                            .flatten()
                            .map(|s| s.name)
                    }
                    _ => None,
                };
                (spec, name.unwrap_or(fallback))
            })
            .buffered(LOOKUPS)
            .collect()
            .await;
        let mut bundled = BTreeMap::new();
        let mut mods: Vec<ProfileMod> = named
            .into_iter()
            .map(|(spec, name)| ProfileMod {
                kind: None,
                name,
                source: spec.source,
                id: spec.id,
                version: spec.version,
                enabled: true,
                priority: 0,
                game_versions: None,
                ext: Default::default(),
                replaces: Vec::new(),
                seen: None,
                channel: None,
                ignores: Vec::new(),
                edits: Default::default(),
                folder: None,
            })
            .collect();
        if let Some((m, hash, files)) = overrides {
            mods.push(m);
            bundled.insert(hash, files);
        }
        Ok(SharedProfile {
            name: Some(index.name),
            mods,
            env: Some(env),
            bundled,
            ..Default::default()
        })
    }
}

impl Mrpack {
    /// The pack's overrides, unpacked under [`FormatContext::scratch`], as
    /// a local mod named after `pack` that goes into the instance as it
    /// is, with its hash and files. `None` if the pack has none, or the
    /// game has no kind of mod for them (which is warned about).
    fn overrides<R: Read + Seek>(
        &self,
        ctx: &FormatContext<'_>,
        zip: &mut zip::ZipArchive<R>,
        pack: &str,
    ) -> Result<Option<(ProfileMod, patchwork_core::hash::ContentHash, Bundled)>> {
        let dir = ctx.scratch.join("overrides");
        let mut count = 0;
        // each folder in turn, so the later ones' files win
        for prefix in OVERRIDES {
            for i in 0..zip.len() {
                let mut entry = zip.by_index(i).map_err(|e| error(e.to_string()))?;
                let name = entry.name().map_err(|e| error(e.to_string()))?.into_owned();
                let Some(rest) = name.strip_prefix(prefix) else {
                    continue;
                };
                if entry.is_dir() || rest.is_empty() {
                    continue;
                }
                let rel = RelPath::new(rest).map_err(|e| error(format!("{name}: {e}")))?;
                unpack(&mut entry, &rel.under(&dir))?;
                count += 1;
            }
        }
        if count == 0 {
            return Ok(None);
        }
        let s = if count == 1 { "" } else { "s" };
        if !ctx.game()?.kinds.contains_key(INSTANCE_KIND) {
            ctx.warn(format!(
                "skipped the {count} file{s} the pack copies in as they are (its settings \
                 and such): {} has no kind of mod for them",
                ctx.game()?.name
            ));
            return Ok(None);
        }
        let hash = store::hash_path(&dir, ArtifactFormat::Dir)?;
        let m = ProfileMod {
            kind: Some(INSTANCE_KIND.to_owned()),
            name: format!("{pack} files"),
            source: LOCAL.to_owned(),
            id: hash.to_string(),
            version: None,
            enabled: true,
            priority: 0,
            game_versions: None,
            ext: Default::default(),
            replaces: Vec::new(),
            seen: None,
            channel: None,
            ignores: Vec::new(),
            edits: Default::default(),
            folder: None,
        };
        let files = Bundled {
            path: dir,
            name: "overrides".to_owned(),
        };
        Ok(Some((m, hash, files)))
    }
}

/// Writes `entry` to `target`, making its folder.
fn unpack(entry: &mut impl Read, target: &Path) -> Result<()> {
    let failed = |e: io::Error| error(format!("{}: {e}", target.display()));
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(failed)?;
    }
    let mut out = fs::File::create(target).map_err(failed)?;
    io::copy(entry, &mut out).map_err(failed)?;
    Ok(())
}

/// What the profile picks for the Minecraft and mod loader the pack says
/// it needs: `vanilla` if it needs no loader.
fn pack_env(dependencies: &BTreeMap<String, String>) -> Result<BTreeMap<String, String>> {
    let mut env = BTreeMap::new();
    let minecraft = dependencies
        .get("minecraft")
        .ok_or_else(|| error(format!("{INDEX} doesn't say which Minecraft it's for")))?;
    env.insert(EnvDefs::VERSION.to_owned(), minecraft.clone());
    let mut loaders = LOADERS
        .iter()
        .filter_map(|(dep, loader)| Some((*loader, dependencies.get(*dep)?)));
    match (loaders.next(), loaders.next()) {
        (Some((loader, version)), None) => {
            env.insert(LOADER.to_owned(), loader.to_owned());
            env.insert(LOADER_VERSION.to_owned(), version.clone());
        }
        (None, _) => {
            env.insert(LOADER.to_owned(), "vanilla".to_owned());
        }
        (Some((a, _)), Some((b, _))) => {
            return Err(error(format!("the pack needs both {a} and {b}")));
        }
    }
    if let Some(unknown) = dependencies
        .keys()
        .find(|k| *k != "minecraft" && !LOADERS.iter().any(|(dep, _)| dep == k))
    {
        return Err(error(format!(
            "the pack needs `{unknown}`, which patchwork doesn't know"
        )));
    }
    Ok(env)
}

/// The pack's `dependencies`: the Minecraft and mod loader `shared` is
/// for, with the loader's version the instance would be set up with if
/// the profile doesn't pick one.
fn export_dependencies(game: &GameDef, shared: &SharedProfile) -> Result<BTreeMap<String, String>> {
    let mut picks = game
        .env
        .picks(shared.env.as_ref().unwrap_or(&BTreeMap::new()));
    for (axis, value) in &shared.env_defaults {
        picks.entry(axis.clone()).or_insert_with(|| value.clone());
    }
    let mut dependencies = BTreeMap::new();
    let minecraft = picks.get(EnvDefs::VERSION).ok_or_else(|| {
        error("pick a Minecraft version for the profile first; a modpack has to say which it's for")
    })?;
    dependencies.insert("minecraft".to_owned(), minecraft.clone());
    match picks.get(LOADER).map(String::as_str) {
        None | Some("vanilla") => {}
        Some(loader) => {
            let (dep, _) = LOADERS
                .iter()
                .find(|(_, l)| *l == loader)
                .ok_or_else(|| error(format!("modpacks can't say they need {loader}")))?;
            let version = picks.get(LOADER_VERSION).ok_or_else(|| {
                error(format!(
                    "couldn't tell which version of {loader} to put in the pack; pick one for \
                     the profile"
                ))
            })?;
            dependencies.insert((*dep).to_owned(), version.clone());
        }
    }
    Ok(dependencies)
}

/// `path`'s sha1 and sha512, in hex, and its size.
fn file_hashes(path: &Path) -> Result<(FileHashes, u64)> {
    let bytes = fs::read(path).map_err(|e| error(format!("{}: {e}", path.display())))?;
    let hashes = FileHashes {
        sha1: format!("{:x}", Sha1::digest(&bytes)),
        sha512: format!("{:x}", Sha512::digest(&bytes)),
    };
    Ok((hashes, bytes.len() as u64))
}

/// The mod `file` is: whichever source recognizes one of its links (for
/// Modrinth's, the project pinned to the pack's version), or else a mod
/// from its first link.
fn file_spec(ctx: &FormatContext<'_>, file: &PackFile) -> Result<ModSpec> {
    for url in &file.downloads {
        for id in ctx.sources.keys().filter(|id| *id != FALLBACK) {
            let (source, source_ctx) = ctx.source(id)?.expect("listed");
            if let Some(spec) = source.parse_url(&source_ctx, url)? {
                return Ok(spec);
            }
        }
    }
    match file.downloads.first() {
        Some(url) if ctx.sources.contains_key(FALLBACK) => {
            if !file.path.starts_with("mods/") {
                ctx.warn(format!(
                    "{} isn't from Modrinth, so it goes where its kind of file goes, which \
                     may not be {}",
                    file.path,
                    file.path.rsplit_once('/').map_or("", |(dir, _)| dir)
                ));
            }
            Ok(ModSpec {
                source: FALLBACK.to_owned(),
                id: url.clone(),
                version: None,
            })
        }
        _ => Err(error(format!(
            "{} has no link patchwork can download",
            file.path
        ))),
    }
}

fn same_mod(a: &ModSpec, b: &ModSpec) -> bool {
    a.source == b.source && a.id == b.id
}

/// `sodium-fabric-0.6.13` from `mods/sodium-fabric-0.6.13.jar`.
fn file_name(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.rsplit_once('.')
        .map_or(name, |(stem, _)| stem)
        .to_owned()
}

#[cfg(test)]
mod tests;
