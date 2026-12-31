//! Sources: somewhere mods come from, as core's `Source`.

use std::collections::BTreeMap;
use std::fmt;

use crate::{Error, Os};

/// What can go wrong in a [`Source`]'s call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceError {
    /// A whole sentence, shown to the user.
    Failed(String),
    /// The mod has nothing for the game version, loader or system it's
    /// being resolved for, saying which mod has nothing for what, like
    /// "sodium has no version for Minecraft 1.21.1 with Fabric".
    NoFit(String),
}

impl fmt::Display for SourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SourceError::Failed(m) | SourceError::NoFit(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for SourceError {}

impl From<Error> for SourceError {
    fn from(e: Error) -> Self {
        SourceError::Failed(e.0)
    }
}

impl From<String> for SourceError {
    fn from(message: String) -> Self {
        SourceError::Failed(message)
    }
}

impl From<&str> for SourceError {
    fn from(message: &str) -> Self {
        SourceError::Failed(message.to_owned())
    }
}

pub type SourceResult<T> = std::result::Result<T, SourceError>;

/// What a profile's mods are being resolved for, as core's `GameEnv`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GameEnv {
    /// The game's version.
    pub version: Option<String>,
    /// What the profile picked for the game's other `[env]` axes.
    pub axes: BTreeMap<String, String>,
}

impl GameEnv {
    /// What it says for `axis`, `version` included.
    pub fn get(&self, axis: &str) -> Option<&str> {
        match axis {
            "version" => self.version.as_deref(),
            _ => self.axes.get(axis).map(String::as_str),
        }
    }
}

/// What every [`Source`] call gets.
pub struct SourceContext {
    /// The game's id.
    pub game: String,
    /// The game's name, to use in messages.
    pub game_name: String,
    /// The game's `[sources.<id>]` table, if it has one.
    pub config: Option<toml::Table>,
    /// What the user set of the source's settings.
    pub settings: Option<toml::Table>,
    /// What the profile's mods are being resolved for, if anything's known,
    /// so a source with a file for each game version, loader or system can
    /// pick.
    pub env: Option<GameEnv>,
    /// What patchwork runs on.
    pub os: Os,
}

impl SourceContext {
    /// `key` of [`SourceContext::config`], if it's a string.
    pub fn config_str(&self, key: &str) -> Option<&str> {
        self.config.as_ref()?.get(key)?.as_str()
    }
}

/// Where patchwork should download a mod from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArtifactLocation {
    /// An http or https URL.
    Url { url: String },
    /// A file only the source knows how to download, e.g. because its links
    /// expire: patchwork asks [`Source::download`] for it, by `file`, the
    /// source's own id for it. `name` is its file name.
    Source { file: String, name: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtifactFormat {
    /// A zip, 7z or RAR, unpacked into a folder.
    Archive,
    Dir,
    /// A single file, deployed as it is.
    File,
}

impl ArtifactFormat {
    /// [`ArtifactFormat::Archive`] if `name` looks like one, or else
    /// [`ArtifactFormat::File`].
    pub fn of_name(name: &str) -> Self {
        match is_archive_name(name) {
            true => ArtifactFormat::Archive,
            false => ArtifactFormat::File,
        }
    }
}

/// Whether a file name looks like an archive patchwork can unpack.
pub fn is_archive_name(name: &str) -> bool {
    let ext = name.rsplit_once('.').map_or("", |(_, ext)| ext);
    ["zip", "7z", "rar"]
        .iter()
        .any(|a| ext.eq_ignore_ascii_case(a))
}

/// What a mod needs of a dependency's version.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum VersionReq {
    Any,
    AtLeast(String),
    Exact(String),
}

impl fmt::Display for VersionReq {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VersionReq::Any => write!(f, "*"),
            VersionReq::AtLeast(v) => write!(f, ">={v}"),
            VersionReq::Exact(v) => write!(f, "={v}"),
        }
    }
}

/// Another mod that a mod needs, which is installed with it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Dependency {
    pub source: String,
    pub id: String,
    pub req: VersionReq,
}

/// How sure a source is that a mod needs a [`SoftDependency`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    Optional,
    Unknown,
}

/// Something a mod lists that patchwork doesn't install by itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoftDependency {
    /// `source:id`, if patchwork can get it.
    pub key: Option<String>,
    pub name: Option<String>,
    pub need: Need,
    /// What the mod's author says about it.
    pub notes: Option<String>,
    /// A page about it.
    pub url: Option<String>,
}

