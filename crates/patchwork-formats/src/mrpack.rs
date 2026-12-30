//! Modrinth's modpack format (`.mrpack`), which Prism Launcher, the
//! Modrinth App and others also read: a zip holding `modrinth.index.json`,
//! which lists the pack's files with links to download them and says which
//! Minecraft and mod loader it's for, alongside `overrides/` (and
//! `client-overrides/`), files copied into the instance as they are.
//!
//! On import, files on Modrinth's CDN become Modrinth mods pinned to the
//! version the pack has; others become mods from their links. In the
//! overrides, shader packs, resource packs and mods in their folders become
//! local mods of their kinds, and the rest become the profile's starting
//! files (see [`patchwork_core::starting`]).
//!
//! On export, the pack holds what deploying the profile would put in the
//! instance. A mod whose one file goes in as it was downloaded is listed
//! with its link; everything else (local mods, archives that are
//! unpacked) is copied into `overrides/`, as are the profile's starting
//! files that nothing's placed over. The mod loader's
//! version is the one patchwork sets the instance up with, if the profile
//! doesn't pick one.
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Cursor, Read, Seek, Write};
use std::path::Path;

use async_trait::async_trait;
use patchwork_core::Result;
use patchwork_core::event::Event;
use patchwork_core::game::{EnvDefs, GameDef};
use patchwork_core::hash::ContentHash;
use patchwork_core::profile::ProfileMod;
use patchwork_core::relpath::RelPath;
use patchwork_core::share::{
    Bundled, FormatContext, Placed, ProfileFormat, STARTING_FILES, SharedProfile,
};
use patchwork_core::source::{ArtifactFormat, ArtifactLocation, ModSpec};
use patchwork_core::starting;
use patchwork_core::store;
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use sha2::Sha512;
use zip::write::SimpleFileOptions;

use crate::{read_zip_entry, zip_contains};

