//! Deploys mods made for Simple Mod Framework (SMF), the HITMAN World of
//! Assassination mod loader, without running SMF itself.
//!
//! The game reads its resources from `.rpkg` archives in `Runtime/`, so
//! deploying means building archives of our own: mods' resources are staged
//! per partition (later mods replacing earlier ones' resources), packed into
//! `<partition>patch300.rpkg`, and `packagedefinition.txt` is changed so the
//! game loads them. Plain RPKG mods (archives without a manifest) have their
//! resources staged the same way.
//!
//! ```toml
//! [deployer]
//! kind = "smf"
//! ```
//!
//! Besides raw resources, SMF's JSON content types are supported: edits to
//! the unlockables and repository, contracts, blobs and JSON patches. These
//! change whichever version of a resource is current: an earlier mod's if
//! one staged it, otherwise the game's. So are entities, whole or as patches
//! (see [`entity`]); like SMF, a mod's entity patches are applied once the
//! rest of its content is staged. Textures are converted from TGA (see
//! [`texture`]). Changes to the game's localised strings (`localisation`,
//! `localisationOverrides`) are applied once every mod's staged, like SMF
//! does, to the current version of each LOCR (see [`locr`]), and
//! `localisedLines` become LINE resources. Whole LOCRs can be given as
//! `.locr.json`.
//!
//! Dialogue (`.dlge.json`, `.ditl.json`,
//! `.clng.json`) is rebuilt natively (see [`dlge`]), and so are materials
//! (`.material.json`, see [`material`]).
//!
//! Peacock plugins are placed in the game's folder, listed in a deploy summary
//! Peacock can read (see [`peacock`]).
//!
//! Mods' options are picked with the `smf.options` hook (see [`options`]),
//! and conditional options are on or off by what else is deployed, as in
//! SMF.
//!
//! Mods made for SMF 3 (`frameworkVersion` 3.x) are told apart from SMF
//! 2's and read into the same structures (see [`manifest3`]); their
//! options are set in the same hook (see [`options3`]), and their Rune
//! conditions are worked out (see [`condition3`]). Their content has no
//! chunk folders: each mod's resources are staged without a partition and
//! then laid out by what references what (see [`layout`]), and what a
//! resource can't see from where it goes is copied in with it. Raw
//! resources can be named anything, with a `.metadata.json` giving their
//! runtime ID, type and references. Of the special file types SMF 3
//! changed or added, JSON and localisation patches, textures
//! (`.texture.json` with a DDS, PNG or TGA), aspects, material entities,
//! sound definitions and XML patches are supported, and options'
//! values are substituted into content files (see [`subst`]).
//!
//! Not supported yet: SMF's other special file types (sounds,
//! `.rtlv.json`, deltas and SMF 3's `.behavior.txt` behaviour trees), entities made for QuickEntity versions
//! before 3.1 (3.1 and 3.2 work, see [`entity`]), and scripts. Mods that need them fail to deploy rather than
//! half working.

use patchwork_core::i18n::{Catalog, DEFAULT};

/// The SMF (HITMAN) extension's own messages, in `locales/<language>/smf.ftl`.
pub static MESSAGES: Catalog = &[(DEFAULT, include_str!("../locales/en-US/smf.ftl"))];

/// Formats one of [`MESSAGES`], like `patchwork_core::tr!`.
macro_rules! tr {
    ($($t:tt)*) => { patchwork_core::tr!(in $crate::MESSAGES; $($t)*) };
}

mod aspect;
mod cache;
mod condition;
mod condition3;
mod dlge;
mod entity;
mod env;
mod game;
mod json;
mod layout;
mod locr;
mod manifest;
mod manifest3;
mod material;
mod meta;
mod options;
mod options3;
mod ores;
mod parallel;
mod peacock;
mod resource;
mod reuse;
mod sdef;
mod subst;
mod text;
mod texture;
mod version;
mod worker;
mod xmlpatch;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::UNIX_EPOCH;

use patchwork_core::cancel::Cancel;
use patchwork_core::deploy::{
    BuildContext, DeployContext, Deployer, DesiredState, Dest, GameFiles, InstalledMod, ModFile,
    Placement, Src,
};
use patchwork_core::error::IoContext;
use patchwork_core::event::Event;
use patchwork_core::ext::{Extension, Registrar};
use patchwork_core::hash::ContentHash;
use patchwork_core::relpath::RelPath;
use patchwork_core::{Error, Result};
use rayon::prelude::*;
use rpkg_rs::resource::pdefs::PartitionId;
use rpkg_rs::resource::resource_info::ResourceInfo;
use rpkg_rs::resource::resource_package::ReferenceType;
use rpkg_rs::resource::resource_partition::PatchId;
use rpkg_rs::resource::runtime_resource_id::RuntimeResourceID;
use serde_json::Value;

use game::{ArchiveName, GameIndex};
use json::Destination;
use manifest::{Dependency, Manifest, PackageDefinitionEntry};
use meta::Meta;
use ores::Ores;
use resource::{Archives, Header, Loaded, Resource, read_package};

pub use worker::WORKER;

/// HITMAN World of Assassination, with mods made for Simple Mod Framework.
pub struct Smf;

impl Extension for Smf {
    fn id(&self) -> &'static str {
        "smf"
    }

    fn register(&self, ext: &mut Registrar<'_>) {
        ext.deployer(SmfDeployer)
            .mod_options("options", options::SmfOptions);
    }
}

pub struct SmfDeployer;

const RUNTIME: &str = "Runtime";
const PACKAGE_DEFINITION: &str = "Runtime/packagedefinition.txt";
const THUMBS: &str = "Retail/thumbs.dat";
/// The patch number of the archives deploying writes; see
/// [`text::PATCH_LEVEL`].
const PATCH: usize = 300;
/// Shown as the mod deployed files come from.
const BUILT_BY: &str = "SMF mods";

/// SMF content files that are converted rather than copied, which patchwork
/// can't do yet.
const UNSUPPORTED_TYPES: &[&str] = &["rtlv.json", "sfx.wem", "delta"];

/// Where an SMF 3 mod's resources are staged until it's laid out.
const UNPLACED: &str = "";

/// The special file types SMF 3 mods can have that are deployed as SMF 2's
/// are. JSON patches, textures and the like changed or are new in SMF 3.
const SPECIAL_TYPES3: &[&str] = &[
    // Before `entity.json`, which they also end with.
    "aspect.entity.json",
    "material.entity.json",
    "unlockables.json",
    "repository.json",
    "contract.json",
    "entity.json",
    "entity.patch.json",
    "dlge.json",
    "ditl.json",
    "clng.json",
    "material.json",
    "locr.json",
    "json.patch.json",
    "localisation.patch.json",
    "texture.json",
    "sounddefs.json",
    "sounddefs.patch.json",
    "xmlb.patch.xml",
];

/// Whole entities in an SMF 3 mod: `entity.json` files that aren't one of
/// the special types also ending with it.
fn is_whole_entity3(lower: &str) -> bool {
    ends_with_type(lower, "entity.json")
        && !["aspect.entity.json", "material.entity.json"]
            .iter()
            .any(|t| ends_with_type(lower, t))
}

/// SMF 3's special file types patchwork can't deploy yet, checked before
/// [`SPECIAL_TYPES3`] (a `material.entity.json` isn't an `entity.json`).
const UNSUPPORTED_TYPES3: &[&str] = &["behavior.txt", "rtlv.json", "sfx.wem", "delta"];

/// The partition SMF puts edits to the game's lookup tables in.
const BASE: &str = "chunk0";

/// The most an SMF 3 mod may have copied into one partition, as stored, for
/// what it put there to see what it uses. An archive is held in memory while
/// it's written, so a wrong layout copying whole missions in stops the
/// build instead of the computer. Freelancer Variations, which uses other
/// missions' bricks as external scenes, copies about 1.5 GiB into one.
const COPY_LIMIT: u64 = 2 << 30;

#[cfg(test)]
thread_local! {
    /// A smaller [`COPY_LIMIT`] for a test.
    static TEST_COPY_LIMIT: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

fn copy_limit() -> u64 {
    #[cfg(test)]
    if let Some(limit) = TEST_COPY_LIMIT.get() {
        return limit;
    }
    COPY_LIMIT
}

/// The manifest keys string changes come from.
const LOCALISATION: &str = "localisation";
const LOCALISATION_OVERRIDES: &str = "localisationOverrides";
/// What SMF 3's patches to a LOCR are called in errors. They're applied
/// with `localisationOverrides`, after `localisation`.
const LOCALISATION_PATCH: &str = "localisation.patch.json";

/// The flag a LINE resource's reference to its LOCR has.
const LINE_REFERENCE: u8 = 0x1F;

impl Deployer for SmfDeployer {
    fn kind(&self) -> &str {
        "smf"
    }

    fn plan(&self, _: &DeployContext<'_>, _: &[InstalledMod]) -> Result<DesiredState> {
        Ok(DesiredState::default())
    }

    fn builds(&self, _: &DeployContext<'_>) -> bool {
        true
    }

    fn build(
        &self,
        _: &DeployContext<'_>,
        build: &BuildContext<'_>,
        mods: &[InstalledMod],
    ) -> Result<DesiredState> {
        cache::sweep(build.cache);
        Build::new(build)
            .run(mods)
            .map_err(|message| Error::Deployer {
                kind: self.kind().to_owned(),
                message,
            })
    }

    /// The package definition and thumbs file by content, and the game's
    /// archives by size and modification time.
    fn fingerprint(
        &self,
        _: &DeployContext<'_>,
        game: &GameFiles<'_>,
    ) -> Result<Option<ContentHash>> {
        let mut hasher = Vec::new();
        for file in [PACKAGE_DEFINITION, THUMBS] {
            let rel = RelPath::new(file).unwrap();
            let hash = match game.original(&rel) {
                Some(path) => ContentHash::of_file(&path)?.to_string(),
                None => String::new(),
            };
            hasher.extend_from_slice(format!("{file}={hash}\n").as_bytes());
        }
        let runtime = RelPath::new(RUNTIME).unwrap();
        for rel in game.list(Some(&runtime))? {
            if ArchiveName::parse(rel.file_name()).is_none() {
                continue;
            }
            let path = rel.under(game.root());
            let meta = fs::metadata(&path).at(&path)?;
            let modified = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos());
            hasher.extend_from_slice(format!("{rel}={}:{modified}\n", meta.len()).as_bytes());
        }
        Ok(Some(ContentHash::of(&hasher)))
    }
}

struct Build<'a> {
    ctx: &'a BuildContext<'a>,
    /// Resources for each partition, by runtime ID.
    staged: BTreeMap<String, BTreeMap<u64, Resource>>,
    package_definition: Vec<PackageDefinitionEntry>,
    thumbs: Vec<String>,
    warnings: Vec<String>,
    /// Problems that stop the deploy, gathered so they can all be reported
    /// at once.
    errors: Vec<String>,
    game: Option<GameIndex>,
    archives: Archives,
    /// Contracts to list in the Destinations menu once every mod's staged.
    destinations: Vec<Destination>,
    /// How the game's partitions descend from each other, read when an
    /// SMF 3 mod is first laid out.
    tree: Option<layout::Tree>,
    /// Manifest ids of the mods being deployed, and what they require.
    ids: HashSet<String>,
    /// What mods' conditions are decided by.
    env: env::Env,
    checks: Vec<(String, Vec<String>, Vec<String>)>,
    /// The current mod's entity patches, applied once its content's staged.
    entity_patches: Vec<EntityPatch>,
    /// The current mod's `.xmlb.patch.xml` files, applied after its blobs,
    /// which add the XMLB resources they patch.
    xml_patches: Vec<ModFile>,
    /// What the current mod's whole entities and textures made, by file,
    /// converted ahead of staging them (see [`Build::convert_ahead`]).
    converted: HashMap<PathBuf, Result<cache::Kept, String>>,
    /// Every mod's changes to localised strings, applied once all mods are
    /// staged: `localisation` first, then `localisationOverrides`, like SMF.
    string_overrides: Vec<StringOverride>,
    server_side: peacock::ServerSide,
    /// The plugins to place, from the mods they're in.
    plugin_placements: Vec<Placement>,
    /// How many files have been written with substitutions made, which
    /// names the next (see [`Build::substitute`]).
    substituted: usize,
}

