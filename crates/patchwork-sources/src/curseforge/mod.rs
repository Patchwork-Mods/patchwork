//! Mods from CurseForge, for Minecraft and any other game it has.
//!
//! Ids are CurseForge's numeric project ids, e.g. `curseforge:238222` for
//! Just Enough Items. Slugs (`curseforge:jei`) work anywhere an id is asked
//! for, and are turned into ids when a mod is added. CurseForge's files
//! have no version numbers, so a version is a file's display name (`JEI
//! 19.21.0.247`), as its Files tab shows it; a file's name or numeric id is
//! taken too, which is what a link to one file gives.
//!
//! CurseForge answers nothing without an API key, and patchwork doesn't
//! come with one, so users bring their own: the `api_key` setting (or
//! `CURSEFORGE_API_KEY`), from https://console.curseforge.com. Until
//! there's one it isn't [ready](Source::ready), so searches leave it out.
//!
//! Files list the game versions and mod loaders they're for together, so
//! for games with `[env]` axes (Minecraft's), the `version` axis picks the
//! game version and the `loader` axis the mod loader, as for Modrinth. A
//! file that names no loader (a resource pack, say) suits any.
//!
//! Some authors don't let apps download their files (`allowModDistribution`
//! is off, and the API gives no download link). Those are downloaded in the
//! browser, from the file's page, and handed to patchwork from there.
//!
//! ```toml
//! [sources.curseforge]
//! # CurseForge's id for the game (432 for Minecraft)
//! game = 432
//! # The game's name in curseforge.com links, so links to other games' mods
//! # are told apart.
//! site = "minecraft"
//! # Which of CurseForge's classes (its sections, like Mods or Resource
//! # Packs) searches look in, by the kind of mod they hold. A search looks
//! # in one at a time: the kind's, or `mod` if it doesn't say.
//! classes = { mod = 6, resourcepack = 12, shader = 6552 }
//! # The class modpacks are in (4471 for Minecraft), whose links import a
//! # profile (see `Source::pack`) rather than add a mod. Left out, there are
//! # none.
//! packs = 4471
//! # Whether archives are unpacked, rather than deployed as they are (as
//! # Minecraft's jars and resource packs are). Off if left out.
//! unpack = false
//!
//! # The loaders whose files a pick of the `loader` axis runs, when it runs
//! # more than its own: Quilt runs Fabric mods, say.
//! [sources.curseforge.loaders]
//! quilt = ["quilt", "fabric"]
//! ```

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use jiff::Timestamp;
use patchwork_core::Result;
use patchwork_core::changelog::{ChangelogEntry, Released};
use patchwork_core::compat::{EnvSupport, GameVersions};
use patchwork_core::environment::GameEnv;
use patchwork_core::game::{EnvDefs, GameDef};
use patchwork_core::i18n::{Catalog, Message};
use patchwork_core::order::SortField;
use patchwork_core::search::{Category, ModSummary, SearchPage, SearchQuery, SearchSort, SortBy};
use patchwork_core::settings::{SettingKind, SettingSpec};
use patchwork_core::source::{
    ArtifactFormat, ArtifactLocation, Dependency, Download, ExpectedFile, Identified, ModSpec,
    Need, Pack, PackVersion, ResolvedMod, SoftDependency, Source, SourceContext, VersionReq,
    is_archive_name, url_parts,
};
use patchwork_core::versions::{Channel, VersionInfo, Versions};
use serde::Deserialize;
use serde::de::DeserializeOwned;

mod html;
#[cfg(test)]
mod tests;

const ID: &str = "curseforge";
const NAME: &str = "CurseForge";
const API: &str = "https://api.curseforge.com/v1";
const SITE: &str = "https://www.curseforge.com";
const API_KEY: &str = "api_key";
/// The `[env]` axis with the mod loader in it.
const LOADER: &str = "loader";
/// Mods in a page of search results.
const PAGE_SIZE: u32 = 20;
/// Files asked for at a time, which is the most CurseForge sends.
const FILES_PAGE: u32 = 50;
/// How many pages of a mod's files are read at most, so a mod with
/// thousands of files for a game with no versions to pick doesn't take
/// forever. The newest come first.
const MAX_FILE_PAGES: u32 = 20;
/// How many mods or files are looked up in one request at most.
const BATCH: usize = 500;
/// Searches can't go past this many results.
const SEARCH_LIMIT: u32 = 10_000;
/// How many versions' changelogs are fetched at most, since each is a
/// request of its own.
const CHANGELOGS: usize = 10;

/// CurseForge's mod loaders, by their number in its API (`ModLoaderType`),
/// with the names files list them by in `gameVersions`, in lower case.
const LOADERS: &[(u8, &str)] = &[
    (1, "forge"),
    (2, "cauldron"),
    (3, "liteloader"),
    (4, "fabric"),
    (5, "quilt"),
    (6, "neoforge"),
];

// CurseForge's numbers for things.
const RELEASE: u8 = 1;
const BETA: u8 = 2;
const OPTIONAL: u8 = 2;
const REQUIRED: u8 = 3;
const INCOMPATIBLE: u8 = 5;

fn api_key_setting() -> SettingSpec {
    SettingSpec::new(API_KEY, tr!("curseforge-api-key"), SettingKind::Secret)
        .help(tr!("curseforge-api-key-help"))
        .link("https://console.curseforge.com/")
        .env("CURSEFORGE_API_KEY")
}

pub struct CurseForge;

// --- API Responses ---

#[derive(Debug, Deserialize)]
struct Data<T> {
    data: T,
}