const ID: &str = "mrpack";
const INDEX: &str = "modrinth.index.json";
/// The source whose packs these are.
pub(crate) const MODRINTH: &str = "modrinth";
/// The source that takes any download link.
const FALLBACK: &str = "url";
/// What the profile picks a mod loader with, and its version (see the
/// `minecraft` game definition's `[env]`).
pub(crate) const LOADER: &str = "loader";
pub(crate) const LOADER_VERSION: &str = "loader-version";
/// The loaders a pack can need, by the names packs use, and the
/// `loader` they are.
const LOADERS: &[(&str, &str)] = &[
    ("fabric-loader", "fabric"),
    ("quilt-loader", "quilt"),
    ("forge", "forge"),
    ("neoforge", "neoforge"),
];
/// The folders of files copied into the instance as they are, the ones
/// later in the list winning.
const OVERRIDES: &[&str] = &["overrides/", "client-overrides/"];
/// Where exports put the files copied in as they are.
const EXPORT_OVERRIDES: &str = "overrides/";
/// The game's kind of mod (see `GameDef::kinds`) that goes into the
/// instance as it is.
/// The local source, which the overrides become a mod of.
pub(crate) const LOCAL: &str = "local";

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

    fn description(&self) -> String {
        tr!("mrpack-description")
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

    fn name(&self, input: &[u8]) -> Option<String> {
        let text = crate::zip_entry(input, INDEX)?;
        serde_json::from_str::<crate::Named>(&text)
            .ok()
            .map(|n| n.name)
    }

    async fn export(&self, ctx: &FormatContext<'_>, shared: &SharedProfile) -> Result<Vec<u8>> {
        let lock = shared
            .lock
            .as_ref()
            .ok_or_else(|| error(tr!("mrpack-not-locked")))?;
        let dependencies = export_dependencies(ctx.game()?, shared)?;
        if shared.config.as_ref().is_some_and(|c| !c.is_empty()) {
            ctx.warn(tr!("mrpack-config-left-out"));
        }

        // the file that ends up at each place in the instance: the last
        // one placed there
        let mut winners: BTreeMap<&RelPath, &Placed> = BTreeMap::new();
        for p in &shared.placed {
            if p.dst.root.is_game() {
                winners.insert(&p.dst.path, p);
            } else {
                ctx.warn(tr!("mrpack-outside", path = p.dst.to_string()));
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
        // and the starting files where nothing's placed, as they'd be
        // copied into an instance
        let mut starting = Vec::new();
        if let Some(files) = &shared.starting_files {
            for (rel, src) in store::list_tree(&files.path)? {
                if !winners.contains_key(&rel) {
                    starting.push((rel, src));
                }
            }
        }
        let mut copied: Vec<(String, &Path)> = overrides
            .iter()
            .map(|(path, p)| (path.to_string(), p.src.as_path()))
            .chain(
                starting
                    .iter()
                    .map(|(rel, src)| (rel.to_string(), src.as_path())),
            )
            .collect();
        copied.sort();
        for (path, src) in copied {
            zip.start_file(format!("{EXPORT_OVERRIDES}{path}"), options)
                .map_err(zip_error)?;
            let mut file =
                fs::File::open(src).map_err(|e| error(format!("{}: {e}", src.display())))?;
            io::copy(&mut file, &mut zip).map_err(write_error)?;
        }
        Ok(zip.finish().map_err(zip_error)?.into_inner())
    }

    async fn import(&self, ctx: &FormatContext<'_>, input: &[u8]) -> Result<SharedProfile> {
        let mut zip = zip::ZipArchive::new(Cursor::new(input)).map_err(|e| error(e.to_string()))?;
        let text = read_zip_entry(&mut zip, INDEX)
            .map_err(error)?
            .ok_or_else(|| error(tr!("mrpack-not-a-pack", file = INDEX)))?;
        let index: Index =
            serde_json::from_str(&text).map_err(|e| error(format!("{INDEX}: {e}")))?;
        if index.format_version != 1 {
            return Err(error(tr!(
                "mrpack-format",
                file = INDEX,
                format = index.format_version
            )));
        }
        if index.game != "minecraft" {
            return Err(error(tr!("mrpack-other-game", game = index.game.as_str())));
        }
        let env = pack_env(&index.dependencies)?;

        let overrides = overrides(ctx, &mut zip, OVERRIDES, |_| false)?;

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
                    ctx.warn(tr!(
                        "mrpack-unknown-env",
                        path = file.path.as_str(),
                        env = other
                    ));
                }
            }
            let spec = link_spec(ctx, &file.path, &file.downloads)?;
            if !specs.iter().any(|(s, _): &(ModSpec, _)| same_mod(s, &spec)) {
                specs.push((spec, file_name(&file.path)));
            }
        }
        if server_only > 0 {
            ctx.warn(tr!("mrpack-server-only", count = server_only));
        }

        let mut bundled = BTreeMap::new();
        let mut mods: Vec<ProfileMod> = name_mods(ctx, specs)
            .await
            .into_iter()
            .map(|(spec, name)| new_mod(None, name, spec))
            .collect();
        for (m, hash, files) in overrides.mods {
            mods.push(m);
            bundled.insert(hash, files);
        }
        Ok(SharedProfile {
            name: Some(index.name),
            mods,
            env: Some(env),
            bundled,
            starting_files: overrides.starting_files,
            ..Default::default()
        })
    }
}