/// About how much of what's staged for archives is held in memory at once
/// while they're written. Small archives are written side by side, since
/// writing one is as much waiting on the drive as packing; one larger than
/// this is written on its own (packing it uses every core anyway).
const ARCHIVE_MEMORY: u64 = 512 << 20;

/// An archive to write for a partition.
struct ArchiveJob {
    partition: String,
    id: PartitionId,
    patch: PatchId,
    name: String,
    out: PathBuf,
    resources: BTreeMap<u64, Resource>,
}

impl ArchiveJob {
    fn size_hint(&self) -> u64 {
        self.resources.values().map(Resource::size_hint).sum()
    }

    fn run(self, ctx: &BuildContext<'_>, archives: &Archives) -> Result<(), String> {
        stop_if_cancelled(ctx.cancel)?;
        ctx.reporter.report(Event::Building {
            step: format!("{} archive", self.partition),
        });
        // The same archive as an earlier build's, if nothing in it has
        // changed.
        let key = reuse::key(&self.name, &self.resources);
        if let Some(key) = &key
            && reuse::get(ctx.cache, &self.name, key, &self.out)
        {
            return Ok(());
        }
        archives.write(self.id, self.patch, self.resources, &self.out, ctx.cancel)?;
        if let Some(key) = &key {
            reuse::put(ctx.cache, &self.name, key, &self.out);
        }
        Ok(())
    }
}

/// Stops a build the user called off. What it's stopped with doesn't
/// matter: once it's cancelled, core takes any failure as [`Error::Cancelled`].
fn stop_if_cancelled(cancel: &Cancel) -> Result<(), String> {
    cancel.check().map_err(|e| e.to_string())
}

/// `jobs` in order, grouped so each group's staged resources come to no
/// more than `budget` bytes, except for a job that's larger on its own.
fn archive_batches(jobs: Vec<ArchiveJob>, budget: u64) -> Vec<Vec<ArchiveJob>> {
    let mut batches: Vec<Vec<ArchiveJob>> = Vec::new();
    let mut used = 0;
    for job in jobs {
        let size = job.size_hint();
        match batches.last_mut() {
            Some(batch) if !batch.is_empty() && used + size <= budget => {
                used += size;
                batch.push(job);
            }
            _ => {
                used = size;
                batches.push(vec![job]);
            }
        }
    }
    batches
}

struct StringOverride {
    label: String,
    /// The manifest key it comes from.
    feature: &'static str,
    locr: u64,
    language: usize,
    hash: u32,
    text: String,
}

/// A group of entity patches whose result isn't in the cache, with what
/// they're applied to.
struct PendingEntity {
    partition: String,
    factory: u64,
    blueprint: u64,
    key: cache::Key,
    group: Vec<EntityPatch>,
    /// Where the current TEMP and TBLU are.
    inputs: (Input, Input),
    /// About how large they are together.
    size: u64,
}

/// Where the current version of a resource is.
enum Input {
    Staged(Resource),
    Game(RuntimeResourceID),
}

struct EntityPatch {
    partition: String,
    factory: u64,
    blueprint: u64,
    file: RelPath,
    /// The patch file's contents, for the cache key and to apply.
    source: Vec<u8>,
}

impl<'a> Build<'a> {
    fn new(ctx: &'a BuildContext<'a>) -> Self {
        Self {
            ctx,
            staged: BTreeMap::new(),
            package_definition: Vec::new(),
            thumbs: Vec::new(),
            warnings: Vec::new(),
            errors: Vec::new(),
            game: None,
            archives: Archives::default(),
            destinations: Vec::new(),
            tree: None,
            ids: HashSet::new(),
            env: env::Env::default(),
            checks: Vec::new(),
            entity_patches: Vec::new(),
            xml_patches: Vec::new(),
            converted: HashMap::new(),
            string_overrides: Vec::new(),
            server_side: peacock::ServerSide::default(),
            plugin_placements: Vec::new(),
            substituted: 0,
        }
    }

    fn run(mut self, mods: &[InstalledMod]) -> Result<DesiredState, String> {
        self.env = env::Env::of(mods, Some(self.ctx.game.root()));
        for m in mods {
            stop_if_cancelled(self.ctx.cancel)?;
            self.ctx.reporter.report(Event::Building {
                step: m.name.clone(),
            });
            self.stage_mod(m)?;
        }
        self.apply_string_overrides()?;
        self.check_requirements();
        if !self.destinations.is_empty()
            && self.errors.is_empty()
            && let Err(e) = self.stage_destinations()
        {
            self.errors
                .push(tr!("smf-destinations-failed", error = e.to_string()));
        }
        // Some problems are found once per file, but are only worth saying
        // once.
        dedupe(&mut self.errors);
        dedupe(&mut self.warnings);
        if !self.errors.is_empty() {
            return Err(self.errors.join("\n"));
        }
        let mut placements = self.write_server_side()?;
        if self.staged.is_empty() && self.package_definition.is_empty() && self.thumbs.is_empty() {
            return Ok(DesiredState {
                placements,
                warnings: self.warnings,
            });
        }

        let partitions = game::partitions(&self.ctx.game).map_err(|e| e.to_string())?;
        let mut jobs = Vec::new();
        for (partition, resources) in std::mem::take(&mut self.staged) {
            let patch = if partitions.contains(&partition) {
                PatchId::Patch(PATCH)
            } else {
                // A partition a mod added to the package definition.
                PatchId::Base
            };
            let id = PartitionId::from_str(&partition).map_err(|e| e.to_string())?;
            let name = id.to_filename(patch);
            let rel = format!("{RUNTIME}/{name}");
            let out = self.output(&rel)?;
            placements.push(placement(&rel));
            self.archives.open_for(&resources)?;
            jobs.push(ArchiveJob {
                partition,
                id,
                patch,
                name,
                out,
                resources,
            });
        }
        let (ctx, archives) = (self.ctx, &self.archives);
        for batch in archive_batches(jobs, ARCHIVE_MEMORY) {
            batch
                .into_par_iter()
                .map(|job| job.run(ctx, archives))
                .collect::<Result<Vec<()>, String>>()?;
        }

        placements.push(self.write_package_definition()?);
        if !self.thumbs.is_empty() {
            placements.push(self.write_thumbs()?);
        }
        Ok(DesiredState {
            placements,
            warnings: self.warnings,
        })
    }

    fn stage_mod(&mut self, m: &InstalledMod) -> Result<(), String> {
        let manifests = options::manifests(m);
        if !manifests.is_empty() {
            for file in manifests {
                self.stage_framework_mod(m, file)?;
            }
            return Ok(());
        }

        let archives: Vec<&ModFile> = m
            .files
            .iter()
            .filter(|f| has_extension(f.rel.file_name(), "rpkg"))
            .collect();
        if archives.is_empty() {
            self.warnings
                .push(tr!("smf-nothing", name = m.name.as_str()));
        }
        for file in archives {
            let partition = archive_partition(&file.rel);
            let package = read_package(&file.src)
                .map_err(|e| format!("`{}`: couldn't read {}: {e}", m.name, file.rel))?;
            let staged = self.staged.entry(partition).or_default();
            for (rrid, info) in package.resources() {
                staged.insert(
                    u64::from(*rrid),
                    Resource::Packaged {
                        archive: file.src.clone(),
                        info: info.clone(),
                    },
                );
            }
        }
        Ok(())
    }

    fn stage_framework_mod(&mut self, m: &InstalledMod, file: &ModFile) -> Result<(), String> {
        let text = fs::read_to_string(&file.src)
            .map_err(|e| format!("`{}`: couldn't read {}: {e}", m.name, file.rel))?;
        let manifest = Manifest::parse(&text).map_err(|e| {
            tr!(
                "smf-bad-manifest",
                name = m.name.as_str(),
                file = file.rel.as_str(),
                error = e.to_string()
            )
        })?;
        let root = file.rel.parent();
        let label = format!("`{}` ({})", m.name, manifest.id);

        let picked = options::picked(m).unwrap_or_else(|e| {
            self.warnings
                .push(tr!("smf-default-options", name = label.as_str(), why = e));
            None
        });
        let active = manifest.active(picked.as_ref(), &self.env, &patchwork_core::i18n::locales());
        for warning in active.warnings {
            self.warnings.push(format!("{label}: {warning}"));
        }
        let v3 = manifest.is_v3();
        for blocker in active.blockers {
            self.errors.push(format!("{label}: {blocker}"));
        }
        let substituted = if v3 {
            self.substitute(&label, m, root.as_ref(), &active.data, &active.values)?
        } else {
            None
        };
        let files = ModFiles::new(substituted.as_ref().unwrap_or(m), root.as_ref());
        let active = active.data;
        self.convert_ahead(&files, &active, v3);
        let mut requirements = Vec::new();
        let mut incompatibilities = Vec::new();
        let mut restore = Vec::new();
        for data in &active {
            for feature in data.unsupported() {
                self.errors.push(tr!(
                    "smf-unsupported-feature",
                    name = label.as_str(),
                    feature = feature.to_string()
                ));
            }
            for plugin in &data.peacock_plugins {
                self.stage_plugin(m, &manifest.id, &label, &files, plugin);
            }
            for folder in &data.content_folders {
                if v3 {
                    self.stage_content3(&label, &files, folder);
                } else {
                    self.stage_content(&label, &files, folder);
                }
            }
            for folder in &data.blobs_folders {
                if let Err(e) = self.stage_blobs(&files, folder, v3) {
                    self.errors
                        .push(format!("{label}: blobs in `{folder}`: {e}"));
                }
            }
            self.package_definition
                .extend(data.packagedefinition.iter().cloned());
            self.thumbs.extend(data.thumbs.iter().cloned());
            self.queue_localisation(&label, data);
            self.queue_string_overrides(&label, data);
            self.stage_lines(&label, data);
            for dependency in &data.dependencies {
                self.stage_dependency(&label, dependency)?;
            }
            requirements.extend(data.requirements.iter().map(|r| r.id().to_owned()));
            incompatibilities.extend(data.incompatibilities.iter().map(|r| r.id().to_owned()));
            restore.extend(data.restore_resources.iter().cloned());
        }
        for file in std::mem::take(&mut self.xml_patches) {
            if let Err(e) = self.apply_xml_patch(&file) {
                self.errors.push(format!("{label}: {}: {e}", file.rel));
            }
        }
        self.apply_entity_patches(&label)?;
        if v3 {
            self.lay_out(&label, &restore)?;
        }
        self.converted.clear();
        self.ids.insert(manifest.id.clone());
        self.checks.push((label, requirements, incompatibilities));
        Ok(())
    }