/// Exactly which artifact a mod's id and version refer to.
#[derive(Debug, Clone)]
pub struct ResolvedMod {
    /// The canonical id, which profiles and lockfiles keep.
    pub id: String,
    /// A suggested name for it in a profile.
    pub name: String,
    pub version: Option<String>,
    pub artifact: ArtifactLocation,
    pub format: ArtifactFormat,
    pub dependencies: Vec<Dependency>,
    pub soft_dependencies: Vec<SoftDependency>,
    /// Mods it doesn't work with.
    pub incompatible: Vec<Dependency>,
    /// Which game versions it's for, as core's `GameVersions` is written
    /// (`1.20.1`, `>=1.21`, ...), any of which will do.
    pub game_versions: Option<Vec<String>>,
    /// For the game's other `[env]` axes, the values it works with.
    pub env: BTreeMap<String, Vec<String>>,
    /// What sort of thing it is, in the source's own terms.
    pub kind: Option<String>,
    /// Its file's size in bytes.
    pub size: Option<u64>,
}

impl ResolvedMod {
    /// `id` at `version`, from `url`, with nothing else known.
    pub fn new(id: impl Into<String>, version: Option<String>, url: impl Into<String>) -> Self {
        let id = id.into();
        let url = url.into();
        let file = url.split(['?', '#']).next().unwrap_or(&url);
        let file = file.rsplit('/').next().unwrap_or(file);
        Self {
            name: id.clone(),
            format: ArtifactFormat::of_name(file),
            id,
            version,
            artifact: ArtifactLocation::Url { url },
            dependencies: Vec::new(),
            soft_dependencies: Vec::new(),
            incompatible: Vec::new(),
            game_versions: None,
            env: BTreeMap::new(),
            kind: None,
            size: None,
        }
    }
}

/// What a [`Download::NeedsUser`] file should be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpectedFile {
    pub name: String,
    pub size: u64,
    /// In lowercase hex.
    pub sha1: Option<String>,
}

/// How to get an [`ArtifactLocation::Source`] file right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Download {
    Url(String),
    /// The user has to start the download themselves from `page`.
    NeedsUser {
        page: String,
        expect: Option<ExpectedFile>,
    },
}

/// One of the files a mod could be added as; see [`Source::choices`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileChoice {
    /// The id to add the mod with if this is picked.
    pub id: String,
    pub name: String,
    pub size: Option<u64>,
    pub description: Option<String>,
    /// Whether it's a folder of more files, which [`Source::choices`] given
    /// its id lists.
    pub folder: bool,
    /// Whether it looks like it isn't a mod.
    pub not_mod: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Channel {
    #[default]
    Release,
    Beta,
    Alpha,
}

/// One version of a mod.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionInfo {
    /// What [`Source::resolve`] takes to get this version.
    pub number: String,
    pub channel: Channel,
    /// The game versions it works with, as in [`ResolvedMod::game_versions`].
    pub game_versions: Option<Vec<String>>,
}

impl VersionInfo {
    pub fn release(number: impl Into<String>) -> Self {
        Self {
            number: number.into(),
            channel: Channel::Release,
            game_versions: None,
        }
    }
}

/// Every version of a mod, and the one [`Source::resolve`] picks when it
/// isn't asked for one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Versions {
    /// Oldest first, with no number twice.
    pub all: Vec<VersionInfo>,
    pub default: Option<String>,
}

impl Versions {
    /// `versions` listed newest first (repeats left out), with `default`.
    pub fn from_newest_first(
        versions: impl IntoIterator<Item = VersionInfo>,
        default: Option<String>,
    ) -> Self {
        let mut all: Vec<VersionInfo> = Vec::new();
        for v in versions {
            if !v.number.is_empty() && !all.iter().any(|known| known.number == v.number) {
                all.push(v);
            }
        }
        all.reverse();
        Self { all, default }
    }

    /// Releases numbered `numbers`, newest first, the newest being the
    /// default.
    pub fn newest_first(numbers: impl IntoIterator<Item = String>) -> Self {
        let mut versions =
            Self::from_newest_first(numbers.into_iter().map(VersionInfo::release), None);
        versions.default = versions.all.last().map(|v| v.number.clone());
        versions
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Category {
    /// What goes in [`SearchQuery::categories`].
    pub id: String,
    pub name: String,
}

/// Enough about a mod to show it in a list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModSummary {
    pub source: String,
    pub id: String,
    pub name: String,
    /// Which of the mod's files the id picks, for ids that pick one.
    pub file: Option<String>,
    /// Its page.
    pub url: Option<String>,
    pub author: Option<String>,
    pub author_url: Option<String>,
    pub summary: Option<String>,
    pub icon_url: Option<String>,
    pub downloads: Option<u64>,
    pub rating: Option<u64>,
    /// When it was last updated, in RFC 3339.
    pub updated: Option<String>,
    pub latest_version: Option<String>,
    pub categories: Vec<Category>,
}

/// What a [`SearchSort`] orders by, in terms every source shares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortBy {
    Relevance,
    Downloads,
    Updated,
    Newest,
    Rating,
    Name,
}

/// One of the orders a source can sort its search results in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchSort {
    /// What goes in [`SearchQuery::sort`].
    pub id: String,
    /// What to call it, in the user's language.
    pub label: String,
    pub by: Option<SortBy>,
    /// For a [`SortBy::Rating`] sort, what's counted (`likes`, ...).
    pub counts: Option<String>,
}