/// Each mod named as its source has it, if it can say (else as it came
/// with it), and pinned by version number rather than by the id its link
/// has. Each source is asked about all of its mods at once, which some can
/// do in a request or two (CurseForge's, for a modpack of hundreds).
pub(crate) async fn name_mods(
    ctx: &FormatContext<'_>,
    mut specs: Vec<(ModSpec, String)>,
) -> Vec<(ModSpec, String)> {
    let mut by_source: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, (spec, _)) in specs.iter().enumerate() {
        by_source.entry(spec.source.clone()).or_default().push(i);
    }
    let lookups = by_source.into_iter().map(|(id, at)| {
        let specs = &specs;
        async move {
            let Ok(Some((source, source_ctx))) = ctx.source(&id) else {
                return Vec::new();
            };
            ctx.reporter.report(Event::Resolving {
                name: source.name(),
            });
            let pinned: Vec<usize> = at
                .iter()
                .copied()
                .filter(|i| specs[*i].0.version.is_some())
                .collect();
            let pins: Vec<(String, String)> = pinned
                .iter()
                .map(|i| {
                    let spec = &specs[*i].0;
                    (spec.id.clone(), spec.version.clone().expect("pinned"))
                })
                .collect();
            let ids: Vec<String> = at.iter().map(|i| specs[*i].0.id.clone()).collect();
            let (numbers, summaries) = futures_util::join!(
                source.version_numbers(&source_ctx, &pins),
                source.summaries(&source_ctx, &ids)
            );
            let numbers = numbers.unwrap_or_default();
            let summaries = summaries.unwrap_or_default();
            let mut changes: Vec<(usize, Option<String>, Option<String>)> = Vec::new();
            for (n, i) in at.iter().enumerate() {
                let name = summaries.get(n).cloned().flatten().map(|s| s.name);
                let number = pinned
                    .iter()
                    .position(|p| p == i)
                    .and_then(|p| numbers.get(p).cloned().flatten());
                changes.push((*i, number, name));
            }
            changes
        }
    });
    let changes: Vec<_> = futures_util::future::join_all(lookups)
        .await
        .into_iter()
        .flatten()
        .collect();
    for (i, number, name) in changes {
        let (spec, fallback) = &mut specs[i];
        if let Some(number) = number {
            spec.version = Some(number);
        }
        if let Some(name) = name {
            *fallback = name;
        }
    }
    specs
}

/// A profile's mod of `kind` (or whatever kind its source says), on.
pub(crate) fn new_mod(kind: Option<&str>, name: String, spec: ModSpec) -> ProfileMod {
    ProfileMod {
        kind: kind.map(str::to_owned),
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
        ignore_updates: false,
        channel: None,
        ignores: Vec::new(),
        edits: Default::default(),
        folder: None,
    }
}

/// What of an instance is left behind when its files are imported: what
/// the game writes as it runs (logs, caches) rather than what it's set up
/// with. A path ending with `/` is a folder.
pub(crate) const LEFT_BEHIND: &[&str] = &[
    ".mixin.out/",
    "logs/",
    "crash-reports/",
    "downloads/",
    "usercache.json",
    "usernamecache.json",
    "command_history.txt",
];

/// Whether `rest`, a path in an instance, is [`LEFT_BEHIND`].
pub(crate) fn left_behind(rest: &str) -> bool {
    LEFT_BEHIND
        .iter()
        .any(|l| rest == *l || (l.ends_with('/') && rest.starts_with(l)))
}

/// What [`overrides`] found.
pub(crate) struct Overrides {
    /// The mods split out of them, with their hashes and files.
    pub mods: Vec<(ProfileMod, ContentHash, Bundled)>,
    /// The rest, if there's anything left.
    pub starting_files: Option<Bundled>,
}