    /// Makes the substitutions in an SMF 3 mod's text files (see
    /// [`subst`]): those in the content folders of `active` data that are
    /// UTF-8 and not too big to be anything but resources. Each changed one
    /// is written to the build's output, and the mod returned has it there
    /// instead, or `None` if nothing changed. A file whose substitutions
    /// can't be made is left out, with an error.
    fn substitute(
        &mut self,
        label: &str,
        m: &InstalledMod,
        root: Option<&RelPath>,
        active: &[&manifest::ModData],
        values: &serde_json::Map<String, Value>,
    ) -> Result<Option<InstalledMod>, String> {
        const MAX_TEXT: u64 = 16 << 20;
        let prefix = root.map(|r| format!("{r}/")).unwrap_or_default();
        let folders: Vec<String> = active
            .iter()
            .flat_map(|d| &d.content_folders)
            .map(|f| format!("{prefix}{}/", f.trim_matches('/')).to_ascii_lowercase())
            .collect();
        let mut changed = m.clone();
        let mut any = false;
        let mut kept = Vec::with_capacity(m.files.len());
        for file in std::mem::take(&mut changed.files) {
            let rel = file.rel.as_str().to_ascii_lowercase();
            let small = fs::metadata(&file.src).is_ok_and(|md| md.len() <= MAX_TEXT);
            if !small || !folders.iter().any(|f| rel.starts_with(f.as_str())) {
                kept.push(file);
                continue;
            }
            let Ok(text) = fs::read(&file.src).map(String::from_utf8) else {
                kept.push(file);
                continue;
            };
            let Ok(text) = text else {
                kept.push(file);
                continue;
            };
            match subst::substitute(&text, values) {
                Ok(None) => kept.push(file),
                Ok(Some(text)) => {
                    let dst = self.output(&format!(".smf-substituted/{}", self.substituted))?;
                    self.substituted += 1;
                    fs::write(&dst, text).map_err(|e| format!("{}: {e}", dst.display()))?;
                    kept.push(ModFile { src: dst, ..file });
                    any = true;
                }
                Err(e) => {
                    self.errors.push(format!("{label}: {}: {e}", file.rel));
                    any = true;
                }
            }
        }
        changed.files = kept;
        Ok(any.then_some(changed))
    }

    /// Places a Peacock plugin, to be listed in the deploy summary.
    fn stage_plugin(
        &mut self,
        m: &InstalledMod,
        id: &str,
        label: &str,
        files: &ModFiles<'_>,
        plugin: &str,
    ) {
        let rel = plugin.replace('\\', "/");
        let Some(file) = files.get(rel.strip_prefix("./").unwrap_or(&rel)) else {
            self.errors
                .push(format!("{label}: Peacock plugin {plugin} isn't in the mod"));
            return;
        };
        let Some(dst) = peacock::plugin_path(id, plugin) else {
            self.errors.push(format!(
                "{label}: Peacock plugin {plugin} can't be placed under a path made from its id"
            ));
            return;
        };
        if self.server_side.plugins.contains(&dst) {
            return;
        }
        self.plugin_placements.push(Placement {
            dst: Dest::game(RelPath::new(&dst).unwrap()),
            src: m.src(file),
            mod_name: BUILT_BY.to_owned(),
        });
        self.server_side.plugins.push(dst);
    }

    /// Stages a content folder: `<folder>/<partition>/...` holding raw
    /// resources, each with an optional `.meta` or `.meta.json`.
    fn stage_content(&mut self, label: &str, files: &ModFiles<'_>, folder: &str) {
        for (rest, file) in files.under(folder) {
            let mut parts = rest.splitn(2, '/');
            let (Some(partition), Some(_)) = (parts.next(), parts.next()) else {
                continue;
            };
            let name = file.rel.file_name();
            let lower = name.to_ascii_lowercase();
            let Some((stem, extension)) = lower.split_once('.') else {
                continue;
            };
            if extension.ends_with("meta") || extension.ends_with("meta.json") {
                continue;
            }
            if UNSUPPORTED_TYPES.contains(&extension) {
                self.errors.push(tr!(
                    "smf-unsupported-files",
                    name = label.to_string(),
                    extension = extension.to_string()
                ));
                continue;
            }
            let partition = partition.to_ascii_lowercase();
            if PartitionId::from_str(&partition).is_err() {
                self.errors.push(format!(
                    "{label}: {} is in `{partition}`, which isn't a partition like chunk0",
                    file.rel
                ));
                continue;
            }
            let rel = format!("{}/{rest}", folder.trim_matches('/'));
            let special = match extension {
                "unlockables.json" => Some(self.stage_unlockables(file)),
                "repository.json" => Some(self.stage_repository(file)),
                "contract.json" => Some(self.stage_contract(file)),
                "json.patch.json" => Some(self.stage_json_patch(file, &partition)),
                "entity.json" => Some(self.stage_entity(label, file, &partition)),
                "entity.patch.json" => Some(self.queue_entity_patch(file, &partition)),
                "texture.tga" => Some(self.stage_texture(files, &rel, file, stem, &partition)),
                "dlge.json" => Some(self.stage_dialogue(file, &partition, "DLGE")),
                "ditl.json" => Some(self.stage_dialogue(file, &partition, "DITL")),
                "clng.json" => Some(self.stage_dialogue(file, &partition, "CLNG")),
                "material.json" => Some(self.stage_material(file, &partition)),
                "locr.json" => Some(self.stage_locr(file, &partition)),
                _ => None,
            };
            if let Some(result) = special {
                if let Err(e) = result {
                    self.errors.push(format!("{label}: {}: {e}", file.rel));
                }
                continue;
            }
            // Anything else that isn't `<hash>.<TYPE>` is ignored, like SMF does.
            if extension.len() != 4 {
                continue;
            }
            let Some(rrid) = meta::parse_hex_hash(stem) else {
                self.errors.push(format!(
                    "{label}: {} isn't named after a runtime ID",
                    file.rel
                ));
                continue;
            };
            let meta = match read_meta(files, &rel) {
                Ok(meta) => meta,
                Err(e) => {
                    self.errors.push(format!("{label}: {e}"));
                    continue;
                }
            };
            let resource_type = match &meta {
                Some(meta) => meta.resource_type.clone(),
                None => name[stem.len() + 1..].to_ascii_uppercase(),
            };
            self.staged.entry(partition).or_default().insert(
                u64::from(rrid),
                Resource::File {
                    path: file.src.clone(),
                    resource_type,
                    meta,
                },
            );
        }
    }

    /// Stages an SMF 3 content folder, which holds files at any depth, in no
    /// partition until the mod's laid out (see [`Build::lay_out`]).
    fn stage_content3(&mut self, label: &str, files: &ModFiles<'_>, folder: &str) {
        for (rest, file) in files.under(folder) {
            let name = file.rel.file_name();
            let lower = name.to_ascii_lowercase();
            if [".meta", ".meta.json", ".metadata.json"]
                .iter()
                .any(|e| lower.ends_with(e))
            {
                continue;
            }
            if let Some(extension) = UNSUPPORTED_TYPES3
                .iter()
                .find(|e| ends_with_type(&lower, e))
            {
                self.errors.push(tr!(
                    "smf-unsupported-files",
                    name = label.to_string(),
                    extension = (*extension).to_string()
                ));
                continue;
            }
            let rel = format!("{}/{rest}", folder.trim_matches('/'));
            // A texture's image is converted with its `.texture.json`.
            if let Some(kind) = texture::ImageKind::ALL
                .into_iter()
                .find(|k| ends_with_type(&lower, k.file_type()))
            {
                let settings =
                    format!("{}texture.json", &rel[..rel.len() - kind.file_type().len()]);
                if files.get(&settings).is_none() {
                    self.errors.push(format!(
                        "{label}: {}: the texture has no .texture.json next to it",
                        file.rel
                    ));
                }
                continue;
            }
            let special = SPECIAL_TYPES3.iter().find(|e| ends_with_type(&lower, e));
            let result = match special.copied() {
                Some("unlockables.json") => self.stage_unlockables(file),
                Some("repository.json") => self.stage_repository(file),
                Some("contract.json") => self.stage_contract(file),
                Some("entity.json") => self.stage_entity(label, file, UNPLACED),
                Some("entity.patch.json") => self.queue_entity_patch(file, UNPLACED),
                Some("dlge.json") => self.stage_dialogue(file, UNPLACED, "DLGE"),
                Some("ditl.json") => self.stage_dialogue(file, UNPLACED, "DITL"),
                Some("clng.json") => self.stage_dialogue(file, UNPLACED, "CLNG"),
                Some("material.json") => self.stage_material(file, UNPLACED),
                Some("locr.json") => self.stage_locr(file, UNPLACED),
                Some("json.patch.json") => self.stage_json_patch3(file),
                Some("localisation.patch.json") => self.queue_locr_patch(label, file),
                Some("texture.json") => self.stage_texture3(files, &rel, file),
                Some("aspect.entity.json") => self.stage_aspect(file),
                Some("material.entity.json") => self.stage_material_entity(file),
                Some("sounddefs.json") => self.stage_sound_defs(file, false),
                Some("sounddefs.patch.json") => self.stage_sound_defs(file, true),
                Some("xmlb.patch.xml") => {
                    self.xml_patches.push(file.clone());
                    Ok(())
                }
                _ => self.stage_raw3(files, &rel, file),
            };
            if let Err(e) = result {
                self.errors.push(format!("{label}: {}: {e}", file.rel));
            }
        }
    }

    /// Stages a raw resource from an SMF 3 mod: `<anything>.<TYPE>` with a
    /// `.metadata.json` giving its runtime ID, or `<runtime ID>.<TYPE>` with
    /// an optional SMF 2 style meta file. Other files are ignored, as in
    /// SMF 2 mods.
    fn stage_raw3(
        &mut self,
        files: &ModFiles<'_>,
        rel: &str,
        file: &ModFile,
    ) -> Result<(), String> {
        let name = file.rel.file_name();
        let Some((stem, extension)) = name.rsplit_once('.') else {
            return Ok(());
        };
        if let Some(metadata) = files.get(&format!("{rel}.metadata.json")) {
            let text =
                fs::read_to_string(&metadata.src).map_err(|e| format!("{}: {e}", metadata.rel))?;
            let (rrid, meta) =
                Meta::from_metadata(&text).map_err(|e| format!("{}: {e}", metadata.rel))?;
            let resource_type = meta.resource_type.clone();
            self.stage(
                UNPLACED,
                u64::from(rrid),
                Resource::File {
                    path: file.src.clone(),
                    resource_type,
                    meta: Some(meta),
                },
            );
            return Ok(());
        }
        // A file like `<runtime ID>.SDEF.JSON` is some tool's JSON form of
        // a resource, not a raw one; SMF 3 has its own special types for
        // those, so it's ignored, like other files.
        if extension.len() != 4 || (stem.contains('.') && extension.eq_ignore_ascii_case("json")) {
            return Ok(());
        }
        let rrid = meta::parse_hex_hash(stem)
            .ok_or("isn't named after a runtime ID, and has no .metadata.json to say what it is")?;
        let meta = read_meta(files, rel)?;
        let resource_type = match &meta {
            Some(meta) => meta.resource_type.clone(),
            None => extension.to_ascii_uppercase(),
        };
        self.stage(
            UNPLACED,
            u64::from(rrid),
            Resource::File {
                path: file.src.clone(),
                resource_type,
                meta,
            },
        );
        Ok(())
    }