impl SearchSort {
    pub fn new(id: impl Into<String>, label: impl Into<String>, by: Option<SortBy>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            by,
            counts: None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchQuery {
    pub text: Option<String>,
    /// One of [`Source::search_sorts`], or `None` to pick one.
    pub sort: Option<String>,
    /// Mods must be in at least one of these.
    pub categories: Vec<String>,
    /// Mods in any of these are left out.
    pub excluded_categories: Vec<String>,
    /// Kinds of mod; mods must be one of them. Empty for any.
    pub kinds: Vec<String>,
    /// Zero-based. Sources choose their own page size.
    pub page: u32,
}

impl SearchQuery {
    /// The search text, if there's any to search for.
    pub fn text(&self) -> Option<&str> {
        self.text
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchPage {
    pub items: Vec<ModSummary>,
    /// How many mods match across every page, if known.
    pub total: Option<u64>,
    pub has_more: bool,
    /// The [`SearchSort::id`] the items are in.
    pub sort: String,
}

/// A request for a mod from a source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModSpec {
    pub source: String,
    pub id: String,
    pub version: Option<String>,
}

/// What a profile's mods can be sorted by, from what their source says
/// about them. (Name and source always can.)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortField {
    Tags,
    Dependencies,
    Dependents,
    Updated,
}

impl SortField {
    pub fn as_str(self) -> &'static str {
        match self {
            SortField::Tags => "tags",
            SortField::Dependencies => "dependencies",
            SortField::Dependents => "dependents",
            SortField::Updated => "updated",
        }
    }
}

/// Somewhere mods come from, as core's `Source`, with calls that block:
/// fetch with [`crate::fetch`] or [`crate::fetch_cached`]. Register one
/// with [`crate::Registrar::source`].
pub trait Source: Send + Sync {
    /// The prefix users write, as in `modlinks:Randomizer 4`.
    fn id(&self) -> &str;

    /// What to call it: a name, so not translated.
    fn name(&self) -> String {
        self.id().to_owned()
    }

    /// Whether its mods' pictures are wide, like screenshots, rather than
    /// square icons.
    fn wide_images(&self) -> bool {
        false
    }

    /// Works out exactly which artifact `id` at `version` refers to.
    fn resolve(
        &self,
        ctx: &SourceContext,
        id: &str,
        version: Option<&str>,
    ) -> SourceResult<ResolvedMod>;

    /// How to download `file`, an [`ArtifactLocation::Source`] that
    /// [`Source::resolve`] gave for `id`.
    fn download(&self, _ctx: &SourceContext, _id: &str, _file: &str) -> SourceResult<Download> {
        Err(SourceError::Failed(format!(
            "{} has nothing to download that way",
            self.name()
        )))
    }

    /// The files `id` could be added as, when it doesn't say which. Empty
    /// means it needs no choosing.
    fn choices(&self, _ctx: &SourceContext, _id: &str) -> SourceResult<Vec<FileChoice>> {
        Ok(Vec::new())
    }

    /// Whether [`Source::versions`] can list versions.
    fn lists_versions(&self) -> bool {
        false
    }

    /// Every version of `id` that can be asked for.
    fn versions(&self, _ctx: &SourceContext, _id: &str) -> SourceResult<Versions> {
        Err(SourceError::Failed(format!(
            "{} can't list a mod's versions",
            self.name()
        )))
    }

    /// What a search would show for `id`.
    fn summary(&self, _ctx: &SourceContext, _id: &str) -> SourceResult<Option<ModSummary>> {
        Ok(None)
    }

    /// A link to `id`'s page, pinning `version` if the source's URLs can.
    fn mod_url(&self, _ctx: &SourceContext, _id: &str, _version: Option<&str>) -> Option<String> {
        None
    }

    /// Recognizes a link to one of this source's mods. `Ok(None)` means it
    /// isn't one. It can't fetch.
    fn parse_url(&self, _ctx: &SourceContext, _url: &str) -> SourceResult<Option<ModSpec>> {
        Ok(None)
    }

    /// What a profile's mods from it can be sorted by.
    fn list_sorts(&self) -> &[SortField] {
        &[]
    }

    /// The orders [`Source::search`] can return mods in, the usual ones
    /// first. Empty means it can't be searched.
    fn search_sorts(&self) -> Vec<SearchSort> {
        Vec::new()
    }

    /// The categories searches can be narrowed to for this game.
    fn search_categories(&self, _ctx: &SourceContext) -> SourceResult<Vec<Category>> {
        Ok(Vec::new())
    }

    /// Finds mods for this game. `query.sort` is one of
    /// [`Source::search_sorts`], if it's set.
    fn search(&self, _ctx: &SourceContext, _query: &SearchQuery) -> SourceResult<SearchPage> {
        Err(SourceError::Failed(format!(
            "{} can't be searched",
            self.name()
        )))
    }
}