#[derive(Debug, Deserialize)]
struct Paged<T> {
    data: Vec<T>,
    pagination: Pagination,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pagination {
    total_count: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Mod {
    id: u64,
    #[serde(default)]
    game_id: Option<u64>,
    name: String,
    slug: String,
    #[serde(default)]
    summary: Option<String>,
    #[serde(default)]
    links: ModLinks,
    #[serde(default)]
    download_count: Option<f64>,
    #[serde(default)]
    thumbs_up_count: Option<u64>,
    #[serde(default)]
    class_id: Option<u64>,
    #[serde(default)]
    categories: Vec<CfCategory>,
    #[serde(default)]
    authors: Vec<Author>,
    #[serde(default)]
    logo: Option<Logo>,
    #[serde(default)]
    date_modified: Option<String>,
    /// The newest file for each game version (and loader).
    #[serde(default)]
    latest_files_indexes: Vec<FileIndex>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ModLinks {
    #[serde(default)]
    website_url: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CfCategory {
    id: u64,
    name: String,
    /// Whether it's a class (a section, like Mods) rather than a category.
    #[serde(default)]
    is_class: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
struct Author {
    name: String,
    #[serde(default)]
    url: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Logo {
    #[serde(default)]
    thumbnail_url: Option<String>,
    #[serde(default)]
    url: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FileIndex {
    game_version: String,
    /// `ModLoaderType`: none or 0 for files that don't name one.
    #[serde(default)]
    mod_loader: Option<u8>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct File {
    id: u64,
    mod_id: u64,
    #[serde(default = "yes")]
    is_available: bool,
    #[serde(default)]
    display_name: String,
    file_name: String,
    /// 1 release, 2 beta, 3 alpha.
    #[serde(default = "release")]
    release_type: u8,
    #[serde(default)]
    file_date: String,
    /// None if the author doesn't let apps download it.
    #[serde(default)]
    download_url: Option<String>,
    /// The game versions it's for, and its loaders, and other things
    /// (`Client`, `Java 17`), all together.
    #[serde(default)]
    game_versions: Vec<String>,
    #[serde(default)]
    dependencies: Vec<FileDependency>,
    /// Whether it's a modpack's server pack, for setting up a server.
    #[serde(default)]
    is_server_pack: bool,
    #[serde(default)]
    file_length: Option<u64>,
    #[serde(default)]
    hashes: Vec<FileHash>,
}

#[derive(Debug, Clone, Deserialize)]
struct FileHash {
    value: String,
    /// 1 SHA-1, 2 MD5.
    algo: u8,
}

const SHA1: u8 = 1;

impl File {
    /// What the user's browser downloads from its page, so patchwork can
    /// find it in their downloads folder.
    fn expected(&self) -> Option<ExpectedFile> {
        Some(ExpectedFile {
            name: self.file_name.clone(),
            size: self.file_length?,
            sha1: self
                .hashes
                .iter()
                .find(|h| h.algo == SHA1)
                .map(|h| h.value.to_ascii_lowercase()),
        })
    }
}

fn yes() -> bool {
    true
}

fn release() -> u8 {
    RELEASE
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FileDependency {
    mod_id: u64,
    /// 1 embedded, 2 optional, 3 required, 4 tool, 5 incompatible, 6 include.
    relation_type: u8,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FingerprintMatches {
    #[serde(default)]
    exact_matches: Vec<FingerprintMatch>,
}

#[derive(Debug, Deserialize)]
struct FingerprintMatch {
    file: File,
}

// --- End API Responses ---

fn error(message: impl Into<String>) -> patchwork_core::Error {
    patchwork_core::Error::Source {
        source_id: ID.to_owned(),
        message: message.into(),
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    game: u64,
    #[serde(default)]
    site: Option<String>,
    classes: BTreeMap<String, u64>,
    #[serde(default)]
    packs: Option<u64>,
    #[serde(default)]
    unpack: bool,
    #[serde(default)]
    loaders: BTreeMap<String, Vec<String>>,
}

impl Config {
    /// The loaders whose files run on `loader`.
    fn accepts(&self, loader: &str) -> Vec<String> {
        self.loaders
            .iter()
            .find(|(l, _)| l.eq_ignore_ascii_case(loader))
            .map_or_else(|| vec![loader.to_owned()], |(_, accepts)| accepts.clone())
    }

    /// The kind of mod class `class` holds, if it's one of the game's.
    fn kind_of(&self, class: Option<u64>) -> Option<String> {
        let class = class?;
        self.classes
            .iter()
            .find(|(_, id)| **id == class)
            .map(|(kind, _)| kind.clone())
    }

    /// The class a search for `kinds` looks in: the first of them that's
    /// one of the game's, or `mod` (else the first class) for any kind.
    /// None if none of them are.
    fn search_class(&self, kinds: &[String]) -> Option<u64> {
        if kinds.is_empty() {
            return self
                .classes
                .get("mod")
                .or_else(|| self.classes.values().next())
                .copied();
        }
        kinds.iter().find_map(|k| self.classes.get(k)).copied()
    }
}

fn config(ctx: &SourceContext<'_>) -> Result<Config> {
    ctx.config
        .cloned()
        .ok_or_else(|| error(tr!("curseforge-not-for-game", game = ctx.game.id.as_str())))?
        .try_into()
        .map_err(|e| error(format!("bad [sources.curseforge] for {}: {e}", ctx.game.id)))
}

/// The user's API key, if they've set one.
fn api_key(settings: Option<&toml::Table>) -> Option<&str> {
    settings?
        .get(API_KEY)?
        .as_str()
        .map(str::trim)
        .filter(|k| !k.is_empty())
}

fn settings_fix() -> patchwork_core::fix::Fix {
    patchwork_core::fix::Fix::SourceSettings {
        source: ID.to_owned(),
        name: NAME.to_owned(),
    }
}

/// The API, with the user's key, or a blocker asking for one.
fn api<'a>(ctx: &SourceContext<'a>) -> Result<Api<'a>> {
    let key = api_key(ctx.settings).ok_or_else(|| {
        patchwork_core::Error::blocked(
            tr!("curseforge-needs-key"),
            tr!("curseforge-needs-key-title"),
            tr!("curseforge-needs-key-detail"),
            settings_fix(),
        )
    })?;
    Ok(Api { key })
}

/// The loaders `game_versions` (a file's) names: the choices of the game's
/// `loader` axis among them, or CurseForge's loaders if it has no choices,
/// in lower case. None without a `loader` axis.
fn file_loaders(game: &GameDef, game_versions: &[String]) -> Vec<String> {
    let Some(axis) = game.env.get(LOADER) else {
        return Vec::new();
    };
    game_versions
        .iter()
        .map(|v| v.to_ascii_lowercase())
        .filter(|v| match axis.choices.is_empty() {
            true => LOADERS.iter().any(|(_, l)| l == v),
            false => axis.choices.iter().any(|c| c.eq_ignore_ascii_case(v)),
        })
        .collect()
}

/// The game versions among a file's `gameVersions`: the ones that start
/// with a digit, as `1.21.1` does and `Fabric` and `Java 21` don't.
fn file_game_versions(game_versions: &[String]) -> Option<GameVersions> {
    let versions: Vec<String> = game_versions
        .iter()
        .filter(|v| v.starts_with(|c: char| c.is_ascii_digit()))
        .cloned()
        .collect();
    match versions.is_empty() {
        true => None,
        false => GameVersions::try_from(versions).ok(),
    }
}

fn loader_number(name: &str) -> Option<u8> {
    LOADERS
        .iter()
        .find(|(_, l)| l.eq_ignore_ascii_case(name))
        .map(|(n, _)| *n)
}

fn loader_of_number(number: u8) -> Option<&'static str> {
    LOADERS.iter().find(|(n, _)| *n == number).map(|(_, l)| *l)
}

/// What people call one of CurseForge's loaders.
fn loader_name(loader: &str) -> &str {
    match loader {
        "fabric" => "Fabric",
        "quilt" => "Quilt",
        "forge" => "Forge",
        "neoforge" => "NeoForge",
        other => other,
    }
}

/// What a mod's files have to be for to suit the profile.
#[derive(Debug, Default, PartialEq, Eq)]
struct Filter {
    game_version: Option<String>,
    /// The profile's mod loader.
    loader: Option<String>,
    /// The loaders whose files run on `loader`.
    accepts: Vec<String>,
}

impl Filter {
    fn new(ctx: &SourceContext<'_>, config: &Config) -> Self {
        Self::for_env(config, ctx.env)
    }

    /// [`Filter::new`], for a profile that runs on `env`.
    fn for_env(config: &Config, env: Option<&GameEnv>) -> Self {
        let loader = env.and_then(|e| e.get(LOADER)).map(str::to_owned);
        Filter {
            game_version: env.and_then(|e| e.version.clone()),
            accepts: loader
                .as_deref()
                .map(|l| config.accepts(l))
                .unwrap_or_default(),
            loader,
        }
    }

    /// Whether loaders `loaders` (a file's, in lower case) run here: any
    /// do, if there are none.
    fn runs(&self, loaders: &[String]) -> bool {
        self.accepts.is_empty()
            || loaders.is_empty()
            || loaders
                .iter()
                .any(|l| self.accepts.iter().any(|a| a.eq_ignore_ascii_case(l)))
    }

    fn suits(&self, game: &GameDef, file: &File) -> bool {
        let version = match &self.game_version {
            Some(v) => file.game_versions.iter().any(|g| g.eq_ignore_ascii_case(v)),
            None => true,
        };
        version && self.runs(&file_loaders(game, &file.game_versions))
    }

    /// Whether any of a mod's files suit it, going by the newest file for
    /// each game version and loader that `indexes` lists.
    fn admits(&self, indexes: &[FileIndex]) -> bool {
        let matching: Vec<&FileIndex> = indexes
            .iter()
            .filter(|i| {
                self.game_version
                    .as_deref()
                    .is_none_or(|v| i.game_version.eq_ignore_ascii_case(v))
            })
            .collect();
        !matching.is_empty()
            && (self.accepts.is_empty()
                || matching
                    .iter()
                    .any(|i| match i.mod_loader.and_then(loader_of_number) {
                        None => true,
                        Some(l) => self.accepts.iter().any(|a| a.eq_ignore_ascii_case(l)),
                    }))
    }

    /// CurseForge's numbers for the loaders it accepts.
    fn loader_numbers(&self) -> Vec<u8> {
        self.accepts
            .iter()
            .filter_map(|a| loader_number(a))
            .collect()
    }

    /// Says what it is, like `Minecraft 1.21.1 with fabric`.
    fn describe(&self, game: &GameDef) -> String {
        let mut text = match &self.game_version {
            Some(v) => format!("{} {v}", game.name),
            None => game.name.clone(),
        };
        if let Some(l) = &self.loader {
            text.push_str(&format!(" with {l}"));
        }
        text
    }
}

/// What a file goes by as a version: its display name, or its file name if
/// it has none.
fn version_of(file: &File) -> String {
    match file.display_name.trim() {
        "" => file.file_name.clone(),
        name => name.to_owned(),
    }
}

/// Whether `wanted` names `file`: its display name, file name or id.
fn names(file: &File, wanted: &str) -> bool {
    version_of(file) == wanted || file.file_name == wanted || file.id.to_string() == wanted
}

fn channel(release_type: u8) -> Channel {
    match release_type {
        RELEASE => Channel::Release,
        BETA => Channel::Beta,
        _ => Channel::Alpha,
    }
}

/// The file to use out of `files` (newest first): the one `wanted` names,
/// or the newest release, or failing that the newest beta or alpha.
fn pick(files: Vec<File>, wanted: Option<&str>) -> Option<File> {
    match wanted {
        Some(w) => files.into_iter().find(|f| names(f, w)),
        None => {
            let release = files.iter().position(|f| f.release_type == RELEASE);
            files.into_iter().nth(release.unwrap_or(0))
        }
    }
}

/// `files` (newest first) as versions, the default being the one [`pick`]
/// takes when none is asked for.
fn to_versions(files: Vec<File>) -> Versions {
    let default = pick(files.clone(), None).map(|f| version_of(&f));
    Versions::from_newest_first(
        files.into_iter().map(|f| VersionInfo {
            number: version_of(&f),
            channel: channel(f.release_type),
            game_versions: file_game_versions(&f.game_versions),
        }),
        default,
    )
}

/// Sorts `files` newest first, which isn't quite the order CurseForge
/// sends them in.
fn newest_first(files: &mut [File]) {
    files.sort_by_cached_key(|f| std::cmp::Reverse(f.file_date.parse::<Timestamp>().ok()));
}

/// Where the host gets `file` from: its download link, or if the author
/// doesn't let apps download it, from this source, which sends the user to
/// its page.
fn artifact(file: &File) -> ArtifactLocation {
    match file.download_url.as_deref().filter(|u| !u.is_empty()) {
        Some(url) => ArtifactLocation::Url {
            url: url.to_owned(),
        },
        None => ArtifactLocation::Source {
            file: file.id.to_string(),
            name: file.file_name.clone(),
        },
    }
}

/// `file` of `mod_`, before its dependencies are looked up.
fn to_resolved(game: &GameDef, config: &Config, mod_: &Mod, file: File) -> ResolvedMod {
    let related = |kind: u8| -> Vec<Dependency> {
        file.dependencies
            .iter()
            .filter(|d| d.relation_type == kind)
            .map(|d| Dependency {
                source: ID.to_owned(),
                id: d.mod_id.to_string(),
                req: VersionReq::Any,
            })
            .collect()
    };
    let soft_dependencies = file
        .dependencies
        .iter()
        .filter(|d| d.relation_type == OPTIONAL)
        .map(|d| SoftDependency {
            key: Some(format!("{ID}:{}", d.mod_id)),
            name: None,
            need: Need::Optional,
            notes: None,
            note: None,
            url: None,
        })
        .collect();
    let loaders = file_loaders(game, &file.game_versions);
    let env = match loaders.is_empty() {
        true => EnvSupport::default(),
        false => EnvSupport::default().with(LOADER, supported_picks(game, config, &loaders)),
    };
    let format = match config.unpack && is_archive_name(&file.file_name) {
        true => ArtifactFormat::Archive,
        false => ArtifactFormat::File,
    };
    ResolvedMod {
        size: file.file_length,
        id: mod_.id.to_string(),
        name: mod_.slug.clone(),
        version: Some(version_of(&file)),
        artifact: artifact(&file),
        format,
        dependencies: related(REQUIRED),
        soft_dependencies,
        incompatible: related(INCOMPATIBLE),
        game_versions: file_game_versions(&file.game_versions),
        env,
        kind: config.kind_of(mod_.class_id),
    }
}

/// The picks of the game's `loader` axis that `loaders` (a file's) run on,
/// going by what each accepts.
fn supported_picks(game: &GameDef, config: &Config, loaders: &[String]) -> Vec<String> {
    let Some(axis) = game.env.get(LOADER) else {
        return loaders.to_vec();
    };
    if axis.choices.is_empty() {
        return loaders.to_vec();
    }
    axis.choices
        .iter()
        .filter(|choice| {
            config
                .accepts(choice)
                .iter()
                .any(|a| loaders.iter().any(|l| l.eq_ignore_ascii_case(a)))
        })
        .cloned()
        .collect()
}

/// The loaders a mod has files for, going by its newest files.
fn mod_loaders(mod_: &Mod) -> Vec<String> {
    let mut loaders: Vec<String> = mod_
        .latest_files_indexes
        .iter()
        .filter_map(|i| loader_of_number(i.mod_loader?))
        .map(str::to_owned)
        .collect();
    loaders.sort();
    loaders.dedup();
    loaders
}

/// Of the mods `resolved` requires (`dependencies`, as looked up), the
/// ids of those that can't be needed where `filter` is for: the file runs
/// on the profile's loader (`file_loaders`), but they're mods with nothing
/// for it. Authors copy one loader's dependencies to another's file often
/// enough that such a requirement is taken as a mistake, as for Modrinth.
fn for_other_loaders(
    filter: &Filter,
    file_loaders: &[String],
    dependencies: &[Mod],
) -> Vec<String> {
    if filter.accepts.is_empty() || file_loaders.is_empty() || !filter.runs(file_loaders) {
        return Vec::new();
    }
    dependencies
        .iter()
        .filter(|m| {
            let loaders = mod_loaders(m);
            !loaders.is_empty() && !filter.runs(&loaders)
        })
        .map(|m| m.id.to_string())
        .collect()
}

/// Moves the required dependencies of `resolved` that [`for_other_loaders`]
/// says can't be needed to its soft dependencies, with a note saying why,
/// and gives its soft dependencies their mods' names and pages. They're only
/// shown, so they go without if CurseForge can't be asked.
async fn look_up_dependencies(
    api: &Api<'_>,
    filter: &Filter,
    file_loaders: &[String],
    resolved: &mut ResolvedMod,
) {
    let prefix = format!("{ID}:");
    let soft_ids = resolved
        .soft_dependencies
        .iter()
        .filter_map(|d| d.key.as_deref()?.strip_prefix(&prefix));
    let ids: Vec<u64> = (resolved.dependencies.iter().map(|d| d.id.as_str()))
        .chain(soft_ids)
        .filter_map(|id| id.parse().ok())
        .collect();
    if ids.is_empty() {
        return;
    }
    let Ok(mods) = api.mods(&ids).await else {
        return;
    };
    if let Some(loader) = filter.loader.as_deref() {
        let other = for_other_loaders(filter, file_loaders, &mods);
        let (left_out, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut resolved.dependencies)
            .into_iter()
            .partition(|d| other.contains(&d.id));
        resolved.dependencies = kept;
        for dep in left_out {
            resolved.soft_dependencies.push(SoftDependency {
                key: Some(format!("{ID}:{}", dep.id)),
                name: None,
                need: Need::Optional,
                notes: None,
                note: Some(
                    Message::new(crate::modrinth::OTHER_LOADER).arg("loader", loader_name(loader)),
                ),
                url: None,
            });
        }
    }
    for dep in &mut resolved.soft_dependencies {
        let id = dep.key.as_deref().and_then(|k| k.strip_prefix(&prefix));
        if let Some(found) = mods.iter().find(|m| Some(m.id.to_string().as_str()) == id) {
            dep.name = Some(found.name.clone());
            dep.url = Some(page(found));
        }
    }
}

/// A mod's page on curseforge.com.
fn page(mod_: &Mod) -> String {
    mod_.links
        .website_url
        .clone()
        .filter(|u| !u.is_empty())
        .unwrap_or_else(|| format!("{SITE}/projects/{}", mod_.id))
}

/// Fails if the game picks its version but the profile hasn't, since
/// there's no telling which of a mod's files would do.
fn check_version_picked(ctx: &SourceContext<'_>) -> Result<()> {
    let picked = ctx.env.and_then(|e| e.version.as_deref()).is_some();
    match ctx.game.env.get(EnvDefs::VERSION) {
        Some(axis) if !picked => Err(patchwork_core::Error::blocked(
            tr!("curseforge-pick-version", axis = axis.name.as_str()),
            tr!("curseforge-pick-version-title", axis = axis.name.as_str()),
            tr!("curseforge-pick-version-detail", axis = axis.name.as_str()),
            patchwork_core::fix::Fix::ProfileSettings,
        )),
        _ => Ok(()),
    }
}

/// Modpack `mod_`, whose files (newest first) are `files`. Server packs
/// are left out: they're for setting up a server, not a profile.
fn to_pack(game: &GameDef, mod_: &Mod, files: Vec<File>) -> Pack {
    let files: Vec<File> = files.into_iter().filter(|f| !f.is_server_pack).collect();
    let default = pick(files.clone(), None).map(|f| version_of(&f));
    let versions = files
        .into_iter()
        .map(|f| PackVersion {
            number: version_of(&f),
            channel: channel(f.release_type),
            game_versions: f
                .game_versions
                .iter()
                .filter(|v| v.starts_with(|c: char| c.is_ascii_digit()))
                .cloned()
                .collect(),
            loaders: file_loaders(game, &f.game_versions)
                .iter()
                .map(|l| loader_name(l).to_owned())
                .collect(),
            published: Some(f.file_date.clone()).filter(|d| !d.is_empty()),
            artifact: artifact(&f),
        })
        .collect();
    Pack {
        name: mod_.name.clone(),
        versions,
        default,
    }
}

/// Whether `mod_` is a modpack, which is imported rather than added.
fn is_pack(config: &Config, mod_: &Mod) -> bool {
    config.packs.is_some() && mod_.class_id == config.packs
}

fn to_summary(mod_: Mod) -> ModSummary {
    let author = mod_.authors.into_iter().next();
    ModSummary {
        source: ID.to_owned(),
        url: Some(match mod_.links.website_url.filter(|u| !u.is_empty()) {
            Some(url) => url,
            None => format!("{SITE}/projects/{}", mod_.id),
        }),
        id: mod_.id.to_string(),
        name: mod_.name,
        file: None,
        author_url: author.as_ref().and_then(|a| a.url.clone()),
        author: author.map(|a| a.name),
        summary: mod_.summary,
        icon_url: mod_
            .logo
            .and_then(|l| l.thumbnail_url.or(l.url))
            .filter(|u| !u.is_empty()),
        downloads: mod_.download_count.map(|d| d as u64),
        rating: mod_.thumbs_up_count,
        updated: mod_.date_modified.and_then(|d| d.parse().ok()),
        latest_version: None,
        categories: mod_
            .categories
            .into_iter()
            .filter(|c| c.is_class != Some(true))
            .map(|c| Category {
                id: c.id.to_string(),
                name: c.name,
            })
            .collect(),
    }
}

/// CurseForge's sorts (`ModsSearchSortField`), by name, with the number it
/// goes by and whether it's A to Z.
const SORTS: &[(&str, u8, bool)] = &[
    ("relevance", 13, false),
    ("popularity", 2, false),
    ("downloads", 6, false),
    ("updated", 3, false),
    ("newest", 11, false),
    ("rating", 12, false),
    ("name", 4, true),
];

fn sorts() -> Vec<SearchSort> {
    vec![
        SearchSort::new("relevance", tr!("sort-relevance"), Some(SortBy::Relevance)),
        SearchSort::new("popularity", tr!("sort-popular"), None),
        SearchSort::new("downloads", tr!("sort-downloads"), Some(SortBy::Downloads)),
        SearchSort::new("updated", tr!("sort-updated"), Some(SortBy::Updated)),
        SearchSort::new("newest", tr!("sort-newest"), Some(SortBy::Newest)),
        SearchSort::rating("rating", tr!("sort-rating"), "likes"),
        SearchSort::new("name", tr!("sort-name"), Some(SortBy::Name)),
    ]
}

/// The search's parameters, for a search in class `class` sorted by `sort`.
fn search_params(
    config: &Config,
    class: u64,
    filter: &Filter,
    query: &SearchQuery,
    sort: &str,
) -> Vec<(&'static str, String)> {
    let (field, ascending) = SORTS
        .iter()
        .find(|(id, _, _)| *id == sort)
        .map_or((2, false), |(_, field, asc)| (*field, *asc));
    let mut params = vec![
        ("gameId", config.game.to_string()),
        ("classId", class.to_string()),
        ("sortField", field.to_string()),
        (
            "sortOrder",
            if ascending { "asc" } else { "desc" }.to_owned(),
        ),
        ("index", (query.page * PAGE_SIZE).to_string()),
        ("pageSize", PAGE_SIZE.to_string()),
    ];
    if let Some(text) = query.text() {
        params.push(("searchFilter", text.to_owned()));
    }
    // only mods run on a loader, and CurseForge only filters by one
    // together with a game version
    if let Some(v) = &filter.game_version {
        params.push(("gameVersion", v.clone()));
        let loaders = filter.loader_numbers();
        if config.classes.get("mod") == Some(&class) {
            match loaders.as_slice() {
                [] => {}
                [one] => params.push(("modLoaderType", one.to_string())),
                several => params.push((
                    "modLoaderTypes",
                    serde_json::to_string(several).expect("numbers serialize"),
                )),
            }
        }
    }
    let categories: Vec<u64> = (query.categories.iter())
        .filter_map(|c| c.parse().ok())
        .take(10)
        .collect();
    if !categories.is_empty() {
        params.push((
            "categoryIds",
            serde_json::to_string(&categories).expect("numbers serialize"),
        ));
    }
    params
}

/// Reads links to a mod's page (`/minecraft/mc-mods/jei`, maybe with a tab
/// after it), to one of its files (`.../files/4593548` or
/// `.../download/4593548`) and `/projects/<id or slug>`, returning the game's
/// name in the link (if it has one), the id or slug, and the file's id.
fn parse_mod_url(url: &str) -> Option<(Option<String>, String, Option<String>)> {
    let (host, segments) = url_parts(url)?;
    if host != "curseforge.com" && !host.ends_with(".curseforge.com") {
        return None;
    }
    let numeric = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let file = |rest: &[&str]| match rest {
        ["files" | "download", f, ..] if numeric(f) => Some(f.to_string()),
        _ => None,
    };
    match segments.as_slice() {
        ["projects", id, rest @ ..] => Some((None, id.to_string(), file(rest))),
        ["members" | "linkout" | "api", ..] => None,
        [game, _class, slug, rest @ ..] => {
            Some((Some(game.to_string()), slug.to_string(), file(rest)))
        }
        _ => None,
    }
}

/// CurseForge's fingerprint of a file: MurmurHash2 (seed 1) of its bytes,
/// leaving out tabs, line breaks and spaces.
fn fingerprint(bytes: &[u8]) -> u32 {
    const M: u32 = 0x5bd1_e995;
    let data: Vec<u8> = bytes
        .iter()
        .copied()
        .filter(|b| !matches!(b, 9 | 10 | 13 | 32))
        .collect();
    let mut h: u32 = 1 ^ data.len() as u32;
    let (chunks, tail) = data.as_chunks::<4>();
    for chunk in chunks {
        let mut k = u32::from_le_bytes(*chunk);
        k = k.wrapping_mul(M);
        k ^= k >> 24;
        k = k.wrapping_mul(M);
        h = h.wrapping_mul(M);
        h ^= k;
    }
    if !tail.is_empty() {
        for (i, b) in tail.iter().enumerate() {
            h ^= u32::from(*b) << (8 * i);
        }
        h = h.wrapping_mul(M);
    }
    h ^= h >> 13;
    h = h.wrapping_mul(M);
    h ^= h >> 15;
    h
}

#[async_trait]
impl Source for CurseForge {
    fn id(&self) -> &str {
        ID
    }

    fn name(&self) -> String {
        NAME.to_owned()
    }

    fn messages(&self) -> Option<Catalog> {
        Some(crate::MESSAGES)
    }

    fn settings(&self) -> Vec<SettingSpec> {
        vec![api_key_setting()]
    }

    fn ready(&self, settings: Option<&toml::Table>) -> bool {
        api_key(settings).is_some()
    }

    async fn check_settings(&self, settings: Option<&toml::Table>) -> Result<Option<String>> {
        let Some(key) = api_key(settings) else {
            return Ok(None);
        };
        let api = Api { key };
        api.get::<serde_json::Value>("/games", &[("pageSize", "1".to_owned())])
            .await?;
        Ok(Some(tr!("curseforge-key-accepted")))
    }

    async fn resolve(
        &self,
        ctx: &SourceContext<'_>,
        id: &str,
        version: Option<&str>,
    ) -> Result<ResolvedMod> {
        let config = config(ctx)?;
        let api = api(ctx)?;
        let mod_ = api.find(ctx, &config, id).await?;
        if is_pack(&config, &mod_) {
            return Err(error(tr!("curseforge-is-pack", name = mod_.name.as_str())));
        }
        check_version_picked(ctx)?;
        let filter = Filter::new(ctx, &config);
        let files = api.files(ctx.game, mod_.id, &filter).await?;
        let chosen = match (pick(files, version), version) {
            (Some(f), _) => f,
            // A pinned version that doesn't suit is still what was asked
            // for; whatever it doesn't suit shows up as an issue.
            (None, Some(wanted)) => api
                .files(ctx.game, mod_.id, &Filter::default())
                .await
                .ok()
                .and_then(|all| pick(all, Some(wanted)))
                .ok_or_else(|| {
                    error(tr!(
                        "curseforge-no-version",
                        name = mod_.name.as_str(),
                        version = wanted
                    ))
                })?,
            (None, None) => {
                return Err(patchwork_core::Error::no_fit(
                    ID,
                    tr!(
                        "curseforge-no-fit",
                        name = mod_.name.as_str(),
                        what = filter.describe(ctx.game)
                    ),
                ));
            }
        };
        let loaders = file_loaders(ctx.game, &chosen.game_versions);
        let mut resolved = to_resolved(ctx.game, &config, &mod_, chosen);
        look_up_dependencies(&api, &filter, &loaders, &mut resolved).await;
        Ok(resolved)
    }

    /// For files the author doesn't let apps download: the file's page,
    /// unless they've let it be downloaded since.
    async fn download(&self, ctx: &SourceContext<'_>, id: &str, file: &str) -> Result<Download> {
        let api = api(ctx)?;
        let config = config(ctx)?;
        let mod_ = api.find(ctx, &config, id).await?;
        let found: Data<File> = api
            .get(&format!("/mods/{}/files/{file}", mod_.id), &[])
            .await?;
        if let Some(url) = found.data.download_url.as_deref().filter(|u| !u.is_empty()) {
            return Ok(Download::Url(url.to_owned()));
        }
        Ok(Download::NeedsUser {
            page: format!("{}/download/{file}", page(&mod_)),
            expect: found.data.expected(),
        })
    }

    fn lists_versions(&self) -> bool {
        true
    }

    /// Only the files that suit the profile.
    async fn versions(&self, ctx: &SourceContext<'_>, id: &str) -> Result<Versions> {
        let config = config(ctx)?;
        let api = api(ctx)?;
        let mod_ = api.find(ctx, &config, id).await?;
        let filter = Filter::new(ctx, &config);
        Ok(to_versions(api.files(ctx.game, mod_.id, &filter).await?))
    }

    /// Goes by the newest file for each game version and loader, which the
    /// mod lists. Can't tell without an API key.
    async fn fits(
        &self,
        ctx: &SourceContext<'_>,
        id: &str,
        envs: &[GameEnv],
    ) -> Result<Option<Vec<bool>>> {
        let config = config(ctx)?;
        let Ok(api) = api(ctx) else {
            return Ok(None);
        };
        let mod_ = api.find(ctx, &config, id).await?;
        Ok(Some(
            envs.iter()
                .map(|env| Filter::for_env(&config, Some(env)).admits(&mod_.latest_files_indexes))
                .collect(),
        ))
    }

    async fn summary(&self, ctx: &SourceContext<'_>, id: &str) -> Result<Option<ModSummary>> {
        let config = config(ctx)?;
        let api = api(ctx)?;
        Ok(Some(to_summary(api.find(ctx, &config, id).await?)))
    }

    /// Modpacks, the files of which are zips of CurseForge's own modpack
    /// format. Every file is listed, since it's the pack that picks the
    /// game version and the loader. Asks for an API key if there's none,
    /// since a link to CurseForge can't be told apart from one without.
    async fn pack(&self, ctx: &SourceContext<'_>, id: &str) -> Result<Option<Pack>> {
        let config = config(ctx)?;
        if config.packs.is_none() {
            return Ok(None);
        }
        let api = api(ctx)?;
        let mod_ = api.find(ctx, &config, id).await?;
        if !is_pack(&config, &mod_) {
            return Ok(None);
        }
        let files = api.files(ctx.game, mod_.id, &Filter::default()).await?;
        Ok(Some(to_pack(ctx.game, &mod_, files)))
    }

    /// In one request, for the ones that are numbers (all of a modpack's).
    async fn summaries(
        &self,
        ctx: &SourceContext<'_>,
        ids: &[String],
    ) -> Result<Vec<Option<ModSummary>>> {
        let Ok(api) = api(ctx) else {
            return Ok(vec![None; ids.len()]);
        };
        let numbers: Vec<u64> = ids.iter().filter_map(|id| id.parse().ok()).collect();
        let mut found: HashMap<u64, Mod> = HashMap::new();
        for chunk in numbers.chunks(BATCH) {
            found.extend(api.mods(chunk).await?.into_iter().map(|m| (m.id, m)));
        }
        Ok(ids
            .iter()
            .map(|id| {
                id.parse()
                    .ok()
                    .and_then(|n| found.remove(&n))
                    .map(to_summary)
            })
            .collect())
    }

    /// In one request, for pins to a file's id (a modpack's are).
    async fn version_numbers(
        &self,
        ctx: &SourceContext<'_>,
        pins: &[(String, String)],
    ) -> Result<Vec<Option<String>>> {
        let Ok(api) = api(ctx) else {
            return Ok(vec![None; pins.len()]);
        };
        let numbers: Vec<u64> = pins.iter().filter_map(|(_, v)| v.parse().ok()).collect();
        let mut found: HashMap<u64, String> = HashMap::new();
        for chunk in numbers.chunks(BATCH) {
            let body = serde_json::json!({ "fileIds": chunk });
            let files: Data<Vec<File>> = api.post("/mods/files", &body).await?;
            found.extend(files.data.iter().map(|f| (f.id, version_of(f))));
        }
        Ok(pins
            .iter()
            .map(|(_, v)| {
                let number = found.get(&v.parse().ok()?)?;
                (number != v).then(|| number.clone())
            })
            .collect())
    }

    /// Turns a file's id, which links to one give, into its display name.
    async fn version_number(
        &self,
        ctx: &SourceContext<'_>,
        id: &str,
        version: &str,
    ) -> Result<Option<String>> {
        if version.is_empty() || !version.bytes().all(|b| b.is_ascii_digit()) {
            return Ok(None);
        }
        let config = config(ctx)?;
        let Ok(api) = api(ctx) else {
            return Ok(None);
        };
        let mod_ = api.find(ctx, &config, id).await?;
        let found: Option<Data<File>> = api
            .get_found(&format!("/mods/{}/files/{version}", mod_.id), &[])
            .await?;
        Ok(found
            .map(|f| version_of(&f.data))
            .filter(|number| number != version))
    }

    /// Looks the file up by its fingerprint. Without an API key, it can't
    /// tell.
    async fn identify(&self, ctx: &SourceContext<'_>, path: &Path) -> Result<Option<Identified>> {
        let config = config(ctx)?;
        let Ok(api) = api(ctx) else {
            return Ok(None);
        };
        if path.is_dir() {
            return Ok(None);
        }
        let bytes = std::fs::read(path).map_err(|e| error(format!("{}: {e}", path.display())))?;
        let body = serde_json::json!({ "fingerprints": [fingerprint(&bytes)] });
        let found: Data<FingerprintMatches> = api
            .post(&format!("/fingerprints/{}", config.game), &body)
            .await?;
        Ok(found
            .data
            .exact_matches
            .into_iter()
            .next()
            .map(|m| Identified {
                artifact: artifact(&m.file),
                spec: ModSpec {
                    source: ID.to_owned(),
                    id: m.file.mod_id.to_string(),
                    version: Some(version_of(&m.file)),
                },
            }))
    }

    /// The notes of the files that suit the profile, from `version` back,
    /// for the newest few of them.
    async fn changelog(
        &self,
        ctx: &SourceContext<'_>,
        id: &str,
        version: Option<&str>,
    ) -> Result<Vec<ChangelogEntry>> {
        let config = config(ctx)?;
        let api = api(ctx)?;
        let mod_ = api.find(ctx, &config, id).await?;
        let files = api
            .files(ctx.game, mod_.id, &Filter::new(ctx, &config))
            .await?;
        let from = version
            .and_then(|w| files.iter().position(|f| names(f, w)))
            .unwrap_or(0);
        let mut entries = Vec::new();
        for file in files.into_iter().skip(from).take(CHANGELOGS) {
            let notes: Data<String> = api
                .get(
                    &format!("/mods/{}/files/{}/changelog", mod_.id, file.id),
                    &[],
                )
                .await?;
            let notes = html::to_markdown(&notes.data);
            if !notes.is_empty() {
                entries.push(ChangelogEntry {
                    version: Some(version_of(&file)),
                    notes,
                    released: file.file_date.parse::<Timestamp>().ok().map(Released::At),
                });
            }
        }
        Ok(entries)
    }

    /// CurseForge sends `/projects/<id>` on to the mod's page. Its pages
    /// for a file go by the file's id, which a version isn't, so it's
    /// dropped.
    fn mod_url(
        &self,
        _ctx: &SourceContext<'_>,
        id: &str,
        _version: Option<&str>,
    ) -> Option<String> {
        Some(format!("{SITE}/projects/{id}"))
    }

    fn parse_url(&self, ctx: &SourceContext<'_>, url: &str) -> Result<Option<ModSpec>> {
        let Some((game, id, file)) = parse_mod_url(url) else {
            return Ok(None);
        };
        let site = config(ctx)?.site;
        if let (Some(game), Some(expected)) = (&game, &site)
            && !game.eq_ignore_ascii_case(expected)
        {
            return Err(error(tr!(
                "curseforge-other-game",
                url = url,
                game = game.as_str(),
                expected = expected.as_str()
            )));
        }
        Ok(Some(ModSpec {
            source: ID.to_owned(),
            id,
            version: file,
        }))
    }

    fn list_sorts(&self) -> &[SortField] {
        &[
            SortField::Tags,
            SortField::Updated,
            SortField::Dependencies,
            SortField::Dependents,
        ]
    }

    fn search_sorts(&self) -> Vec<SearchSort> {
        sorts()
    }

    /// Category ids are CurseForge's numbers. None without an API key:
    /// searching says why.
    async fn search_categories(&self, ctx: &SourceContext<'_>) -> Result<Vec<Category>> {
        let config = config(ctx)?;
        let Ok(api) = api(ctx) else {
            return Ok(Vec::new());
        };
        let mut found: Vec<Category> = Vec::new();
        for class in config.classes.values() {
            for c in api.categories(config.game, *class).await? {
                let id = c.id.to_string();
                if c.is_class != Some(true) && !found.iter().any(|f| f.id == id) {
                    found.push(Category { id, name: c.name });
                }
            }
        }
        found.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(found)
    }

    /// Pages are 20 mods of one class (see [`Config::search_class`]) that
    /// suit the profile. Without a sort, text searches are by relevance and
    /// the rest by popularity, as on CurseForge's site.
    async fn search(&self, ctx: &SourceContext<'_>, query: &SearchQuery) -> Result<SearchPage> {
        let config = config(ctx)?;
        let sort = query.sort.as_deref().unwrap_or(match query.text() {
            Some(_) => "relevance",
            None => "popularity",
        });
        let Some(class) = config.search_class(&query.kinds) else {
            // none of the kinds asked for are on CurseForge
            return Ok(SearchPage::empty(sort));
        };
        let api = api(ctx)?;
        let filter = Filter::new(ctx, &config);
        if (query.page + 1) * PAGE_SIZE > SEARCH_LIMIT {
            return Ok(SearchPage::empty(sort));
        }
        let params = search_params(&config, class, &filter, query, sort);
        let result: Paged<Mod> = api.get("/mods/search", &params).await?;
        let total = result.pagination.total_count.min(u64::from(SEARCH_LIMIT));
        let shown = u64::from(query.page * PAGE_SIZE) + result.data.len() as u64;
        // CurseForge can't leave categories out itself
        let excluded = |m: &Mod| {
            m.categories
                .iter()
                .any(|c| query.excluded_categories.contains(&c.id.to_string()))
        };
        Ok(SearchPage {
            total: Some(result.pagination.total_count),
            has_more: shown < total,
            items: result
                .data
                .into_iter()
                .filter(|m| !excluded(m))
                .map(to_summary)
                .collect(),
            sort: sort.to_owned(),
        })
    }
}

/// CurseForge's API, asked with the user's key.
struct Api<'a> {
    key: &'a str,
}

impl Api<'_> {
    /// Mod `id`, or the one whose slug it is.
    async fn find(&self, ctx: &SourceContext<'_>, config: &Config, id: &str) -> Result<Mod> {
        let not_found = || {
            error(tr!(
                "curseforge-no-mod",
                id = id,
                game = ctx.game.name.as_str()
            ))
        };
        if id.bytes().all(|b| b.is_ascii_digit()) && !id.is_empty() {
            let found: Data<Mod> = self
                .get_found(&format!("/mods/{id}"), &[])
                .await?
                .ok_or_else(not_found)?;
            if found.data.game_id.is_some_and(|g| g != config.game) {
                return Err(not_found());
            }
            return Ok(found.data);
        }
        for class in config.classes.values().chain(&config.packs) {
            let params = [
                ("gameId", config.game.to_string()),
                ("classId", class.to_string()),
                ("slug", id.to_owned()),
            ];
            let found: Paged<Mod> = self.get("/mods/search", &params).await?;
            if let Some(m) = found.data.into_iter().find(|m| m.slug == id) {
                return Ok(m);
            }
        }
        Err(not_found())
    }

    /// Mod `id`'s files that suit `filter` and can be had, newest first.
    async fn files(&self, game: &GameDef, id: u64, filter: &Filter) -> Result<Vec<File>> {
        let mut all: Vec<File> = Vec::new();
        for page in 0..MAX_FILE_PAGES {
            let mut params = vec![
                ("index", (page * FILES_PAGE).to_string()),
                ("pageSize", FILES_PAGE.to_string()),
            ];
            if let Some(v) = &filter.game_version {
                params.push(("gameVersion", v.clone()));
            }
            let found: Paged<File> = self.get(&format!("/mods/{id}/files"), &params).await?;
            let got = found.data.len() as u64;
            all.extend(found.data);
            if got < u64::from(FILES_PAGE)
                || u64::from((page + 1) * FILES_PAGE) >= found.pagination.total_count
            {
                break;
            }
        }
        all.retain(|f| f.is_available && filter.suits(game, f));
        newest_first(&mut all);
        Ok(all)
    }

    /// The mods `ids` are, as many as there are.
    async fn mods(&self, ids: &[u64]) -> Result<Vec<Mod>> {
        let body = serde_json::json!({ "modIds": ids });
        let found: Data<Vec<Mod>> = self.post("/mods", &body).await?;
        Ok(found.data)
    }

    /// The categories in `class` of `game`, which are only fetched once.
    async fn categories(&self, game: u64, class: u64) -> Result<Vec<CfCategory>> {
        type Known = HashMap<(u64, u64), Vec<CfCategory>>;
        static KNOWN: LazyLock<Mutex<Known>> = LazyLock::new(Mutex::default);
        if let Some(known) = KNOWN.lock().unwrap().get(&(game, class)) {
            return Ok(known.clone());
        }
        let params = [("gameId", game.to_string()), ("classId", class.to_string())];
        let found: Data<Vec<CfCategory>> = self.get("/categories", &params).await?;
        KNOWN
            .lock()
            .unwrap()
            .insert((game, class), found.data.clone());
        Ok(found.data)
    }

    async fn get<T: DeserializeOwned>(&self, path: &str, params: &[(&str, String)]) -> Result<T> {
        let url = url(path, params)?;
        read_json(&url, self.send(&url, None).await?).await
    }

    /// [`Api::get`], with `None` if there's no such thing.
    async fn get_found<T: DeserializeOwned>(
        &self,
        path: &str,
        params: &[(&str, String)],
    ) -> Result<Option<T>> {
        let url = url(path, params)?;
        let response = self.send(&url, None).await?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        read_json(&url, response).await.map(Some)
    }

    async fn post<T: DeserializeOwned>(&self, path: &str, body: &serde_json::Value) -> Result<T> {
        let url = url(path, &[])?;
        read_json(&url, self.send(&url, Some(body)).await?).await
    }

    /// Sends a request with the key, waiting and trying again a few times
    /// if CurseForge says there have been too many. Fails with a blocker if
    /// it doesn't take the key.
    async fn send(&self, url: &str, body: Option<&serde_json::Value>) -> Result<reqwest::Response> {
        const RETRIES: u32 = 4;
        let mut attempt = 0;
        loop {
            let request = match body {
                Some(body) => patchwork_core::http().post(url).json(body),
                None => patchwork_core::http().get(url),
            };
            let response = request
                .header("x-api-key", self.key)
                .header(reqwest::header::ACCEPT, "application/json")
                .send()
                .await
                .map_err(|result| patchwork_core::Error::Reqwest {
                    url: url.to_owned(),
                    result,
                })?;
            match response.status() {
                reqwest::StatusCode::UNAUTHORIZED | reqwest::StatusCode::FORBIDDEN => {
                    return Err(patchwork_core::Error::blocked(
                        tr!("curseforge-key-refused"),
                        tr!("curseforge-key-refused-title"),
                        tr!("curseforge-key-refused-detail"),
                        settings_fix(),
                    ));
                }
                reqwest::StatusCode::TOO_MANY_REQUESTS if attempt < RETRIES => {
                    tokio::time::sleep(Duration::from_secs(1 << attempt)).await;
                    attempt += 1;
                }
                _ => return Ok(response),
            }
        }
    }
}

fn url(path: &str, params: &[(&str, String)]) -> Result<String> {
    reqwest::Url::parse_with_params(&format!("{API}{path}"), params)
        .map(String::from)
        .map_err(|e| error(format!("bad url: {e}")))
}

async fn read_json<T: DeserializeOwned>(url: &str, response: reqwest::Response) -> Result<T> {
    let reqwest_error = |result| patchwork_core::Error::Reqwest {
        url: url.to_owned(),
        result,
    };
    let bytes = response
        .error_for_status()
        .map_err(reqwest_error)?
        .bytes()
        .await
        .map_err(reqwest_error)?;
    Ok(serde_json::from_slice(&bytes)?)
}