    /// Puts the current SMF 3 mod's resources in partitions (see
    /// [`layout::place`]), then copies in whatever each can't see from where
    /// it went: another version of the resource that's staged, otherwise
    /// the game's. A resource a game patch deleted is only brought back if
    /// the mod asks for it (or something it asked for references it), as
    /// `restoreResources` does in SMF 3.
    fn lay_out(&mut self, label: &str, restore: &[String]) -> Result<(), String> {
        let mut added = self.staged.remove(UNPLACED).unwrap_or_default();
        if added.is_empty() && restore.is_empty() {
            return Ok(());
        }
        if self.tree.is_none() {
            self.tree = Some(layout::Tree::parse(
                &self.read_original(PACKAGE_DEFINITION)?,
            ));
        }
        self.game()?;
        let game = self.game.as_ref().unwrap();

        let mut restorable = HashSet::new();
        for id in restore {
            let rrid = meta::parse_hash(id);
            let hash = u64::from(rrid);
            restorable.insert(hash);
            if added.contains_key(&hash) || !game.homes(rrid).is_empty() {
                continue;
            }
            match game.latest(rrid) {
                Some((archive, info)) => {
                    added.insert(
                        hash,
                        Resource::Packaged {
                            archive: archive.path.clone(),
                            info: info.clone(),
                        },
                    );
                }
                None => self.warnings.push(tr!(
                    "smf3-restore-missing",
                    name = label.to_string(),
                    id = id.clone()
                )),
            }
        }

        let tree = self.tree.as_ref().unwrap();
        let staged = &self.staged;
        let homes = |hash: u64| {
            let mut found: Vec<String> = staged
                .iter()
                .filter(|(_, resources)| resources.contains_key(&hash))
                .map(|(partition, _)| partition.clone())
                .collect();
            for home in game.homes(RuntimeResourceID::from(hash)) {
                if !found.contains(&home) {
                    found.push(home);
                }
            }
            found
        };
        let references: BTreeMap<u64, Vec<u64>> = added
            .iter()
            .map(|(&hash, resource)| (hash, references_of(resource)))
            .collect();
        let uses = |hash: u64| match staged.values().find_map(|s| s.get(&hash)) {
            Some(resource) => references_of(resource),
            None => game
                .live(RuntimeResourceID::from(hash))
                .map(|(_, info)| info_references(info))
                .unwrap_or_default(),
        };
        let placed = layout::place(tree, &references, homes, uses);

        let mut queue = Vec::new();
        for (hash, partitions) in placed {
            let resource = &added[&hash];
            for partition in partitions {
                self.staged
                    .entry(partition.clone())
                    .or_default()
                    .insert(hash, resource.clone());
                queue.push((partition, hash, hash));
            }
        }
        // How much each partition has had copied in for this mod.
        let mut copied: HashMap<String, u64> = HashMap::new();

        // What placed resources can't see, copied in with them. A reference
        // the game's own version of a resource already has that can't be
        // found isn't the mod's doing, so it isn't warned about.
        let mut missing = BTreeMap::new();
        let mut deleted = BTreeMap::new();
        let inherited = |hash: u64, reference: u64| {
            game.latest(RuntimeResourceID::from(hash))
                .is_some_and(|(_, info)| {
                    info.references()
                        .iter()
                        .any(|(r, _)| u64::from(*r) == reference)
                })
        };
        while let Some((partition, hash, origin)) = queue.pop() {
            let resource = &self.staged[&partition][&hash];
            let restoring = restorable.contains(&hash);
            for reference in references_of(resource) {
                let rrid = RuntimeResourceID::from(reference);
                let homes = game.homes(rrid);
                let visible = tree.ancestors(&partition).into_iter().any(|p| {
                    homes.iter().any(|h| h == p)
                        || self
                            .staged
                            .get(p)
                            .is_some_and(|s| s.contains_key(&reference))
                });
                if visible {
                    continue;
                }
                let copy = match self.staged.values().find_map(|s| s.get(&reference)) {
                    Some(resource) => resource.clone(),
                    None => {
                        let found = match game.live(rrid) {
                            Some(found) => Some(found),
                            None if restoring || restorable.contains(&reference) => {
                                game.latest(rrid)
                            }
                            None if inherited(hash, reference) => continue,
                            None => {
                                if game.latest(rrid).is_some() {
                                    deleted.insert(reference, ());
                                } else {
                                    missing.insert(reference, ());
                                }
                                continue;
                            }
                        };
                        let Some((archive, info)) = found else {
                            if !inherited(hash, reference) {
                                missing.insert(reference, ());
                            }
                            continue;
                        };
                        if restoring {
                            restorable.insert(reference);
                        }
                        Resource::Packaged {
                            archive: archive.path.clone(),
                            info: info.clone(),
                        }
                    }
                };
                let total = copied.entry(partition.clone()).or_default();
                *total += copy.size_hint();
                if *total > copy_limit() {
                    return Err(tr!(
                        "smf3-too-much-copied",
                        name = label.to_string(),
                        partition = partition.clone(),
                        resource = format!("{origin:016X}"),
                        limit = format!("{} MiB", copy_limit() >> 20)
                    ));
                }
                self.staged
                    .entry(partition.clone())
                    .or_default()
                    .insert(reference, copy);
                queue.push((partition.clone(), reference, origin));
            }
        }
        for (key, found) in [
            ("smf3-missing-references", missing),
            ("smf3-deleted-references", deleted),
        ] {
            if found.is_empty() {
                continue;
            }
            let mut examples: Vec<String> =
                found.keys().take(3).map(|h| format!("{h:016X}")).collect();
            if found.len() > 3 {
                examples.push("…".to_owned());
            }
            self.warnings.push(tr!(
                key,
                name = label.to_string(),
                count = found.len(),
                examples = examples.join(", ")
            ));
        }
        Ok(())
    }

    /// Copies what a resource depends on into a partition, without replacing
    /// anything already staged there. Like SMF (which hands it to rpkg-cli
    /// as a filter), a dependency can list several resources, separated by
    /// commas.
    fn stage_dependency(&mut self, label: &str, dependency: &Dependency) -> Result<(), String> {
        for id in dependency.runtime_id().split(',').map(str::trim) {
            let Some(rrid) = meta::parse_hex_hash(id) else {
                self.errors
                    .push(format!("{label}: dependency `{id}` isn't a runtime ID"));
                continue;
            };
            let found: Vec<_> = self
                .game()?
                .dependencies(rrid, dependency.includes_chunk1())
                .into_iter()
                .map(|(archive, info)| (archive.path.clone(), info.clone()))
                .collect();
            if found.is_empty() {
                self.warnings.push(format!(
                    "{label}: the game has nothing to copy for dependency {id}"
                ));
            }
            let staged = self
                .staged
                .entry(format!("chunk{}", dependency.to_chunk()))
                .or_default();
            for (archive, info) in found {
                staged
                    .entry(u64::from(*info.rrid()))
                    .or_insert(Resource::Packaged { archive, info });
            }
        }
        Ok(())
    }

    fn game(&mut self) -> Result<&GameIndex, String> {
        if self.game.is_none() {
            self.ctx.reporter.report(Event::Building {
                step: "an index of the game's archives".to_owned(),
            });
            self.game = Some(GameIndex::load(&self.ctx.game)?);
        }
        Ok(self.game.as_ref().unwrap())
    }

    /// The version of a resource staged for `partition`. One for an SMF 3
    /// mod that's not laid out yet is staged in no partition, or in any.
    fn staged_in(&self, partition: &str, hash: u64) -> Option<&Resource> {
        let here = self.staged.get(partition).and_then(|s| s.get(&hash));
        if partition != UNPLACED {
            return here;
        }
        here.or_else(|| self.staged.values().find_map(|s| s.get(&hash)))
    }

    /// The current version of a resource for `partition`: what's staged
    /// there, otherwise the game's.
    fn current(&mut self, partition: &str, hash: u64) -> Result<Option<Loaded>, String> {
        if let Some(resource) = self.staged_in(partition, hash) {
            let resource = resource.clone();
            return self.archives.load(&resource).map(Some);
        }
        match self.game()?.latest(RuntimeResourceID::from(hash)) {
            Some((archive, info)) => resource::load_packaged(&archive.package, info)
                .map(Some)
                .map_err(|e| format!("{}: {e}", archive.path.display())),
            None => Ok(None),
        }
    }

    /// Adds the current version of `hash` in `partition` to `key`, as
    /// [`cache::Key::resource`] would, or says there's none. A resource
    /// copied unchanged from an archive (the game's, or a mod's `.rpkg`) is
    /// known by where it sits in it, and only read if that's new.
    fn key_current(
        &mut self,
        key: &mut cache::Key,
        partition: &str,
        hash: u64,
    ) -> Result<bool, String> {
        let located = match self.staged_in(partition, hash) {
            Some(Resource::Packaged { archive, info }) => Some((archive.clone(), info.clone())),
            Some(_) => None,
            None => match self.game()?.latest(RuntimeResourceID::from(hash)) {
                Some((archive, info)) => Some((archive.path.clone(), info.clone())),
                None => return Ok(false),
            },
        };
        if let Some(location) = located
            .as_ref()
            .and_then(|(archive, info)| reuse::location(hash, archive, info))
        {
            let cache = self.ctx.cache;
            key.located(cache, hash, &location, || {
                self.current_game(partition, hash)
            })?;
            return Ok(true);
        }
        match self.current(partition, hash)? {
            Some(loaded) => {
                key.resource(hash, &loaded);
                Ok(true)
            }
            None => Ok(false),
        }
    }

    /// [`Build::current`] for a resource the game is sure to have.
    fn current_game(&mut self, partition: &str, hash: u64) -> Result<Loaded, String> {
        self.current(partition, hash)?
            .ok_or_else(|| format!("the game has no {hash:016X}"))
    }

    fn stage_built(&mut self, partition: &str, hash: u64, loaded: Loaded) {
        self.stage(partition, hash, Resource::Built(loaded));
    }

    fn stage(&mut self, partition: &str, hash: u64, resource: Resource) {
        self.staged
            .entry(partition.to_owned())
            .or_default()
            .insert(hash, resource);
    }

    fn stage_unlockables(&mut self, file: &ModFile) -> Result<(), String> {
        let patch = read_json(file)?;
        let current = self.current_game(BASE, json::UNLOCKABLES)?;
        let data = json::merge_unlockables(&current.data, patch)?;
        self.stage_built(BASE, json::UNLOCKABLES, current.with_data(data));
        Ok(())
    }

    fn stage_repository(&mut self, file: &ModFile) -> Result<(), String> {
        let patch = read_json(file)?;
        let current = self.current_game(BASE, json::REPOSITORY)?;
        let (data, references) = json::merge_repository(&current.data, patch)?;
        let mut repository = current.with_data(data);
        for reference in references {
            repository
                .header
                .reference(reference, json::LOOKUP_REFERENCE);
        }
        self.stage_built(BASE, json::REPOSITORY, repository);
        Ok(())
    }

    /// Adds a contract (or replaces one of the game's), listing it in the
    /// contracts ORES under a hash of its id.
    fn stage_contract(&mut self, file: &ModFile) -> Result<(), String> {
        let contract = read_json(file)?;
        let id = contract
            .pointer("/Metadata/Id")
            .and_then(Value::as_str)
            .ok_or("the contract has no Metadata.Id")?
            .to_owned();
        let contracts = self.current_game(BASE, json::CONTRACTS)?;
        let Ores::Hashes(mut entries) = Ores::parse(&contracts.data)? else {
            return Err("the contracts ORES isn't a list of hashes".to_owned());
        };
        let hash = match entries.iter().find(|(_, path)| *path == id) {
            Some((hash, _)) => *hash,
            None => {
                let hash = u64::from(json::contract_hash(&id));
                entries.push((hash, id.clone()));
                let mut contracts = contracts.with_data(Ores::Hashes(entries).serialize());
                contracts
                    .header
                    .reference(RuntimeResourceID::from(hash), json::LOOKUP_REFERENCE);
                self.stage_built(BASE, json::CONTRACTS, contracts);
                hash
            }
        };
        if let Some(destination) = Destination::of_contract(&contract, &id) {
            self.destinations.push(destination);
        }
        let data = json::to_bytes(&contract);
        self.server_side.contracts.insert(id, contract);
        let loaded = match self.current(BASE, hash)? {
            Some(existing) => existing.with_data(data),
            None => Loaded {
                resource_type: "JSON".to_owned(),
                header: Header::default_for(data.len() as u32),
                data,
            },
        };
        self.stage_built(BASE, hash, loaded);
        Ok(())
    }

