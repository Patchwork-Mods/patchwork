//! Mods from GameBanana, through the API its own site uses (`apiv11`, which
//! isn't documented and is read leniently).
//!
//! Ids are the number in a mod page's address: `gamebanana:53687` for
//! gamebanana.com/mods/53687. A mod can have several files at once, and
//! they come in two sorts: uploads of the same thing that the author hasn't
//! archived yet (`helper-b35f42c2.zip` and `helper-b6c60853.zip`), and
//! different things (a collab's map pack and its audio). Files are told
//! apart by their names with versions and GameBanana's random suffixes
//! taken out (see [`line`]): `strawberryjamaudioa_v*.zip`. A mod whose
//! files are all one line is just its number; one with several is
//! `<number>/<line>`, and [`Source::choices`] offers each line. Without a
//! line, the newest file is taken.
//!
//! GameBanana only lists the files that haven't been archived, so only those
//! versions can be asked for. A file's version is what the Everest catalog
//! says (below), or its description if that's a version (`v1.7.10`), or the
//! version of the mod update that added it, or, for the newest file of a
//! mod with one line, the mod's own version, or failing all of those the
//! file's id.
//!
//! What a mod needs is free text with links on GameBanana, so it's only
//! offered ([`SoftDependency`]s), unless the game has a catalog that says:
//!
//! ```toml
//! [sources.gamebanana]
//! game = 6460          # the number in the game's page's address
//! catalog = "everest"  # Celeste's: see [`everest`]
//! unpack = false       # deploy archives as they are (Everest loads zips)
//! ```

mod everest;

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use async_trait::async_trait;
use jiff::Timestamp;
use patchwork_core::Result;
use patchwork_core::changelog::{ChangelogEntry, Released};
use patchwork_core::compat::EnvSupport;
use patchwork_core::i18n::{Catalog, Message};
use patchwork_core::order::SortField;
use patchwork_core::search::{Category, ModSummary, SearchPage, SearchQuery, SearchSort, SortBy};
use patchwork_core::settings::{SettingKind, SettingSpec};
use patchwork_core::source::{
    ArtifactFormat, ArtifactLocation, Dependency, Download, FileChoice, ModSpec, Need, ResolvedMod,
    SoftDependency, Source, SourceContext, VersionReq, is_archive_name, url_parts,
};
use patchwork_core::versions::Versions;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};

use crate::pattern;

const ID: &str = "gamebanana";
const SITE: &str = "https://gamebanana.com";
const API: &str = "https://gamebanana.com/apiv11";
/// GameBanana's listings' page size; searches ignore it and use 15.
const PAGE_SIZE: u32 = 20;
/// The most updates GameBanana lists at once.
const UPDATES_PAGE: u32 = 50;

/// Note on a dependency that's on GameBanana, but not as a mod.
pub(crate) const NOT_A_MOD: &str = "gamebanana-not-a-mod";

pub struct GameBanana;

// --- API Responses ---
//
// GameBanana's API is PHP's: an object with nothing in it comes as `[]`,
// and fields come and go, so anything that isn't a plain value is read with
// `lenient`, which takes what it can't read as missing.

fn lenient<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(
    d: D,
) -> std::result::Result<T, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}