/// The files under `prefixes` in `zip` (but not those `skip` says, by
/// their path under the prefix, or what's [`left_behind`]), unpacked under
/// [`FormatContext::scratch`]: each shader pack, resource pack and mod in
/// its folder as a local mod of its kind, named after its file (see
/// [`starting::split`]), and the rest as the profile's starting files. The
/// later prefixes' files win.
pub(crate) fn overrides<R: Read + Seek>(
    ctx: &FormatContext<'_>,
    zip: &mut zip::ZipArchive<R>,
    prefixes: &[&str],
    skip: impl Fn(&str) -> bool,
) -> Result<Overrides> {
    let game = ctx.game()?;
    let dir = ctx.scratch.join("overrides");
    for prefix in prefixes {
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).map_err(|e| error(e.to_string()))?;
            let name = entry.name().map_err(|e| error(e.to_string()))?.into_owned();
            let Some(rest) = name.strip_prefix(prefix) else {
                continue;
            };
            if entry.is_dir() || rest.is_empty() || skip(rest) || left_behind(rest) {
                continue;
            }
            let rel = RelPath::new(rest).map_err(|e| error(format!("{name}: {e}")))?;
            unpack(&mut entry, &rel.under(&dir))?;
        }
    }

    let content = starting::split(game, &dir, &ctx.scratch.join("content"))?;
    let mods = content
        .into_iter()
        .map(|c| {
            let m = ProfileMod {
                enabled: c.enabled,
                ..new_mod(
                    Some(&c.kind),
                    c.name,
                    ModSpec {
                        source: LOCAL.to_owned(),
                        id: c.hash.to_string(),
                        version: None,
                    },
                )
            };
            let files = Bundled {
                path: c.path,
                name: c.file_name,
                format: Some(c.format),
            };
            (m, c.hash, files)
        })
        .collect();
    let any = dir.is_dir() && !store::list_tree(&dir)?.is_empty();
    Ok(Overrides {
        mods,
        starting_files: any.then(|| Bundled {
            path: dir,
            name: STARTING_FILES.to_owned(),
            format: Some(ArtifactFormat::Dir),
        }),
    })
}

/// Writes `entry` to `target`, making its folder.
pub(crate) fn unpack(entry: &mut impl Read, target: &Path) -> Result<()> {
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
        .ok_or_else(|| error(tr!("mrpack-no-minecraft", file = INDEX)))?;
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
            return Err(error(tr!("mrpack-two-loaders", first = a, second = b)));
        }
    }
    if let Some(unknown) = dependencies
        .keys()
        .find(|k| *k != "minecraft" && !LOADERS.iter().any(|(dep, _)| dep == k))
    {
        return Err(error(tr!(
            "mrpack-unknown-dependency",
            name = unknown.as_str()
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
    let minecraft = picks
        .get(EnvDefs::VERSION)
        .ok_or_else(|| error(tr!("mrpack-pick-version")))?;
    dependencies.insert("minecraft".to_owned(), minecraft.clone());
    match picks.get(LOADER).map(String::as_str) {
        None | Some("vanilla") => {}
        Some(loader) => {
            let (dep, _) = LOADERS
                .iter()
                .find(|(_, l)| *l == loader)
                .ok_or_else(|| error(tr!("mrpack-unknown-loader", loader = loader)))?;
            let version = picks
                .get(LOADER_VERSION)
                .ok_or_else(|| error(tr!("mrpack-loader-version", loader = loader)))?;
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

/// The mod the file at `path` in the instance is, given its download
/// links: whichever source recognizes one of them (for Modrinth's, the
/// project pinned to that version), or else a mod from the first.
pub(crate) fn link_spec(
    ctx: &FormatContext<'_>,
    path: &str,
    downloads: &[String],
) -> Result<ModSpec> {
    for url in downloads {
        for id in ctx.sources.keys().filter(|id| *id != FALLBACK) {
            let (source, source_ctx) = ctx.source(id)?.expect("listed");
            if let Some(spec) = source.parse_url(&source_ctx, url)? {
                return Ok(spec);
            }
        }
    }
    match downloads.first() {
        Some(url) if ctx.sources.contains_key(FALLBACK) => {
            if !path.starts_with("mods/") {
                ctx.warn(tr!(
                    "mrpack-not-modrinth",
                    path = path,
                    folder = path.rsplit_once('/').map_or("", |(dir, _)| dir)
                ));
            }
            Ok(ModSpec {
                source: FALLBACK.to_owned(),
                id: url.clone(),
                version: None,
            })
        }
        _ => Err(error(tr!("mrpack-no-link", path = path))),
    }
}

pub(crate) fn same_mod(a: &ModSpec, b: &ModSpec) -> bool {
    a.source == b.source && a.id == b.id
}

/// `sodium-fabric-0.6.13` from `mods/sodium-fabric-0.6.13.jar`.
pub(crate) fn file_name(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.rsplit_once('.')
        .map_or(name, |(stem, _)| stem)
        .to_owned()
}

#[cfg(test)]
mod tests;