    fn stage_json_patch(&mut self, file: &ModFile, partition: &str) -> Result<(), String> {
        let patch = read_json(file)?;
        let target = patch
            .get("file")
            .and_then(Value::as_str)
            .ok_or("the patch has no `file`")?;
        let resource_type = patch.get("type").and_then(Value::as_str).unwrap_or("JSON");
        let operations = patch
            .get("patch")
            .cloned()
            .ok_or("the patch has no `patch`")?;
        self.patch_json(partition, target, Some(resource_type), operations)
    }

    /// An SMF 3 `JSON.patch.json`, which names the resource it patches by
    /// `id` and leaves its type to be the patched resource's own. Like an
    /// `unlockables.json`, a patch to one of the lookup tables stays in
    /// chunk0; anything else is laid out with the rest of the mod.
    fn stage_json_patch3(&mut self, file: &ModFile) -> Result<(), String> {
        let patch = read_json(file)?;
        let target = patch
            .get("id")
            .and_then(Value::as_str)
            .ok_or("the patch has no `id`")?;
        let operations = patch
            .get("patch")
            .cloned()
            .ok_or("the patch has no `patch`")?;
        let hash = u64::from(meta::parse_hash(target));
        let partition = if [json::UNLOCKABLES, json::REPOSITORY, json::CONTRACTS].contains(&hash) {
            BASE
        } else {
            UNPLACED
        };
        self.patch_json(partition, target, None, operations)
    }

    /// Applies an RFC 6902 patch to the current version of `target`, as a
    /// resource of `resource_type` (or of its own type).
    fn patch_json(
        &mut self,
        partition: &str,
        target: &str,
        resource_type: Option<&str>,
        operations: Value,
    ) -> Result<(), String> {
        let hash = u64::from(meta::parse_hash(target));
        let current = self
            .current(partition, hash)?
            .ok_or_else(|| format!("the game has no {target} to patch"))?;
        let resource_type = resource_type.unwrap_or(&current.resource_type).to_owned();
        let data = json::apply_patch(&resource_type, &current.data, operations)?;
        self.note_patched_contract(hash, &data)?;
        self.stage_built(partition, hash, current.with_data(data));
        Ok(())
    }

    /// Peacock serves contracts itself, so it has to hear about patches to
    /// them too.
    fn note_patched_contract(&mut self, hash: u64, data: &[u8]) -> Result<(), String> {
        let Some(contracts) = self.current(BASE, json::CONTRACTS)? else {
            return Ok(());
        };
        let Ores::Hashes(entries) = Ores::parse(&contracts.data)? else {
            return Ok(());
        };
        if entries.iter().any(|(entry, _)| *entry == hash) {
            let contract = json::parse(data)?;
            if let Some(id) = contract.pointer("/Metadata/Id").and_then(Value::as_str) {
                let id = id.to_owned();
                self.server_side.contracts.insert(id, contract);
            }
        }
        Ok(())
    }

    fn stage_entity(&mut self, label: &str, file: &ModFile, partition: &str) -> Result<(), String> {
        let built = match self.converted.remove(&file.src) {
            Some(built) => built?,
            None => {
                let conversion = Conversion::entity(&file.src)?;
                self.cached(&conversion.key(), &conversion.step(file), |cancel| {
                    conversion.make(cancel)
                })?
            }
        };
        self.stage_all_built(label, &file.rel, partition, built);
        Ok(())
    }

    /// Converts the whole entities and textures in a mod's active content
    /// side by side, ahead of staging it. They're made from the mod's own
    /// files alone, so it doesn't matter what's staged before them; staging
    /// takes them from [`Build::converted`] in the usual order.
    fn convert_ahead(&mut self, files: &ModFiles<'_>, active: &[&manifest::ModData], v3: bool) {
        let mut jobs: Vec<(&ModFile, Ahead)> = Vec::new();
        let mut seen = HashSet::new();
        for data in active {
            for folder in &data.content_folders {
                for (rest, file) in files.under(folder) {
                    let lower = file.rel.file_name().to_ascii_lowercase();
                    if v3 {
                        // SMF 3 mods' content can be at any depth, and their
                        // textures aren't TGA.
                        let ahead = if is_whole_entity3(&lower) {
                            Ahead::Entity
                        } else if ends_with_type(&lower, "texture.json") {
                            let rel = format!("{}/{rest}", folder.trim_matches('/'));
                            let Some((image, kind)) = texture_image(files, &rel) else {
                                continue;
                            };
                            Ahead::Texture3 {
                                image: image.src.clone(),
                                kind,
                            }
                        } else {
                            continue;
                        };
                        if seen.insert(&file.src) {
                            jobs.push((file, ahead));
                        }
                        continue;
                    }
                    if rest.split('/').count() < 2 {
                        continue;
                    }
                    let ahead = match lower.split_once('.') {
                        Some((_, "entity.json")) => Ahead::Entity,
                        Some((stem, "texture.tga")) => {
                            let Some((text, texd)) = texture::parse_name(stem) else {
                                continue;
                            };
                            let rel = format!("{}/{rest}", folder.trim_matches('/'));
                            let Some(meta) = files.get(&format!("{rel}.meta")) else {
                                continue;
                            };
                            Ahead::Texture {
                                meta: meta.src.clone(),
                                text,
                                texd,
                            }
                        }
                        _ => continue,
                    };
                    if seen.insert(&file.src) {
                        jobs.push((file, ahead));
                    }
                }
            }
        }
        if jobs.is_empty() {
            return;
        }
        let (cache_dir, reporter, cancel) = (self.ctx.cache, self.ctx.reporter, self.ctx.cancel);
        let made = parallel::run_bounded(
            jobs,
            |(file, ahead)| {
                let size = |path: &Path| fs::metadata(path).map_or(0, |m| m.len());
                let size = size(&file.src)
                    + match ahead {
                        Ahead::Texture { meta, .. } => size(meta),
                        Ahead::Texture3 { image, .. } => size(image),
                        Ahead::Entity => 0,
                    };
                match ahead {
                    Ahead::Entity => entity_weight(size),
                    Ahead::Texture { .. } | Ahead::Texture3 { .. } => texture_weight(size),
                }
            },
            parallel::Limit::System,
            |(file, ahead)| {
                // A file that can't be read is left to staging to report.
                let conversion = match ahead {
                    Ahead::Entity => Conversion::entity(&file.src).ok(),
                    Ahead::Texture { meta, text, texd } => {
                        Conversion::texture(&file.src, &meta, text, texd).ok()
                    }
                    Ahead::Texture3 { image, kind } => {
                        Conversion::texture3(&file.src, &image, kind).ok()
                    }
                }?;
                let key = conversion.key();
                if let Some(kept) = cache::get(cache_dir, &key) {
                    return Some((file.src.clone(), Ok(kept)));
                }
                if let Err(e) = stop_if_cancelled(cancel) {
                    return Some((file.src.clone(), Err(e)));
                }
                reporter.report(Event::Building {
                    step: conversion.step(file),
                });
                let kept = conversion.make(cancel);
                if let Ok(kept) = &kept {
                    cache::put(cache_dir, &key, kept);
                }
                Some((file.src.clone(), kept))
            },
        );
        self.converted.extend(made.into_iter().flatten());
    }

    /// Stages what a conversion made, warning about any enum names in it
    /// the game doesn't have.
    fn stage_all_built(&mut self, label: &str, file: &RelPath, partition: &str, kept: cache::Kept) {
        for entity::UnknownName {
            enum_type,
            name,
            zero,
        } in kept.unknown
        {
            self.warnings.push(tr!(
                "smf-unknown-enum",
                name = label.to_string(),
                file = file.to_string(),
                value = name,
                type = enum_type,
                zero = zero.unwrap_or_else(|| "0".to_owned())
            ));
        }
        for (hash, packed) in kept.resources {
            self.stage(partition, hash, Resource::Packed(packed));
        }
    }

    /// What `make` makes, or what it made last time from the same `key`
    /// if that's in the cache. `step` is the progress shown while making.
    fn cached(
        &self,
        key: &cache::Key,
        step: &str,
        make: impl FnOnce(&Cancel) -> Result<cache::Kept, String>,
    ) -> Result<cache::Kept, String> {
        if let Some(kept) = cache::get(self.ctx.cache, key) {
            return Ok(kept);
        }
        stop_if_cancelled(self.ctx.cancel)?;
        self.ctx.reporter.report(Event::Building {
            step: step.to_owned(),
        });
        let kept = make(self.ctx.cancel)?;
        cache::put(self.ctx.cache, key, &kept);
        Ok(kept)
    }

    fn queue_entity_patch(&mut self, file: &ModFile, partition: &str) -> Result<(), String> {
        let data = fs::read(&file.src).map_err(|e| e.to_string())?;
        let patch = entity::parse_patch(&data)?;
        self.entity_patches.push(EntityPatch {
            partition: partition.to_owned(),
            factory: patch.factory(),
            blueprint: patch.blueprint(),
            file: file.rel.clone(),
            source: data,
        });
        Ok(())
    }

    /// Applies the current mod's entity patches, in order, to the current
    /// version of each entity. Converting an entity is slow, so each is
    /// converted once for all its patches, and the entities that aren't in
    /// the cache are converted side by side, as many at once as memory
    /// allows (see [`parallel::Limit::System`]).
    fn apply_entity_patches(&mut self, label: &str) -> Result<(), String> {
        let mut groups: Vec<Vec<EntityPatch>> = Vec::new();
        for patch in std::mem::take(&mut self.entity_patches) {
            let group = groups.iter_mut().find(|g| {
                let first = &g[0];
                (&first.partition, first.factory, first.blueprint)
                    == (&patch.partition, patch.factory, patch.blueprint)
            });
            match group {
                Some(group) => group.push(patch),
                None => groups.push(vec![patch]),
            }
        }
        let total = groups.len();
        let done = AtomicUsize::new(0);
        let mut pending: Vec<PendingEntity> = Vec::new();
        for group in groups {
            let first = &group[0];
            let (partition, factory_hash, blueprint_hash) =
                (first.partition.clone(), first.factory, first.blueprint);
            // Unlikely, but if an entity shares a resource with one still to
            // be converted, that one goes first, as it would one at a time.
            if pending.iter().any(|p| {
                p.partition == partition
                    && [p.factory, p.blueprint]
                        .iter()
                        .any(|h| [factory_hash, blueprint_hash].contains(h))
            }) {
                self.convert_entities(label, std::mem::take(&mut pending), &done, total);
            }
            // The key's worked out first, without reading the game's TEMP
            // and TBLU if they're as they were: loading and hashing them
            // took most of a build whose conversions were all cached.
            let mut key = cache::Key::new("entity patch");
            let mut missing = None;
            for (kind, hash) in [("TEMP", factory_hash), ("TBLU", blueprint_hash)] {
                if missing.is_none() && !self.key_current(&mut key, &partition, hash)? {
                    missing = Some((kind, hash));
                }
            }
            if let Some((missing, hash)) = missing {
                self.errors.push(format!(
                    "{label}: {}: the game has no {missing} {hash:016X} to patch",
                    group[0].file
                ));
                continue;
            }
            for patch in &group {
                key.field(&patch.source);
            }
            let first_file = group[0].file.clone();
            if let Some(kept) = cache::get(self.ctx.cache, &key) {
                done.fetch_add(1, Ordering::Relaxed);
                self.stage_all_built(label, &first_file, &partition, kept);
                continue;
            }
            let (factory, factory_size) = self.input(&partition, factory_hash)?;
            let (blueprint, blueprint_size) = self.input(&partition, blueprint_hash)?;
            pending.push(PendingEntity {
                partition,
                factory: factory_hash,
                blueprint: blueprint_hash,
                key,
                group,
                inputs: (factory, blueprint),
                size: factory_size + blueprint_size,
            });
        }
        self.convert_entities(label, pending, &done, total);
        Ok(())
    }