#[derive(Debug, Clone, Default, Deserialize)]
struct Profile {
    #[serde(rename = "_idRow")]
    id: u64,
    #[serde(rename = "_sName", default)]
    name: String,
    #[serde(rename = "_bIsTrashed", default)]
    trashed: bool,
    #[serde(rename = "_bIsWithheld", default)]
    withheld: bool,
    #[serde(rename = "_bIsPrivate", default)]
    private: bool,
    #[serde(rename = "_sDescription", default, deserialize_with = "lenient")]
    description: Option<String>,
    #[serde(rename = "_sVersion", default, deserialize_with = "lenient")]
    version: Option<String>,
    #[serde(rename = "_sProfileUrl", default, deserialize_with = "lenient")]
    url: Option<String>,
    #[serde(rename = "_aGame", default, deserialize_with = "lenient")]
    game: Option<GameRef>,
    #[serde(rename = "_aSubmitter", default, deserialize_with = "lenient")]
    submitter: Option<Member>,
    #[serde(rename = "_aFiles", default, deserialize_with = "lenient")]
    files: Vec<File>,
    /// `[name, link]` pairs.
    #[serde(rename = "_aRequirements", default, deserialize_with = "lenient")]
    requirements: Vec<Vec<String>>,
    #[serde(
        rename = "_aAlternateFileSources",
        default,
        deserialize_with = "lenient"
    )]
    elsewhere: Vec<Elsewhere>,
    #[serde(rename = "_aPreviewMedia", default, deserialize_with = "lenient")]
    preview: Option<Preview>,
    #[serde(rename = "_aCategory", default, deserialize_with = "lenient")]
    category: Option<CategoryRef>,
    #[serde(rename = "_aSuperCategory", default, deserialize_with = "lenient")]
    super_category: Option<CategoryRef>,
    #[serde(rename = "_nDownloadCount", default, deserialize_with = "lenient")]
    downloads: Option<u64>,
    #[serde(rename = "_nLikeCount", default, deserialize_with = "lenient")]
    likes: Option<u64>,
    #[serde(rename = "_tsDateUpdated", default, deserialize_with = "lenient")]
    updated: Option<i64>,
    #[serde(rename = "_tsDateModified", default, deserialize_with = "lenient")]
    modified: Option<i64>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct GameRef {
    #[serde(rename = "_idRow")]
    id: u64,
    #[serde(rename = "_sName", default)]
    name: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct Member {
    #[serde(rename = "_sName", default)]
    name: String,
    #[serde(rename = "_sProfileUrl", default)]
    url: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct File {
    #[serde(rename = "_idRow")]
    id: u64,
    #[serde(rename = "_sFile", default)]
    name: String,
    #[serde(rename = "_nFilesize", default, deserialize_with = "lenient")]
    size: Option<u64>,
    #[serde(rename = "_tsDateAdded", default, deserialize_with = "lenient")]
    added: i64,
    #[serde(rename = "_sDescription", default, deserialize_with = "lenient")]
    description: String,
    #[serde(rename = "_sDownloadUrl", default, deserialize_with = "lenient")]
    download: Option<String>,
    #[serde(rename = "_sAvState", default, deserialize_with = "lenient")]
    av_state: Option<String>,
    #[serde(rename = "_sAvResult", default, deserialize_with = "lenient")]
    av_result: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct Elsewhere {
    #[serde(default)]
    url: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct Preview {
    #[serde(rename = "_aImages", default, deserialize_with = "lenient")]
    images: Vec<Image>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct Image {
    #[serde(rename = "_sBaseUrl", default)]
    base: String,
    #[serde(rename = "_sFile", default)]
    file: String,
    #[serde(rename = "_sFile220", default)]
    file220: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct CategoryRef {
    #[serde(rename = "_idRow", default)]
    id: Option<u64>,
    #[serde(rename = "_sName", default)]
    name: String,
    #[serde(rename = "_sProfileUrl", default)]
    url: Option<String>,
}

impl CategoryRef {
    /// Its id, which listings only give in its link (`/mods/cats/6800`).
    fn id(&self) -> Option<u64> {
        self.id
            .or_else(|| self.url.as_deref()?.rsplit('/').next()?.parse().ok())
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
struct Records<T> {
    #[serde(rename = "_aMetadata", default, deserialize_with = "lenient")]
    metadata: Metadata,
    #[serde(rename = "_aRecords", default)]
    records: Vec<T>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct Metadata {
    #[serde(rename = "_nRecordCount", default)]
    count: Option<u64>,
    #[serde(rename = "_nPerpage", default)]
    per_page: Option<u64>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct Update {
    #[serde(rename = "_sName", default, deserialize_with = "lenient")]
    name: String,
    #[serde(rename = "_sVersion", default, deserialize_with = "lenient")]
    version: Option<String>,
    #[serde(rename = "_aFileRowIds", default, deserialize_with = "lenient")]
    files: Vec<u64>,
    #[serde(rename = "_aChangeLog", default, deserialize_with = "lenient")]
    changes: Vec<Change>,
    #[serde(rename = "_tsDateAdded", default, deserialize_with = "lenient")]
    added: Option<i64>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct Change {
    #[serde(default)]
    text: String,
}

/// A mod in a listing or a search.
#[derive(Debug, Clone, Default, Deserialize)]
struct Listed {
    #[serde(rename = "_idRow")]
    id: u64,
    #[serde(rename = "_sModelName", default)]
    model: String,
    #[serde(rename = "_sName", default)]
    name: String,
    #[serde(rename = "_sProfileUrl", default, deserialize_with = "lenient")]
    url: Option<String>,
    #[serde(rename = "_sVersion", default, deserialize_with = "lenient")]
    version: Option<String>,
    #[serde(rename = "_aSubmitter", default, deserialize_with = "lenient")]
    submitter: Option<Member>,
    #[serde(rename = "_aPreviewMedia", default, deserialize_with = "lenient")]
    preview: Option<Preview>,
    #[serde(rename = "_aRootCategory", default, deserialize_with = "lenient")]
    category: Option<CategoryRef>,
    #[serde(rename = "_nLikeCount", default, deserialize_with = "lenient")]
    likes: Option<u64>,
    #[serde(rename = "_tsDateUpdated", default, deserialize_with = "lenient")]
    updated: Option<i64>,
    #[serde(rename = "_tsDateModified", default, deserialize_with = "lenient")]
    modified: Option<i64>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct ApiError {
    #[serde(rename = "_sErrorCode")]
    code: String,
    #[serde(rename = "_sErrorMessage", default)]
    message: Option<String>,
}

// --- End API Responses ---

fn error(message: impl Into<String>) -> patchwork_core::Error {
    patchwork_core::Error::Source {
        source_id: ID.to_owned(),
        message: message.into(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum CatalogKind {
    /// The Everest update checker's, for Celeste.
    Everest,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    game: u64,
    #[serde(default)]
    catalog: Option<CatalogKind>,
    #[serde(default = "yes")]
    unpack: bool,
}

fn yes() -> bool {
    true
}

fn config(ctx: &SourceContext<'_>) -> Result<Config> {
    ctx.config
        .cloned()
        .ok_or_else(|| error(tr!("gamebanana-not-for-game", game = ctx.game.id.as_str())))?
        .try_into()
        .map_err(|e| error(format!("bad [sources.gamebanana] for {}: {e}", ctx.game.id)))
}

/// A mod's id: its number, and which of its files' lines, if it says.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ModId<'a> {
    number: u64,
    line: Option<&'a str>,
}

impl<'a> ModId<'a> {
    fn parse(id: &'a str) -> Result<Self> {
        let (number, line) = match id.split_once('/') {
            Some((number, line)) => (number, Some(line).filter(|l| !l.is_empty())),
            None => (id, None),
        };
        let number = number
            .trim()
            .parse()
            .map_err(|_| error(tr!("gamebanana-bad-id", id = id)))?;
        Ok(ModId { number, line })
    }
}

// --- Files, lines and versions ---

/// Which line of a mod's files `name` belongs to: the name with GameBanana's
/// random suffix (`-b35f42c2`, `_3f26b`) and every number taken out, so
/// `strawberryjamaudioa_v104_66276.zip` is `strawberryjamaudioa_v*.zip`.
pub(crate) fn line(name: &str) -> String {
    let (stem, extension) = match name.rfind('.') {
        Some(dot) if dot > 0 && name[dot + 1..].chars().any(|c| c.is_ascii_alphabetic()) => {
            name.split_at(dot)
        }
        _ => (name, ""),
    };
    let (stem, suffixed) = strip_suffix(stem);
    let mut out = String::new();
    let mut chars = stem.chars().peekable();
    while let Some(c) = chars.next() {
        if !c.is_ascii_digit() {
            out.push(c);
            continue;
        }
        // digits, and dots between them
        while let Some(&next) = chars.peek() {
            if next.is_ascii_digit() {
                chars.next();
            } else if next == '.' {
                let mut ahead = chars.clone();
                ahead.next();
                if ahead.peek().is_some_and(char::is_ascii_digit) {
                    chars.next();
                } else {
                    break;
                }
            } else {
                break;
            }
        }
        out.push('*');
    }
    if suffixed {
        out.push('*');
    }
    while out.contains("**") {
        out = out.replace("**", "*");
    }
    out.push_str(extension);
    out
}

/// `stem` without GameBanana's suffix: `-` or `_` and five or eight hex
/// digits, which it adds to a name that's been uploaded before. To tell
/// it from a word (`skin_faded`), it has to have a number in it or come
/// after one (`lunatichelper-111_eeddc`).
fn strip_suffix(stem: &str) -> (&str, bool) {
    for len in [8, 5] {
        if stem.len() <= len + 1 || !stem.is_char_boundary(stem.len() - len - 1) {
            continue;
        }
        let (head, tail) = stem.split_at(stem.len() - len - 1);
        let mut tail = tail.chars();
        let sep = tail.next();
        let hex = tail.as_str();
        if matches!(sep, Some('-' | '_'))
            && hex
                .chars()
                .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
            && (hex.chars().any(|c| c.is_ascii_digit())
                || head.ends_with(|c: char| c.is_ascii_digit()))
        {
            return (head, true);
        }
    }
    (stem, false)
}

/// The version a file's description gives, if that's all it is: `v1.7.10`,
/// `Version 1.40.12` or `1.2`, but not `Map Pack` or `2`.
fn described_version(description: &str) -> Option<&str> {
    let text = description.trim();
    let lower = text.to_ascii_lowercase();
    let mut prefixed = false;
    let mut rest = text;
    for prefix in ["version", "ver.", "ver", "v"] {
        if lower.starts_with(prefix) {
            rest = text[prefix.len()..].trim_start();
            prefixed = true;
            break;
        }
    }
    let ok = rest.starts_with(|c: char| c.is_ascii_digit())
        && rest
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'))
        && (prefixed || rest.contains('.'));
    ok.then_some(rest)
}

/// A version as an author wrote it, without a leading `v` (`v1.0.3`).
fn clean_version(version: Option<&str>) -> Option<String> {
    let v = version?.trim();
    let v = match v.strip_prefix(['v', 'V']) {
        Some(rest) if rest.starts_with(|c: char| c.is_ascii_digit()) => rest,
        _ => v,
    };
    (!v.is_empty()).then(|| v.to_owned())
}

/// A mod's files, newest first, with what's needed to tell their lines and
/// versions.
struct Files {
    files: Vec<File>,
    /// Each file's line, in the same order.
    lines: Vec<String>,
}

impl Files {
    fn new(mut files: Vec<File>) -> Self {
        files.sort_by(|a, b| b.added.cmp(&a.added).then(b.id.cmp(&a.id)));
        let lines = files.iter().map(|f| line(&f.name)).collect();
        Files { files, lines }
    }

    /// Each line once, newest first.
    fn distinct_lines(&self) -> Vec<&str> {
        let mut seen: Vec<&str> = Vec::new();
        for line in &self.lines {
            if !seen.contains(&line.as_str()) {
                seen.push(line);
            }
        }
        seen
    }

    /// The files `line` picks (all of them without one), newest first: the
    /// files of that line, or if there are none (it was written by hand, or
    /// GameBanana renamed the files), those it matches as a pattern.
    fn in_line<'a>(&'a self, line: Option<&'a str>) -> impl Iterator<Item = &'a File> + 'a {
        let exact = line.is_some_and(|p| self.lines.iter().any(|l| l == p));
        self.files
            .iter()
            .zip(&self.lines)
            .filter(move |(f, l)| match line {
                None => true,
                Some(p) if exact => l.as_str() == p,
                Some(p) => pattern::matches(p, &f.name),
            })
            .map(|(f, _)| f)
    }

    /// The id to keep the mod by with `file` picked: its number alone if all
    /// its files are one line, or else with the file's line.
    fn canonical_id(&self, number: u64, file: &File) -> String {
        canonical_id(number, self.distinct_lines().len(), &file.name)
    }
}

fn canonical_id(number: u64, lines: usize, file_name: &str) -> String {
    match lines {
        0 | 1 => number.to_string(),
        _ => format!("{number}/{}", line(file_name)),
    }
}

/// How the files of one mod are numbered as versions (see the module's
/// docs).
struct Versioning<'a> {
    profile: &'a Profile,
    files: &'a Files,
    updates: &'a [Update],
    catalog: Option<&'a everest::Everest>,
}

impl Versioning<'_> {
    fn version(&self, file: &File) -> String {
        if let Some(v) = self.catalog.and_then(|c| c.version_of(file.id)) {
            return v.to_owned();
        }
        if let Some(v) = described_version(&file.description) {
            return v.to_owned();
        }
        let from_update = self.updates.iter().find_map(|u| {
            u.files
                .contains(&file.id)
                .then(|| clean_version(u.version.as_deref()))
                .flatten()
        });
        if let Some(v) = from_update {
            return v.to_owned();
        }
        let newest = self.files.files.first().is_some_and(|f| f.id == file.id);
        if newest
            && self.files.distinct_lines().len() == 1
            && let Some(v) = clean_version(self.profile.version.as_deref())
        {
            return v;
        }
        file.id.to_string()
    }

    /// Whether working out `file`'s version needs the mod's updates.
    fn needs_updates(&self, file: &File) -> bool {
        self.catalog.and_then(|c| c.version_of(file.id)).is_none()
            && described_version(&file.description).is_none()
    }
}

// --- Requests ---

/// GETs `path` from the API and reads its JSON, turning GameBanana's own
/// errors (which can come with a 200) into ours. `Ok(None)` is for
/// something that isn't there.
async fn fetch<T: DeserializeOwned>(path: &str, params: &[(&str, String)]) -> Result<Option<T>> {
    let url = reqwest::Url::parse_with_params(&format!("{API}{path}"), params)
        .map_err(|e| error(format!("bad url: {e}")))?;
    let shown = url.to_string();
    let reqwest_error = |result: reqwest::Error| patchwork_core::Error::Reqwest {
        url: shown.clone(),
        result: result.without_url(),
    };
    let response = patchwork_core::http()
        .get(url)
        .send()
        .await
        .map_err(reqwest_error)?;
    let status = response.status();
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err(error(tr!("gamebanana-rate-limited")));
    }
    let bytes = response.bytes().await.map_err(reqwest_error)?;
    if let Ok(e) = serde_json::from_slice::<ApiError>(&bytes) {
        if e.code == "NO_SUCH_RECORD" {
            return Ok(None);
        }
        let message = e.message.unwrap_or(e.code);
        return Err(error(tr!(
            "gamebanana-api-error",
            message = message.as_str()
        )));
    }
    if status == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !status.is_success() {
        let message = status.to_string();
        return Err(error(tr!(
            "gamebanana-api-error",
            message = message.as_str()
        )));
    }
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|e| error(format!("unexpected answer from {shown}: {e}")))
}

/// [`fetch`], for things that are always there.
async fn get_json<T: DeserializeOwned>(path: &str, params: &[(&str, String)]) -> Result<T> {
    fetch(path, params)
        .await?
        .ok_or_else(|| error(tr!("gamebanana-api-error", message = path)))
}

/// The mod numbered `number`, once it's known it can be had.
async fn profile(number: u64) -> Result<Profile> {
    let id = number.to_string();
    let p: Profile = fetch(&format!("/Mod/{number}/ProfilePage"), &[])
        .await?
        .ok_or_else(|| error(tr!("gamebanana-no-mod", id = id.as_str())))?;
    let name = p.name.as_str();
    if p.trashed {
        return Err(error(tr!(
            "gamebanana-trashed",
            name = name,
            id = id.as_str()
        )));
    }
    if p.withheld {
        return Err(error(tr!(
            "gamebanana-withheld",
            name = name,
            id = id.as_str()
        )));
    }
    if p.private {
        return Err(error(tr!(
            "gamebanana-private",
            name = name,
            id = id.as_str()
        )));
    }
    Ok(p)
}

/// The mod numbered `number`, checked to be one of `config`'s game's.
async fn game_profile(ctx: &SourceContext<'_>, config: &Config, number: u64) -> Result<Profile> {
    let p = profile(number).await?;
    if let Some(game) = &p.game
        && game.id != config.game
    {
        let id = number.to_string();
        return Err(error(tr!(
            "gamebanana-other-game",
            name = p.name.as_str(),
            id = id.as_str(),
            other = game.name.as_str(),
            game = ctx.game.name.as_str()
        )));
    }
    Ok(p)
}

/// The mod's newest updates, newest first: enough to number its current
/// files, and for a changelog.
async fn updates(number: u64) -> Result<Vec<Update>> {
    let found: Records<Update> = get_json(
        &format!("/Mod/{number}/Updates"),
        &[
            ("_nPage", "1".to_owned()),
            ("_nPerpage", UPDATES_PAGE.to_string()),
        ],
    )
    .await?;
    Ok(found.records)
}

/// The catalog `config` names, if any.
async fn catalog(config: &Config) -> Result<Option<std::sync::Arc<everest::Everest>>> {
    match config.catalog {
        Some(CatalogKind::Everest) => everest::Everest::get().await.map(Some),
        None => Ok(None),
    }
}

/// Where `link`, a GameBanana page, says a mod is: its number, for links to
/// mods. Old links (`/gamefiles/9807`) are numbered from before GameBanana
/// made every sort of file a mod, so they're followed to where they go
/// now; their numbers are other mods'.
async fn linked_mod(link: &str) -> Option<u64> {
    static FOLLOWED: LazyLock<Mutex<HashMap<String, Option<u64>>>> = LazyLock::new(Mutex::default);
    let (host, segments) = url_parts(link)?;
    if host != "gamebanana.com" {
        return None;
    }
    match segments.as_slice() {
        ["mods", number, ..] => return number.parse().ok(),
        [_, number, ..] if number.parse::<u64>().is_ok() => {}
        _ => return None,
    }
    if let Some(known) = FOLLOWED.lock().unwrap().get(link) {
        return *known;
    }
    let now = patchwork_core::http().head(link).send().await.ok()?;
    let found = match url_parts(now.url().as_str()) {
        Some((_, segments)) => match segments.as_slice() {
            ["mods", number, ..] => number.parse().ok(),
            _ => None,
        },
        None => None,
    };
    FOLLOWED.lock().unwrap().insert(link.to_owned(), found);
    found
}

fn page(number: u64) -> String {
    format!("{SITE}/mods/{number}")
}

fn icon(preview: Option<&Preview>) -> Option<String> {
    let image = preview?.images.first()?;
    let file = image.file220.as_deref().unwrap_or(&image.file);
    Some(format!("{}/{file}", image.base))
}

fn timestamp(seconds: Option<i64>) -> Option<Timestamp> {
    Timestamp::from_second(seconds?).ok()
}

/// What virus scanning says about `file`, if it's anything but clean.
fn flagged(file: &File) -> Option<&str> {
    let done = file.av_state.as_deref() == Some("done");
    let result = file.av_result.as_deref()?.trim();
    (done && !result.is_empty() && result != "clean").then_some(result)
}

fn to_summary(p: Profile, id: String, file: Option<String>, latest: Option<String>) -> ModSummary {
    let categories = [p.super_category.as_ref(), p.category.as_ref()]
        .into_iter()
        .flatten()
        .filter_map(|c| {
            Some(Category {
                id: c.id()?.to_string(),
                name: c.name.clone(),
            })
        })
        .collect();
    ModSummary {
        source: ID.to_owned(),
        url: Some(p.url.clone().unwrap_or_else(|| page(p.id))),
        author: p.submitter.as_ref().map(|s| s.name.clone()),
        author_url: p.submitter.as_ref().and_then(|s| s.url.clone()),
        icon_url: icon(p.preview.as_ref()),
        summary: p.description.filter(|d| !d.trim().is_empty()),
        downloads: p.downloads,
        rating: p.likes,
        updated: timestamp(p.updated.or(p.modified)),
        latest_version: latest,
        file,
        categories,
        name: p.name,
        id,
    }
}

fn listed_summary(m: Listed) -> ModSummary {
    let categories = m
        .category
        .iter()
        .filter_map(|c| {
            Some(Category {
                id: c.id()?.to_string(),
                name: c.name.clone(),
            })
        })
        .collect();
    ModSummary {
        source: ID.to_owned(),
        url: Some(m.url.clone().unwrap_or_else(|| page(m.id))),
        author: m.submitter.as_ref().map(|s| s.name.clone()),
        author_url: m.submitter.as_ref().and_then(|s| s.url.clone()),
        icon_url: icon(m.preview.as_ref()),
        summary: None,
        downloads: None,
        rating: m.likes,
        updated: timestamp(m.updated.or(m.modified)),
        latest_version: clean_version(m.version.as_deref()),
        file: None,
        categories,
        name: m.name,
        id: m.id.to_string(),
    }
}

/// Names a file in a summary or a choice: its description, or its name.
fn file_label(file: &File) -> String {
    match file.description.trim() {
        "" => file.name.clone(),
        description => description.to_owned(),
    }
}

/// What GameBanana's listings are sorted by, and what its searches are.
fn sorts() -> Vec<SearchSort> {
    vec![
        SearchSort::new("relevance", tr!("sort-relevance"), Some(SortBy::Relevance)),
        SearchSort::new("downloads", tr!("sort-downloads"), Some(SortBy::Downloads)),
        SearchSort::new("updated", tr!("sort-updated"), Some(SortBy::Updated)),
        SearchSort::new("newest", tr!("sort-newest"), Some(SortBy::Newest)),
        SearchSort::rating("likes", tr!("sort-rating"), "likes"),
        SearchSort::new("name", tr!("sort-name"), Some(SortBy::Name)),
    ]
}

/// A listing's `_sSort` for a sort's id.
fn listing_sort(sort: &str) -> &'static str {
    match sort {
        "updated" => "Generic_LatestUpdated",
        "newest" => "Generic_Newest",
        "likes" => "Generic_MostLiked",
        "name" => "Generic_Alphabetically",
        _ => "Generic_MostDownloaded",
    }
}

/// A search's `_sOrder` for a sort's id. Searches can't sort by name or
/// likes, so those go by how well mods match, and downloads by popularity.
fn search_order(sort: &str) -> &'static str {
    match sort {
        "downloads" | "likes" => "popularity",
        "updated" => "udate",
        "newest" => "date",
        _ => "best_match",
    }
}

#[async_trait]
impl Source for GameBanana {
    fn id(&self) -> &str {
        ID
    }

    fn name(&self) -> String {
        "GameBanana".to_owned()
    }

    fn game_settings(&self) -> Option<Vec<SettingSpec>> {
        Some(vec![
            SettingSpec::new("game", tr!("gamebanana-game"), SettingKind::Number)
                .help(tr!("gamebanana-game-help")),
        ])
    }

    fn wide_images(&self) -> bool {
        true
    }

    fn messages(&self) -> Option<Catalog> {
        Some(crate::MESSAGES)
    }

    async fn resolve(
        &self,
        ctx: &SourceContext<'_>,
        id: &str,
        version: Option<&str>,
    ) -> Result<ResolvedMod> {
        let config = config(ctx)?;
        let mod_id = ModId::parse(id)?;
        let p = game_profile(ctx, &config, mod_id.number).await?;
        let catalog = catalog(&config).await?;
        let files = Files::new(p.files.clone());
        if files.files.is_empty() {
            return Err(match p.elsewhere.first() {
                Some(other) => patchwork_core::Error::no_fit(
                    ID,
                    tr!(
                        "gamebanana-only-elsewhere",
                        name = p.name.as_str(),
                        url = other.url.as_str()
                    ),
                ),
                None => patchwork_core::Error::no_fit(
                    ID,
                    tr!("gamebanana-no-files", name = p.name.as_str()),
                ),
            });
        }
        let candidates: Vec<&File> = files.in_line(mod_id.line).collect();
        let Some(newest) = candidates.first() else {
            return Err(patchwork_core::Error::no_fit(
                ID,
                tr!(
                    "gamebanana-no-matching-file",
                    name = p.name.as_str(),
                    line = mod_id.line.unwrap_or_default()
                ),
            ));
        };
        let mut versioning = Versioning {
            profile: &p,
            files: &files,
            updates: &[],
            catalog: catalog.as_deref(),
        };
        let fetched;
        let needs_updates = match version {
            None => versioning.needs_updates(newest),
            Some(_) => candidates.iter().any(|f| versioning.needs_updates(f)),
        };
        if needs_updates {
            fetched = updates(p.id).await.unwrap_or_default();
            versioning.updates = &fetched;
        }
        let file = match version {
            None => *newest,
            Some(wanted) => candidates
                .iter()
                .find(|f| versioning.version(f) == wanted)
                .or_else(|| candidates.iter().find(|f| f.id.to_string() == wanted))
                .copied()
                .ok_or_else(|| {
                    error(tr!(
                        "gamebanana-no-version",
                        name = p.name.as_str(),
                        version = wanted
                    ))
                })?,
        };
        if let Some(result) = flagged(file) {
            return Err(error(tr!(
                "gamebanana-flagged",
                file = file.name.as_str(),
                result = result
            )));
        }
        let canonical = files.canonical_id(p.id, file);

        let mut dependencies = Vec::new();
        let mut soft_dependencies = Vec::new();
        let known = catalog.as_deref().is_some_and(|c| c.knows(file.id));
        if let Some(catalog) = catalog.as_deref().filter(|_| known) {
            let (needed, optional) = catalog.needs(file.id);
            for (need, required) in needed
                .iter()
                .map(|n| (n, true))
                .chain(optional.iter().map(|n| (n, false)))
            {
                match catalog.locate(&need.name) {
                    Some(everest::Located::Mod { id }) if required => {
                        if id != canonical && !dependencies.iter().any(|d: &Dependency| d.id == id)
                        {
                            dependencies.push(Dependency {
                                source: ID.to_owned(),
                                id,
                                req: VersionReq::AtLeast(need.version.clone()),
                            });
                        }
                    }
                    Some(everest::Located::Mod { id }) => {
                        let key = patchwork_core::lock::mod_key(ID, &id);
                        if id != canonical
                            && !soft_dependencies
                                .iter()
                                .any(|s: &SoftDependency| s.key.as_deref() == Some(key.as_str()))
                        {
                            soft_dependencies.push(SoftDependency {
                                key: Some(key),
                                name: Some(need.name.clone()),
                                need: Need::Optional,
                                notes: None,
                                note: None,
                                url: None,
                            });
                        }
                    }
                    Some(everest::Located::Elsewhere { url, kind }) => {
                        soft_dependencies.push(SoftDependency {
                            key: None,
                            name: Some(need.name.clone()),
                            need: if required {
                                Need::Unknown
                            } else {
                                Need::Optional
                            },
                            notes: None,
                            note: Some(Message::new(NOT_A_MOD).arg("kind", kind.as_str())),
                            url: Some(url),
                        });
                    }
                    None => soft_dependencies.push(SoftDependency {
                        key: None,
                        name: Some(need.name.clone()),
                        need: if required {
                            Need::Unknown
                        } else {
                            Need::Optional
                        },
                        notes: None,
                        note: None,
                        url: None,
                    }),
                }
            }
        } else {
            for requirement in &p.requirements {
                let [name, link, ..] = requirement.as_slice() else {
                    continue;
                };
                let key = match linked_mod(link).await {
                    Some(number) if number != p.id => {
                        Some(patchwork_core::lock::mod_key(ID, &number.to_string()))
                    }
                    Some(_) => continue,
                    None => None,
                };
                soft_dependencies.push(SoftDependency {
                    key,
                    name: Some(name.clone()).filter(|n| !n.trim().is_empty()),
                    need: Need::Unknown,
                    notes: None,
                    note: None,
                    url: Some(link.clone()).filter(|l| !l.trim().is_empty()),
                });
            }
        }

        let format = match (is_archive_name(&file.name), config.unpack) {
            (true, true) => ArtifactFormat::Archive,
            _ => ArtifactFormat::File,
        };
        Ok(ResolvedMod {
            size: None,
            id: canonical,
            name: p.name.clone(),
            version: Some(versioning.version(file)),
            // GameBanana stops serving a file once it's archived, so
            // downloads check it's still there first
            artifact: ArtifactLocation::Source {
                file: file.id.to_string(),
                name: file.name.clone(),
            },
            format,
            dependencies,
            soft_dependencies,
            incompatible: Vec::new(),
            game_versions: None,
            env: EnvSupport::default(),
            kind: None,
        })
    }

    async fn download(&self, _ctx: &SourceContext<'_>, id: &str, file: &str) -> Result<Download> {
        let number = ModId::parse(id)?.number.to_string();
        let files: Vec<File> = get_json(&format!("/Mod/{number}/Files"), &[]).await?;
        let found = files
            .into_iter()
            .find(|f| f.id.to_string() == file)
            .ok_or_else(|| {
                error(tr!(
                    "gamebanana-file-gone",
                    file = file,
                    id = number.as_str()
                ))
            })?;
        Ok(Download::Url(
            found
                .download
                .unwrap_or_else(|| format!("{SITE}/dl/{}", found.id)),
        ))
    }

    fn mod_id<'a>(&self, id: &'a str) -> &'a str {
        id.split_once('/').map_or(id, |(number, _)| number)
    }

    /// Each line of the mod's files, when it has more than one.
    async fn choices(&self, ctx: &SourceContext<'_>, id: &str) -> Result<Vec<FileChoice>> {
        let config = config(ctx)?;
        let mod_id = ModId::parse(id)?;
        if mod_id.line.is_some() {
            return Ok(Vec::new());
        }
        let p = game_profile(ctx, &config, mod_id.number).await?;
        let files = Files::new(p.files);
        let lines = files.distinct_lines();
        if lines.len() < 2 {
            return Ok(Vec::new());
        }
        Ok(lines
            .into_iter()
            .filter_map(|line| {
                let newest = files.in_line(Some(line)).next()?;
                Some(FileChoice {
                    id: format!("{}/{line}", p.id),
                    name: newest.name.clone(),
                    size: newest.size,
                    description: Some(file_label(newest)).filter(|d| *d != newest.name),
                    folder: false,
                    not_mod: !is_archive_name(&newest.name)
                        && newest.name.rsplit_once('.').is_some_and(|(_, e)| {
                            ["pdf", "png", "jpg", "jpeg", "txt", "md"]
                                .iter()
                                .any(|x| e.eq_ignore_ascii_case(x))
                        }),
                })
            })
            .collect())
    }

    fn lists_versions(&self) -> bool {
        true
    }

    /// The versions of the line's files that GameBanana still has.
    async fn versions(&self, ctx: &SourceContext<'_>, id: &str) -> Result<Versions> {
        let config = config(ctx)?;
        let mod_id = ModId::parse(id)?;
        let p = game_profile(ctx, &config, mod_id.number).await?;
        let catalog = catalog(&config).await?;
        let files = Files::new(p.files.clone());
        let candidates: Vec<&File> = files.in_line(mod_id.line).collect();
        let mut versioning = Versioning {
            profile: &p,
            files: &files,
            updates: &[],
            catalog: catalog.as_deref(),
        };
        let fetched;
        if candidates.iter().any(|f| versioning.needs_updates(f)) {
            fetched = updates(p.id).await.unwrap_or_default();
            versioning.updates = &fetched;
        }
        Ok(Versions::newest_first(
            candidates.iter().map(|f| versioning.version(f)),
        ))
    }

    async fn summary(&self, ctx: &SourceContext<'_>, id: &str) -> Result<Option<ModSummary>> {
        let config = config(ctx)?;
        let mod_id = ModId::parse(id)?;
        let p = game_profile(ctx, &config, mod_id.number).await?;
        let files = Files::new(p.files.clone());
        let file = mod_id
            .line
            .and_then(|line| files.in_line(Some(line)).next())
            .map(file_label);
        let latest = clean_version(p.version.as_deref()).filter(|_| mod_id.line.is_none());
        Ok(Some(to_summary(p, id.to_owned(), file, latest)))
    }

    /// The mod's updates' changelogs, from `version` back. GameBanana's
    /// updates are the mod's, not a file's, so they're all of its lines'.
    async fn changelog(
        &self,
        _ctx: &SourceContext<'_>,
        id: &str,
        version: Option<&str>,
    ) -> Result<Vec<ChangelogEntry>> {
        let mod_id = ModId::parse(id)?;
        let found = updates(mod_id.number).await?;
        let entries: Vec<ChangelogEntry> = found
            .into_iter()
            .filter_map(|u| {
                let notes = u
                    .changes
                    .iter()
                    .map(|c| c.text.trim())
                    .filter(|t| !t.is_empty())
                    .map(|t| format!("- {t}"))
                    .collect::<Vec<_>>()
                    .join("\n");
                let version = clean_version(u.version.as_deref())
                    .or_else(|| Some(u.name.trim().to_owned()).filter(|n| !n.is_empty()));
                let released = u
                    .added
                    .and_then(|at| jiff::Timestamp::from_second(at).ok())
                    .map(Released::At);
                (!notes.is_empty()).then_some(ChangelogEntry {
                    version,
                    notes,
                    released,
                })
            })
            .collect();
        let from = version
            .and_then(|w| entries.iter().position(|e| e.version.as_deref() == Some(w)))
            .unwrap_or(0);
        Ok(entries.into_iter().skip(from).collect())
    }

    /// Mod pages don't pin a version or a file, so both are dropped.
    fn mod_url(
        &self,
        _ctx: &SourceContext<'_>,
        id: &str,
        _version: Option<&str>,
    ) -> Option<String> {
        Some(page(ModId::parse(id).ok()?.number))
    }

    /// Mod pages, `gamebanana.com/mods/<number>`. Which game a mod is for
    /// is only known once it's looked up, so that's checked when it's
    /// resolved.
    fn parse_url(&self, _ctx: &SourceContext<'_>, url: &str) -> Result<Option<ModSpec>> {
        let Some((host, segments)) = url_parts(url) else {
            return Ok(None);
        };
        if host != "gamebanana.com" {
            return Ok(None);
        }
        match segments.as_slice() {
            ["mods", number, ..] if number.parse::<u64>().is_ok() => Ok(Some(ModSpec {
                source: ID.to_owned(),
                id: number.to_string(),
                version: None,
            })),
            _ => Ok(None),
        }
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

    /// The game's top categories, like Celeste's Maps and Helpers.
    async fn search_categories(&self, ctx: &SourceContext<'_>) -> Result<Vec<Category>> {
        let config = config(ctx)?;
        let found: Vec<CategoryRef> = get_json(
            "/Mod/Categories",
            &[
                ("_idGameRow", config.game.to_string()),
                ("_sSort", "a_to_z".to_owned()),
                ("_bShowEmpty", "true".to_owned()),
            ],
        )
        .await?;
        Ok(found
            .into_iter()
            .filter_map(|c| {
                Some(Category {
                    id: c.id()?.to_string(),
                    name: c.name,
                })
            })
            .collect())
    }

    /// Without text, the game's mods, most downloaded first unless asked
    /// otherwise, 20 a page; with text, GameBanana's search, 15 a page.
    /// Searches can't be narrowed to a category, so they're filtered here,
    /// as are categories left out of either.
    async fn search(&self, ctx: &SourceContext<'_>, query: &SearchQuery) -> Result<SearchPage> {
        let config = config(ctx)?;
        let page = (query.page + 1).to_string();
        let (found, sort): (Records<Listed>, String) = match query.text() {
            None => {
                let sort = match query.sort.as_deref() {
                    None | Some("relevance") => "downloads",
                    Some(sort) => sort,
                };
                let mut params = vec![
                    ("_nPage", page),
                    ("_nPerpage", PAGE_SIZE.to_string()),
                    ("_aFilters[Generic_Game]", config.game.to_string()),
                    ("_sSort", listing_sort(sort).to_owned()),
                ];
                if let [category] = query.categories.as_slice() {
                    params.push(("_aFilters[Generic_Category]", category.clone()));
                }
                (get_json("/Mod/Index", &params).await?, sort.to_owned())
            }
            Some(text) => {
                let sort = query.sort.as_deref().unwrap_or("relevance");
                let params = vec![
                    ("_sModelName", "Mod".to_owned()),
                    ("_sOrder", search_order(sort).to_owned()),
                    ("_idGameRow", config.game.to_string()),
                    ("_sSearchString", text.to_owned()),
                    ("_nPage", page),
                ];
                let sort = match search_order(sort) {
                    "best_match" => "relevance",
                    _ => sort,
                };
                (
                    get_json("/Util/Search/Results", &params).await?,
                    sort.to_owned(),
                )
            }
        };
        let in_category = |m: &Listed, ids: &[String]| {
            m.category
                .as_ref()
                .and_then(CategoryRef::id)
                .is_some_and(|id| ids.iter().any(|c| *c == id.to_string()))
        };
        // how many there are before this page's and with it
        let per_page = found
            .metadata
            .per_page
            .unwrap_or(found.records.len() as u64);
        let shown = u64::from(query.page) * per_page + found.records.len() as u64;
        let more = !found.records.is_empty();
        let items = found
            .records
            .into_iter()
            .filter(|m| m.model.is_empty() || m.model == "Mod")
            .filter(|m| query.categories.is_empty() || in_category(m, &query.categories))
            .filter(|m| !in_category(m, &query.excluded_categories))
            .map(listed_summary)
            .collect();
        Ok(SearchPage {
            items,
            total: found.metadata.count,
            has_more: more && found.metadata.count.is_none_or(|total| shown < total),
            sort,
        })
    }
}

#[cfg(test)]
mod tests;