    /// Where the current version of a resource the game is sure to have is,
    /// to load it later with [`Build::convert_entities`], and about how
    /// large it is.
    fn input(&mut self, partition: &str, hash: u64) -> Result<(Input, u64), String> {
        if let Some(resource) = self.staged_in(partition, hash) {
            let resource = resource.clone();
            self.archives.open_one(&resource)?;
            let size = resource.raw_size();
            return Ok((Input::Staged(resource), size));
        }
        let rrid = RuntimeResourceID::from(hash);
        let (_, info) = self
            .game()?
            .latest(rrid)
            .ok_or_else(|| format!("the game has no {hash:016X}"))?;
        Ok((Input::Game(rrid), u64::from(info.size())))
    }

    /// Converts patched entities that weren't in the cache, side by side,
    /// and stages them in order.
    ///
    /// What comes out isn't the same byte for byte from one run to the
    /// next, though it means the same: glacier-bin1 numbers pointers by
    /// their heap addresses, so the layout depends on what else has been
    /// allocated. One at a time it only looked like it was.
    fn convert_entities(
        &mut self,
        label: &str,
        pending: Vec<PendingEntity>,
        done: &AtomicUsize,
        total: usize,
    ) {
        let (cache_dir, reporter, cancel) = (self.ctx.cache, self.ctx.reporter, self.ctx.cancel);
        let (archives, game) = (&self.archives, self.game.as_ref());
        let load = |input: &Input| match input {
            Input::Staged(resource) => archives.load_open(resource),
            Input::Game(rrid) => {
                let (archive, info) = game
                    .and_then(|game| game.latest(*rrid))
                    .ok_or_else(|| format!("the game has no {:016X}", u64::from(*rrid)))?;
                resource::load_packaged(&archive.package, info)
                    .map_err(|e| format!("{}: {e}", archive.path.display()))
            }
        };
        let staging: Vec<_> = pending
            .iter()
            .map(|p| (p.partition.clone(), p.group[0].file.clone()))
            .collect();
        let built = parallel::run_bounded(
            pending,
            |p| entity_weight(p.size),
            parallel::Limit::System,
            |p| {
                let PendingEntity {
                    factory,
                    blueprint,
                    key,
                    group,
                    inputs,
                    ..
                } = p;
                stop_if_cancelled(cancel)?;
                let i = done.fetch_add(1, Ordering::Relaxed) + 1;
                reporter.report(Event::Building {
                    step: format!("entity {factory:016X} ({i}/{total})"),
                });
                let (factory_data, blueprint_data) = (load(&inputs.0)?, load(&inputs.1)?);
                let kept = worker::Job::Patch {
                    factory: (factory, factory_data),
                    blueprint: (blueprint, blueprint_data),
                    patches: group
                        .into_iter()
                        .map(|patch| (patch.file.to_string(), patch.source))
                        .collect(),
                }
                .run(cancel)?;
                cache::put(cache_dir, &key, &kept);
                Ok::<_, String>(kept)
            },
        );
        for ((partition, first_file), built) in staging.into_iter().zip(built) {
            match built {
                Ok(built) => self.stage_all_built(label, &first_file, &partition, built),
                Err(e) => self.errors.push(format!("{label}: {e}")),
            }
        }
    }

    fn queue_localisation(&mut self, label: &str, data: &manifest::ModData) {
        let strings = match data.localisation() {
            Ok(strings) => strings,
            Err(e) => {
                self.errors.push(format!("{label}: {e}"));
                return;
            }
        };
        for s in strings {
            let Some(language) = locr::language(&s.language) else {
                self.errors.push(format!(
                    "{label}: `localisation` has strings for `{}`, which isn't a language the game has",
                    s.language
                ));
                continue;
            };
            self.queue_string(StringOverride {
                label: label.to_owned(),
                feature: LOCALISATION,
                locr: locr::MOD_STRINGS,
                language,
                hash: locr::name_hash(&s.key),
                text: s.text,
            });
        }
    }

    /// Queues a change to a string. Like SMF, English strings are the
    /// fallback language's too.
    fn queue_string(&mut self, string: StringOverride) {
        if string.language == locr::ENGLISH {
            self.string_overrides.push(StringOverride {
                label: string.label.clone(),
                feature: string.feature,
                locr: string.locr,
                language: locr::FALLBACK,
                hash: string.hash,
                text: string.text.clone(),
            });
        }
        self.string_overrides.push(string);
    }

    /// Stages `localisedLines`: each a LINE resource naming a string. Like
    /// SMF's, they go in chunk0 and don't say what memory they need.
    fn stage_lines(&mut self, label: &str, data: &manifest::ModData) {
        let lines = match data.localised_lines() {
            Ok(lines) => lines,
            Err(e) => {
                self.errors.push(format!("{label}: {e}"));
                return;
            }
        };
        for (line, name) in lines {
            let data = locr::line(&name);
            let header = Header {
                references: vec![(RuntimeResourceID::from(locr::MOD_STRINGS), LINE_REFERENCE)],
                compressed: false,
                system_memory: u32::MAX,
                ..Header::default_for(data.len() as u32)
            };
            self.stage_built(
                BASE,
                u64::from(meta::parse_hash(&line)),
                Loaded {
                    resource_type: "LINE".to_owned(),
                    header,
                    data,
                },
            );
        }
    }

    fn queue_string_overrides(&mut self, label: &str, data: &manifest::ModData) {
        let overrides = match data.localisation_overrides() {
            Ok(overrides) => overrides,
            Err(e) => {
                self.errors.push(format!("{label}: {e}"));
                return;
            }
        };
        for o in overrides {
            let Some(language) = locr::language(&o.language) else {
                self.errors.push(format!(
                    "{label}: `localisationOverrides` has strings for `{}`, which isn't a language the game has",
                    o.language
                ));
                continue;
            };
            self.queue_string(StringOverride {
                label: label.to_owned(),
                feature: LOCALISATION_OVERRIDES,
                locr: u64::from(meta::parse_hash(&o.locr)),
                language,
                hash: locr::string_hash(&o.key),
                text: o.text,
            });
        }
    }

    /// Queues an SMF 3 `localisation.patch.json`: strings set in one LOCR,
    /// `lines` giving each string's text by language, as the manifest's
    /// `localisation` does. Its docs show them the other way round (by
    /// language, then string), so that's taken too when every key is a
    /// language. As in the manifest, a null text is the first one given,
    /// and languages the game hasn't are left out. Applied like
    /// `localisationOverrides`.
    fn queue_locr_patch(&mut self, label: &str, file: &ModFile) -> Result<(), String> {
        let patch = read_json(file)?;
        let target = patch
            .get("id")
            .and_then(Value::as_str)
            .ok_or("the patch has no `id`")?;
        let locr = u64::from(meta::parse_hash(target));
        let Some(Value::Object(lines)) = patch.get("lines") else {
            return Err("the patch has no `lines` object".to_owned());
        };
        let by_language = !lines.is_empty() && lines.keys().all(|k| locr::language(k).is_some());
        let mut strings = Vec::new();
        for (outer, inner) in lines {
            let Value::Object(inner) = inner else {
                return Err(format!("`lines`.`{outer}` isn't an object"));
            };
            let first = inner.values().find(|t| !t.is_null());
            for (key, text) in inner {
                let text = match (text, first) {
                    (Value::String(text), _) => text,
                    (Value::Null, Some(Value::String(first))) if !by_language => first,
                    (Value::Null, None) if !by_language => continue,
                    _ => return Err(format!("`lines`.`{outer}`.`{key}` isn't a string")),
                };
                let (language, key) = if by_language {
                    (outer, key)
                } else {
                    (key, outer)
                };
                // Languages the game hasn't are left out, as SMF 3 does.
                let Some(index) = locr::language(language) else {
                    continue;
                };
                strings.push((index, locr::string_hash(key), text.clone()));
            }
        }
        for (language, hash, text) in strings {
            self.queue_string(StringOverride {
                label: label.to_owned(),
                feature: LOCALISATION_PATCH,
                locr,
                language,
                hash,
                text,
            });
        }
        Ok(())
    }

    /// Applies every mod's changes to localised strings, in load order, to
    /// the current version of each LOCR. Each is staged in the partition
    /// its current version is in.
    fn apply_string_overrides(&mut self) -> Result<(), String> {
        let mut strings = std::mem::take(&mut self.string_overrides);
        strings.sort_by_key(|o| o.feature != LOCALISATION);
        let mut by_locr: Vec<(u64, Vec<StringOverride>)> = Vec::new();
        for o in strings {
            match by_locr.iter_mut().find(|(hash, _)| *hash == o.locr) {
                Some((_, group)) => group.push(o),
                None => by_locr.push((o.locr, vec![o])),
            }
        }
        for (hash, overrides) in by_locr {
            let Some(partition) = self.partition_of(hash)? else {
                for (label, feature) in sources(&overrides) {
                    self.errors.push(format!(
                        "{label}: `{feature}`: the game has no LOCR {hash:016X}"
                    ));
                }
                continue;
            };
            let current = self.current_game(&partition, hash)?;
            let mut strings = match locr::Locr::parse(&current.data) {
                Ok(strings) => strings,
                Err(e) => {
                    for (label, feature) in sources(&overrides) {
                        self.errors.push(format!(
                            "{label}: `{feature}`: couldn't read LOCR {hash:016X}: {e}"
                        ));
                    }
                    continue;
                }
            };
            for o in &overrides {
                if let Err(e) = strings.set(o.language, o.hash, &o.text) {
                    self.errors.push(format!(
                        "{}: `{}`: string {:08X}: {e}",
                        o.label, o.feature, o.hash
                    ));
                }
            }
            self.stage_built(&partition, hash, current.with_data(strings.serialize()));
        }
        Ok(())
    }

    /// Which partition the current version of a resource is in: one it's
    /// been staged in, otherwise the one the game loads it from.
    fn partition_of(&mut self, hash: u64) -> Result<Option<String>, String> {
        if let Some((partition, _)) = self
            .staged
            .iter()
            .find(|(_, resources)| resources.contains_key(&hash))
        {
            return Ok(Some(partition.clone()));
        }
        Ok(self
            .game()?
            .latest(RuntimeResourceID::from(hash))
            .map(|(archive, _)| archive.name.partition.to_string()))
    }

    /// Rebuilds a dialogue resource (a DLGE, DITL or CLNG) from TonyTools
    /// JSON, keeping the header of the version it replaces if there is one.
    fn stage_dialogue(
        &mut self,
        file: &ModFile,
        partition: &str,
        resource_type: &str,
    ) -> Result<(), String> {
        let text = fs::read_to_string(&file.src).map_err(|e| e.to_string())?;
        let built = match resource_type {
            "DITL" => dlge::build_ditl(&text)?,
            "CLNG" => dlge::build_clng(&text)?,
            _ => dlge::build(&text)?,
        };
        self.stage_rebuilt(partition, resource_type, built)
    }

    /// Stages a resource rebuilt from JSON, keeping the header of the
    /// version it replaces if there is one.
    fn stage_rebuilt(
        &mut self,
        partition: &str,
        resource_type: &str,
        built: dlge::Built,
    ) -> Result<(), String> {
        let hash = u64::from(built.hash);
        let mut loaded = match self.current(partition, hash)? {
            Some(existing) => existing.with_data(built.data),
            // Like the game's own, which don't say what memory they need.
            None => Loaded {
                resource_type: resource_type.to_owned(),
                header: Header {
                    system_memory: u32::MAX,
                    ..Header::default_for(built.data.len() as u32)
                },
                data: built.data,
            },
        };
        loaded.header.references = built.references;
        self.stage_built(partition, hash, loaded);
        Ok(())
    }

    /// Builds a whole LOCR from TonyTools JSON, replacing the current
    /// version (whose first byte it keeps, as the game's differ from
    /// TonyTools').
    fn stage_locr(&mut self, file: &ModFile, partition: &str) -> Result<(), String> {
        let text = fs::read_to_string(&file.src).map_err(|e| e.to_string())?;
        let (hash, mut strings) = locr::Locr::from_json(&text)?;
        if let Some(existing) = self.current(partition, u64::from(hash))? {
            strings.keep_version(&locr::Locr::parse(&existing.data)?);
        }
        let built = dlge::Built {
            hash,
            data: strings.serialize(),
            references: Vec::new(),
        };
        self.stage_rebuilt(partition, "LOCR", built)
    }

    /// Rebuilds a material's MATI, MATT and MATB from RPKG Tool JSON. Like
    /// SMF, they get the meta RPKG Tool writes for them, which doesn't say
    /// what memory they need.
    fn stage_material(&mut self, file: &ModFile, partition: &str) -> Result<(), String> {
        let text = fs::read_to_string(&file.src).map_err(|e| e.to_string())?;
        self.stage_materials(partition, material::build(&text)?);
        Ok(())
    }

    /// Builds the MATT and MATB an SMF 3 `.material.entity.json` describes.
    fn stage_material_entity(&mut self, file: &ModFile) -> Result<(), String> {
        let text = fs::read_to_string(&file.src).map_err(|e| e.to_string())?;
        self.stage_materials(UNPLACED, material::build_entity(&text)?);
        Ok(())
    }

    fn stage_materials(
        &mut self,
        partition: &str,
        built: impl IntoIterator<Item = (dlge::Built, &'static str)>,
    ) {
        for (built, resource_type) in built {
            let header = Header {
                references: built.references,
                system_memory: u32::MAX,
                ..Header::default_for(built.data.len() as u32)
            };
            self.stage_built(
                partition,
                u64::from(built.hash),
                Loaded {
                    resource_type: resource_type.to_owned(),
                    header,
                    data: built.data,
                },
            );
        }
    }

    /// Converts a TGA into a TEXT, and a TEXD if its name gives one.
    /// `rel` is its path relative to the manifest, for finding its meta.
    fn stage_texture(
        &mut self,
        files: &ModFiles<'_>,
        rel: &str,
        file: &ModFile,
        stem: &str,
        partition: &str,
    ) -> Result<(), String> {
        let (text, texd) = texture::parse_name(stem)
            .ok_or("textures have to be named <TEXT hash> or <TEXT hash>~<TEXD hash>")?;
        let meta = files
            .get(&format!("{rel}.meta"))
            .ok_or("the texture has no .meta from HMTextureTools next to it")?;
        let built = match self.converted.remove(&file.src) {
            Some(built) => built?,
            None => {
                let conversion =
                    Conversion::texture(&file.src, &meta.src, text, texd).map_err(|e| match e {
                        ReadError::Main(e) => e,
                        ReadError::Meta(e) => format!("{}: {e}", meta.rel),
                    })?;
                self.cached(&conversion.key(), &conversion.step(file), |cancel| {
                    conversion.make(cancel)
                })?
            }
        };
        for (hash, packed) in built.resources {
            self.stage(partition, hash, Resource::Packed(packed));
        }
        Ok(())
    }

    /// Applies an SMF 3 `.xmlb.patch.xml` to the XML resource it targets
    /// (see [`xmlpatch`]). The game has no XMLB resources of its own, so
    /// the target comes from a blob folder, this mod's or an earlier one's.
    fn apply_xml_patch(&mut self, file: &ModFile) -> Result<(), String> {
        let patch = fs::read_to_string(&file.src).map_err(|e| e.to_string())?;
        let target = xmlpatch::target(&patch)?;
        let hash = u64::from(meta::parse_hash(&target));
        let partition = if self.staged_in(BASE, hash).is_some() {
            BASE
        } else {
            UNPLACED
        };
        let current = self.current(partition, hash)?.ok_or_else(|| {
            format!("nothing has {target} to patch (blob folders add XMLB resources)")
        })?;
        let text = String::from_utf8(current.data.clone())
            .map_err(|_| format!("{target} isn't XML text"))?;
        let patched = xmlpatch::apply(&text, &patch)?;
        self.stage_built(partition, hash, current.with_data(patched.into_bytes()));
        Ok(())
    }

    /// Builds the ASET and ASEB an SMF 3 `.aspect.entity.json` describes.
    fn stage_aspect(&mut self, file: &ModFile) -> Result<(), String> {
        let text = fs::read_to_string(&file.src).map_err(|e| e.to_string())?;
        for (hash, loaded) in aspect::build(&text)? {
            self.stage_built(UNPLACED, hash, loaded);
        }
        Ok(())
    }

    /// Builds an SDEF from an SMF 3 `.sounddefs.json`, or applies a
    /// `.sounddefs.patch.json` to the current one (see [`sdef`]). One that
    /// replaces a resource keeps its header.
    fn stage_sound_defs(&mut self, file: &ModFile, patch: bool) -> Result<(), String> {
        let text = fs::read_to_string(&file.src).map_err(|e| e.to_string())?;
        let definitions = sdef::Definitions::parse(&text)?;
        let hash = u64::from(meta::parse_hash(&definitions.id));
        let current = self.current(UNPLACED, hash)?;
        let defs = match (&current, patch) {
            (Some(current), true) => {
                let references: Vec<_> =
                    current.header.references.iter().map(|(r, _)| *r).collect();
                let mut defs = sdef::SoundDefs::parse(&current.data, &references)?;
                defs.patch(&definitions)?;
                defs
            }
            (None, true) => return Err(format!("the game has no {} to patch", definitions.id)),
            (_, false) => sdef::SoundDefs::from_definitions(&definitions)?,
        };
        let (data, references) = defs.serialize();
        let mut loaded = match current {
            Some(current) => current.with_data(data),
            // Like the game's own.
            None => Loaded {
                resource_type: "SDEF".to_owned(),
                header: Header {
                    system_memory: u32::MAX,
                    ..Header::default_for(data.len() as u32)
                },
                data,
            },
        };
        loaded.header.references = references;
        self.stage_built(UNPLACED, hash, loaded);
        Ok(())
    }

    /// Converts an SMF 3 texture, as its `.texture.json` (`file`) says, from
    /// the image next to it.
    fn stage_texture3(
        &mut self,
        files: &ModFiles<'_>,
        rel: &str,
        file: &ModFile,
    ) -> Result<(), String> {
        let built = match self.converted.remove(&file.src) {
            Some(built) => built?,
            None => {
                let (image, kind) = texture_image(files, rel).ok_or(
                    "the texture has no .texture.dds, .texture.png or .texture.tga next to it",
                )?;
                let conversion = Conversion::texture3(&file.src, &image.src, kind)?;
                self.cached(&conversion.key(), &conversion.step(file), |cancel| {
                    conversion.make(cancel)
                })?
            }
        };
        for (hash, packed) in built.resources {
            self.stage(UNPLACED, hash, Resource::Packed(packed));
        }
        Ok(())
    }

    /// Adds files to the game's online resources, listing each in the blobs
    /// ORES by its path in the folder.
    fn stage_blobs(&mut self, files: &ModFiles<'_>, folder: &str, v3: bool) -> Result<(), String> {
        let blobs: Vec<_> = files.under(folder).collect();
        if blobs.is_empty() {
            return Ok(());
        }
        let ores = self.current_game(BASE, json::BLOBS)?;
        let Ores::Hashes(mut entries) = Ores::parse(&ores.data)? else {
            return Err("the blobs ORES isn't a list of hashes".to_owned());
        };
        let mut references = Vec::new();
        for (rest, file) in blobs {
            let path = rest.to_lowercase();
            let (rrid, resource_type) = if v3 {
                json::blob3(&path).map_err(|e| format!("{rest}: {e}"))?
            } else {
                json::blob(&path)
            };
            let hash = u64::from(rrid);
            match entries.iter_mut().find(|(h, _)| *h == hash) {
                Some(entry) => entry.1 = path,
                None => entries.push((hash, path)),
            }
            references.push(rrid);
            self.staged.entry(BASE.to_owned()).or_default().insert(
                hash,
                Resource::File {
                    path: file.src.clone(),
                    resource_type,
                    meta: None,
                },
            );
        }
        let mut ores = ores.with_data(Ores::Hashes(entries).serialize());
        for rrid in references {
            ores.header.reference(rrid, json::LOOKUP_REFERENCE);
        }
        self.stage_built(BASE, json::BLOBS, ores);
        Ok(())
    }

    fn stage_destinations(&mut self) -> Result<(), String> {
        let current = self.current_game(BASE, json::DESTINATIONS)?;
        let mut menu = json::parse(&current.data)?;
        json::add_destinations(&mut menu, &self.destinations)?;
        self.stage_built(
            BASE,
            json::DESTINATIONS,
            current.with_data(json::to_bytes(&menu)),
        );
        Ok(())
    }

    fn check_requirements(&mut self) {
        for (label, requirements, incompatibilities) in &self.checks {
            for id in requirements {
                if !self.ids.contains(id) {
                    self.warnings.push(tr!(
                        "smf-needs",
                        name = label.as_str(),
                        id = id.to_string()
                    ));
                }
            }
            for id in incompatibilities {
                if self.ids.contains(id) {
                    self.warnings.push(tr!(
                        "smf-incompatible",
                        name = label.as_str(),
                        id = id.to_string()
                    ));
                }
            }
        }
    }

    /// Writes the deploy summary for Peacock, if any framework mods are being
    /// deployed, and returns it with the plugins to place.
    fn write_server_side(&mut self) -> Result<Vec<Placement>, String> {
        if self.ids.is_empty() {
            return Ok(Vec::new());
        }
        // Mods' unlockables are what Peacock serves instead of its own, so
        // it only gets them if one changed them.
        let changed = self
            .staged
            .get(BASE)
            .is_some_and(|s| s.contains_key(&json::UNLOCKABLES));
        let unlockables = if changed {
            let current = self.current_game(BASE, json::UNLOCKABLES)?;
            let Ores::Json(text) = Ores::parse(&current.data)? else {
                return Err("the unlockables ORES isn't JSON".to_owned());
            };
            Some(json::parse(text.as_bytes())?)
        } else {
            None
        };
        let root = self.ctx.game.root();
        let summary = peacock::summary(root, &self.ids, &self.server_side, unlockables);
        let out = self.output(peacock::SUMMARY)?;
        fs::write(&out, summary).map_err(|e| format!("{}: {e}", out.display()))?;
        if !self.server_side.plugins.is_empty() {
            self.warnings.extend(peacock::setup_warning(root));
        }
        let mut placements = std::mem::take(&mut self.plugin_placements);
        placements.push(placement(peacock::SUMMARY));
        Ok(placements)
    }

    fn write_package_definition(&mut self) -> Result<Placement, String> {
        let text = self.read_original(PACKAGE_DEFINITION)?;
        if text::is_patched(&text) {
            self.warnings
                .push(tr!("smf-already-patched", file = PACKAGE_DEFINITION));
        }
        let patched = text::patch_package_definition(&text, &self.package_definition)?;
        self.write_encrypted(PACKAGE_DEFINITION, patched)
    }

    fn write_thumbs(&mut self) -> Result<Placement, String> {
        let text = self.read_original(THUMBS)?;
        let patched = text::patch_thumbs(&text, &self.thumbs)?;
        self.write_encrypted(THUMBS, patched)
    }

    fn read_original(&self, file: &str) -> Result<String, String> {
        let rel = RelPath::new(file).unwrap();
        let path = self
            .ctx
            .game
            .original(&rel)
            .ok_or_else(|| tr!("smf-no-game-file", file = file))?;
        let bytes = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        text::decrypt(&bytes).map_err(|e| format!("couldn't decrypt {file}: {e}"))
    }

    fn write_encrypted(&self, file: &str, text: String) -> Result<Placement, String> {
        let out = self.output(file)?;
        let bytes = text::encrypt(text).map_err(|e| format!("couldn't encrypt {file}: {e}"))?;
        fs::write(&out, bytes).map_err(|e| format!("{}: {e}", out.display()))?;
        Ok(placement(file))
    }

    fn output(&self, rel: &str) -> Result<PathBuf, String> {
        let path = RelPath::new(rel).unwrap().under(self.ctx.out);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        Ok(path)
    }
}

/// Places a file the build wrote to `rel` in its output at the same path in
/// the game.
fn placement(rel: &str) -> Placement {
    let rel = RelPath::new(rel).unwrap();
    Placement {
        dst: Dest::game(rel.clone()),
        src: Src::Built(rel),
        mod_name: BUILT_BY.to_owned(),
    }
}

/// A framework mod's files, relative to the folder its manifest is in.
struct ModFiles<'a> {
    files: Vec<(String, &'a ModFile)>,
    /// Lowercased relative path to file, for finding meta files.
    by_path: HashMap<String, &'a ModFile>,
}

impl<'a> ModFiles<'a> {
    fn new(m: &'a InstalledMod, root: Option<&RelPath>) -> Self {
        let prefix = root.map(|r| format!("{r}/"));
        let files: Vec<_> = m
            .files
            .iter()
            .filter_map(|f| {
                let rel = f.rel.as_str();
                let rest = match &prefix {
                    Some(p) => rel.strip_prefix(p.as_str())?,
                    None => rel,
                };
                Some((rest.to_owned(), f))
            })
            .collect();
        let by_path = files
            .iter()
            .map(|(rest, f)| (rest.to_ascii_lowercase(), *f))
            .collect();
        Self { files, by_path }
    }

    /// Files under `folder` (matched ignoring case, as on Windows), with
    /// their paths relative to it.
    fn under<'s>(&'s self, folder: &str) -> impl Iterator<Item = (&'s str, &'a ModFile)> + 's {
        let prefix = format!("{}/", folder.trim_matches('/').to_ascii_lowercase());
        self.files.iter().filter_map(move |(rest, f)| {
            let lower = rest.to_ascii_lowercase();
            lower
                .starts_with(&prefix)
                .then(|| (&rest[prefix.len()..], *f))
        })
    }

    fn get(&self, rel: &str) -> Option<&'a ModFile> {
        self.by_path.get(&rel.to_ascii_lowercase()).copied()
    }
}

/// The image next to an SMF 3 texture's `.texture.json` at `rel`, and what
/// kind it is. A DDS wins over a PNG, and that over a TGA.
fn texture_image<'a>(files: &ModFiles<'a>, rel: &str) -> Option<(&'a ModFile, texture::ImageKind)> {
    let stem = &rel[..rel.len().checked_sub("texture.json".len())?];
    texture::ImageKind::ALL
        .into_iter()
        .find_map(|kind| Some((files.get(&format!("{stem}{}", kind.file_type()))?, kind)))
}

/// The meta file next to a raw resource, if it has one. Like RPKG Tool, a
/// binary `.meta` wins over `.meta.json`.
/// `rel` is the resource's path relative to the manifest.
fn read_meta(files: &ModFiles<'_>, rel: &str) -> Result<Option<Meta>, String> {
    if let Some(meta) = files.get(&format!("{rel}.meta")) {
        let bytes = fs::read(&meta.src).map_err(|e| format!("{}: {e}", meta.rel))?;
        return Meta::from_binary(&bytes)
            .map(Some)
            .map_err(|e| format!("{}: {e}", meta.rel));
    }
    if let Some(meta) = files.get(&format!("{rel}.meta.json")) {
        let text = fs::read_to_string(&meta.src).map_err(|e| format!("{}: {e}", meta.rel))?;
        return Meta::from_json(&text)
            .map(Some)
            .map_err(|e| format!("{}: {e}", meta.rel));
    }
    Ok(None)
}

/// Which partition a plain RPKG mod's archive goes in: the `chunkN` folder
/// it's in if any (SMF's layout for RPKG mods), otherwise its own name
/// (`chunk0patch3.rpkg`), otherwise chunk0.
fn archive_partition(rel: &RelPath) -> String {
    let mut dirs: Vec<&str> = rel.components().collect();
    dirs.pop();
    let from_dir = dirs.iter().rev().find_map(|dir| {
        let id = PartitionId::from_str(&dir.to_ascii_lowercase()).ok()?;
        (!dir.to_ascii_lowercase().contains("patch")).then(|| id.to_string())
    });
    from_dir
        .or_else(|| {
            ArchiveName::parse(&rel.file_name().to_ascii_lowercase())
                .map(|n| n.partition.to_string())
        })
        .unwrap_or_else(|| "chunk0".to_owned())
}

/// A whole entity or a texture to convert, as found in a mod's content.
enum Ahead {
    Entity,
    Texture {
        meta: PathBuf,
        text: u64,
        texd: Option<u64>,
    },
    /// An SMF 3 texture, found by its `.texture.json`.
    Texture3 {
        image: PathBuf,
        kind: texture::ImageKind,
    },
}

/// A conversion made from a mod's own files alone, read in.
enum Conversion {
    Entity(Vec<u8>),
    Texture {
        tga: Vec<u8>,
        meta: Vec<u8>,
        text: u64,
        texd: Option<u64>,
    },
    Texture3 {
        settings: Vec<u8>,
        image: Vec<u8>,
        kind: texture::ImageKind,
    },
}

/// Which of a texture's files couldn't be read.
enum ReadError {
    Main(String),
    Meta(String),
}

impl Conversion {
    fn entity(path: &Path) -> Result<Self, String> {
        fs::read(path).map(Self::Entity).map_err(|e| e.to_string())
    }

    fn texture(tga: &Path, meta: &Path, text: u64, texd: Option<u64>) -> Result<Self, ReadError> {
        let meta = fs::read(meta).map_err(|e| ReadError::Meta(e.to_string()))?;
        let tga = fs::read(tga).map_err(|e| ReadError::Main(e.to_string()))?;
        Ok(Self::Texture {
            tga,
            meta,
            text,
            texd,
        })
    }

    fn texture3(settings: &Path, image: &Path, kind: texture::ImageKind) -> Result<Self, String> {
        let settings = fs::read(settings).map_err(|e| e.to_string())?;
        let image = fs::read(image).map_err(|e| e.to_string())?;
        Ok(Self::Texture3 {
            settings,
            image,
            kind,
        })
    }

    fn key(&self) -> cache::Key {
        match self {
            Self::Entity(data) => {
                let mut key = cache::Key::new("entity");
                key.field(data);
                key
            }
            Self::Texture {
                tga,
                meta,
                text,
                texd,
            } => {
                let mut key = cache::Key::new("texture");
                key.hash(*text)
                    .hash(texd.unwrap_or_default())
                    .field(meta)
                    .field(tga);
                key
            }
            Self::Texture3 {
                settings,
                image,
                kind,
            } => {
                let mut key = cache::Key::new("texture3");
                key.field(settings)
                    .field(kind.file_type().as_bytes())
                    .field(image);
                key
            }
        }
    }

    /// The progress shown while it's made.
    fn step(&self, file: &ModFile) -> String {
        match self {
            Self::Entity(_) => format!("entity {}", file.rel),
            Self::Texture { text, .. } => format!("texture {text:016X}"),
            Self::Texture3 { .. } => format!("texture {}", file.rel),
        }
    }

    /// Converts it: an entity in a helper process (see [`worker`]).
    fn make(self, cancel: &Cancel) -> Result<cache::Kept, String> {
        let built = match self {
            Self::Entity(data) => return worker::Job::Entity(data).run(cancel),
            Self::Texture {
                tga,
                meta,
                text,
                texd,
            } => {
                let texture::Resources { text, texd } = texture::build(&tga, &meta, text, texd)?;
                cache::Built {
                    resources: [Some(text), texd].into_iter().flatten().collect(),
                    ..Default::default()
                }
            }
            Self::Texture3 {
                settings,
                image,
                kind,
            } => {
                let settings = std::str::from_utf8(&settings).map_err(|e| e.to_string())?;
                let settings = texture::Settings::parse(settings)?;
                let texture::Resources { text, texd } = texture::build3(&image, kind, &settings)?;
                cache::Built {
                    resources: [Some(text), texd].into_iter().flatten().collect(),
                    ..Default::default()
                }
            }
        };
        built.pack()
    }
}

/// About how much memory converting an entity takes, going by the size of
/// what it's made from (its TEMP and TBLU, or its QuickEntity JSON):
/// patching an 83 MB TEMP and TBLU peaked at about 1.1 GB more.
fn entity_weight(size: u64) -> u64 {
    size.saturating_mul(25)
}

/// Likewise for a texture, by the size of its TGA and `.meta`. They're
/// small, so this hardly matters.
fn texture_weight(size: u64) -> u64 {
    size.saturating_mul(16)
}

/// The mods and manifest keys a group of string changes come from, each
/// once.
fn sources(overrides: &[StringOverride]) -> Vec<(&str, &'static str)> {
    let mut seen = HashSet::new();
    overrides
        .iter()
        .map(|o| (o.label.as_str(), o.feature))
        .filter(|source| seen.insert(*source))
        .collect()
}

/// Removes repeats, keeping the first of each.
/// Whether a file name (in lower case) is of a special file type, like
/// `entity.json`.
fn ends_with_type(lower: &str, file_type: &str) -> bool {
    lower
        .strip_suffix(file_type)
        .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
}

/// What a staged resource references, other than what's streamed in
/// later: SMF 3 doesn't follow streamed references when it lays a mod out,
/// so neither do we.
fn references_of(resource: &Resource) -> Vec<u64> {
    match resource {
        Resource::File { meta, .. } => meta
            .iter()
            .flat_map(|m| loaded_references(&m.references))
            .collect(),
        Resource::Packaged { info, .. } => info_references(info),
        Resource::Built(loaded) => loaded_references(&loaded.header.references),
        Resource::Packed(packed) => loaded_references(&packed.header.references),
    }
}

/// What a resource in an archive references, other than what's streamed.
fn info_references(info: &ResourceInfo) -> Vec<u64> {
    info.references()
        .iter()
        .filter(|(_, flags)| flags.to_standard().reference_type() != ReferenceType::STREAMED)
        .map(|(r, _)| u64::from(*r))
        .collect()
}

/// References with their flags, other than streamed ones (type `11` in the
/// top two bits).
fn loaded_references(references: &[(RuntimeResourceID, u8)]) -> Vec<u64> {
    references
        .iter()
        .filter(|(_, flags)| flags >> 6 != 0b11)
        .map(|(r, _)| u64::from(*r))
        .collect()
}

fn dedupe(items: &mut Vec<String>) {
    let mut seen = HashSet::new();
    items.retain(|item| seen.insert(item.clone()));
}

fn has_extension(name: &str, extension: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case(extension))
}

fn read_json(file: &ModFile) -> Result<Value, String> {
    let data = fs::read(&file.src).map_err(|e| e.to_string())?;
    json::parse(&data)
}

#[cfg(test)]
mod tests;
