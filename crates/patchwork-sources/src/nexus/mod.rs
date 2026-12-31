use crate::pattern;
use async_trait::async_trait;
use patchwork_core::Result;
use patchwork_core::changelog::ChangelogEntry;
use patchwork_core::compat::{self, Fit, GameVersions};
use patchwork_core::game::GameDef;
use patchwork_core::order::SortField;
use patchwork_core::search::{Category, ModSummary, SearchPage, SearchQuery, SearchSort};
use patchwork_core::settings::{SettingKind, SettingSpec};
use patchwork_core::source::FileChoice;
use patchwork_core::source::{
    ArtifactFormat, ArtifactLocation, Download, Handoff, ModSpec, ResolvedMod, Source,
    SourceContext, is_archive_name, url_parts,
};
use patchwork_core::version;
use patchwork_core::versions::{VersionInfo, Versions};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

mod search;
#[cfg(test)]
mod tests;

const API: &str = "https://api.nexusmods.com/v1";

const API_KEY: &str = "api_key";

fn api_key_setting() -> SettingSpec {
    SettingSpec::new(API_KEY, tr!("nexus-api-key"), SettingKind::Secret)
        .help(tr!("nexus-api-key-help"))
        .link("https://www.nexusmods.com/settings/api-keys")
        .env("NEXUS_API_KEY")
}

/// Mods from Nexus Mods. Ids are the numeric mod id from the mod's page, e.g.
/// `nexus:266` for nexusmods.com/skyrimspecialedition/mods/266. Versions are
/// matched against the version of the mod's files.
///
/// A mod with several main files to download, like a plugin and a
/// preloader, is added once for each, with the file's name after the id:
/// `nexus:17230/Engine Fixes - SKSE64 Preloader`. The name is a pattern
/// (see [`crate::pattern`]) matched against the names on the mod's Files
/// tab, so `SkyUI * SE` keeps picking the newest upload. `nexus:266/@4000`
/// is file 4000 exactly, which is what a link to one file is read as until
/// [`Source::choices`] swaps it for its name.
///
/// Everything but searching needs a personal API key, the `api_key` setting
/// (or `NEXUS_API_KEY`; get one from
/// https://www.nexusmods.com/settings/api-keys). Only premium accounts can
/// download through the API; everyone else is sent to the file's page to
/// start the download there.
pub struct Nexus {
    client: reqwest::Client,
}

impl Default for Nexus {
    fn default() -> Self {
        let client = reqwest::Client::builder()
            .user_agent(concat!("patchwork/", env!("CARGO_PKG_VERSION")))
            .build()
            .expect("reqwest client should build");
        Nexus { client }
    }
}

// --- API Responses ---
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NexusUser {
    pub name: String,
    #[serde(default)]
    pub is_premium: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NexusMod {
    pub mod_id: u64,
    pub domain_name: String,
    pub name: Option<String>,
    pub summary: Option<String>,
    pub version: Option<String>,
    pub author: Option<String>,
    pub status: Option<String>,
    pub available: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NexusFiles {
    pub files: Vec<NexusFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NexusFile {
    pub file_id: u64,
    pub name: Option<String>,
    pub version: Option<String>,
    pub category_name: Option<FileCategory>,
    pub is_primary: Option<bool>,
    pub file_name: String,
    pub uploaded_timestamp: Option<i64>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum FileCategory {
    Main,
    Update,
    Optional,
    OldVersion,
    Miscellaneous,
    Archived,
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NexusDownloadLink {
    pub name: String,
    pub short_name: String,
    #[serde(rename = "URI")]
    pub uri: String,
}

/// A mod's changelogs: each version's notes as a list of lines, in the
/// order Nexus sends them, which is kept because versions are free text.
#[derive(Debug, Clone, Default)]
pub struct NexusChangelogs(pub Vec<(String, Vec<String>)>);

impl<'de> Deserialize<'de> for NexusChangelogs {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = NexusChangelogs;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a map of versions to lists of changes")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> std::result::Result<Self::Value, A::Error> {
                let mut versions = Vec::new();
                while let Some(entry) = map.next_entry::<String, Vec<String>>()? {
                    versions.push(entry);
                }
                Ok(NexusChangelogs(versions))
            }
            // mods without any come back as an empty list rather than map
            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> std::result::Result<Self::Value, A::Error> {
                while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
                Ok(NexusChangelogs::default())
            }
        }
        deserializer.deserialize_any(Visitor)
    }
}

// --- End API Responses ---

fn error(message: impl Into<String>) -> patchwork_core::Error {
    patchwork_core::Error::Source {
        source_id: "nexus".to_owned(),
        message: message.into(),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    /// The game's slug in nexusmods.com URLs, e.g. `skyrimspecialedition`.
    game_domain: String,
}

fn config(ctx: &SourceContext<'_>) -> Result<Config> {
    ctx.config
        .cloned()
        .ok_or_else(|| error(tr!("nexus-not-for-game", game = ctx.game.id.as_str())))?
        .try_into()
        .map_err(|e| error(format!("bad [sources.nexus] for {}: {e}", ctx.game.id)))
}

/// A mod's id, `<mod id>`, `<mod id>/<file name pattern>` or
/// `<mod id>/@<file id>`; see [`Nexus`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct NexusId<'a> {
    mod_id: u64,
    file: Option<FilePick<'a>>,
}

/// Which of a mod's files an id is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FilePick<'a> {
    /// The newest file whose name fits the pattern.
    Named(&'a str),
    /// That file and no other.
    Id(u64),
}

impl<'a> NexusId<'a> {
    fn parse(id: &'a str) -> Result<Self> {
        let (mod_id, file) = match id.split_once('/') {
            Some((m, f)) => (m, Some(f.trim()).filter(|f| !f.is_empty())),
            None => (id, None),
        };
        let mod_id = mod_id
            .trim()
            .parse()
            .map_err(|_| error(tr!("nexus-bad-id", id = id)))?;
        let file = match file {
            None => None,
            Some(f) => Some(match f.strip_prefix('@') {
                Some(n) => FilePick::Id(
                    n.parse()
                        .map_err(|_| error(tr!("nexus-bad-file-id", file = f, id = id)))?,
                ),
                None => FilePick::Named(f),
            }),
        };
        Ok(NexusId { mod_id, file })
    }

    fn with_name(&self, pattern: &str) -> String {
        format!("{}/{pattern}", self.mod_id)
    }
}

impl std::fmt::Display for NexusId<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.file {
            None => write!(f, "{}", self.mod_id),
            Some(FilePick::Named(p)) => write!(f, "{}/{p}", self.mod_id),
            Some(FilePick::Id(n)) => write!(f, "{}/@{n}", self.mod_id),
        }
    }
}

/// The name a file goes by on the mod's Files tab.
fn title(file: &NexusFile) -> &str {
    file.name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .unwrap_or(&file.file_name)
}

/// Whether `file` is one `pick` could mean. Picking by name leaves out
/// nothing but files with other names, so old uploads with the same name
/// are there for asking for a version.
fn picked(pick: Option<FilePick<'_>>, file: &NexusFile) -> bool {
    match pick {
        None => true,
        Some(FilePick::Named(p)) => pattern::matches(p, title(file)),
        Some(FilePick::Id(n)) => file.file_id == n,
    }
}

/// Whether `file` is one of a mod's current files, rather than an old
/// or archived one.
fn current(file: &NexusFile) -> bool {
    !matches!(
        file.category_name,
        Some(FileCategory::OldVersion | FileCategory::Archived)
    )
}

/// The pattern that keeps picking `file` in later uploads.
fn file_pattern(file: &NexusFile) -> String {
    pattern::infer_title(title(file), file.version.as_deref())
}

/// What to call a mod added for one of its files: the file's name, without
/// the version, if it says what mod it's for (shares a word with the mod's
/// name), and otherwise the mod's name with the file's after it, so a file
/// called "Main File" doesn't lose which mod it's from.
fn file_mod_name(mod_name: &str, pattern: &str) -> String {
    let label = pattern
        .replace('*', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let label = label.trim_matches(|c: char| " -_.,:v".contains(c));
    if label.is_empty() {
        return mod_name.to_owned();
    }
    let words = |s: &str| -> Vec<String> {
        s.split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.chars().count() >= 4)
            .map(str::to_lowercase)
            .collect()
    };
    let mod_words = words(mod_name);
    match words(label).iter().any(|w| mod_words.contains(w)) {
        true => label.to_owned(),
        false => format!("{mod_name} - {label}"),
    }
}

/// What an `nxm://` link is for, which the site hands to mod managers when
/// a user clicks "Mod Manager Download". `key` and `expires` are what lets
/// accounts without premium get a download link through the API.
#[derive(Debug, PartialEq, Eq)]
struct NxmLink<'a> {
    domain: &'a str,
    id: &'a str,
    file: &'a str,
    key: &'a str,
    expires: &'a str,
}

/// Reads links like
/// `nxm://skyrimspecialedition/mods/12604/files/2000?key=..&expires=..&user_id=..`.
fn parse_nxm(link: &str) -> Option<NxmLink<'_>> {
    let (domain, id, file) = parse_nxm_path(link)?;
    let (_, query) = link.split_once('?')?;
    let param = |name: &str| {
        query
            .split('&')
            .find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='))
    };
    Some(NxmLink {
        domain,
        id,
        file,
        key: param("key")?,
        expires: param("expires")?,
    })
}

/// The game domain, mod id and file id in an `nxm://` link, with or
/// without the query that makes it a download link.
fn parse_nxm_path(link: &str) -> Option<(&str, &str, &str)> {
    let rest = link.strip_prefix("nxm://")?;
    let path = rest.split(['?', '#']).next().unwrap_or(rest);
    let [domain, "mods", id, "files", file] = path.split('/').collect::<Vec<_>>()[..] else {
        return None;
    };
    let numeric = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    (numeric(id) && numeric(file)).then_some((domain, id, file))
}

/// The files `id` could be added as; see [`Nexus::choices`]. `fit` is how
/// well a file suits the installed game, as for [`pick_file`].
fn file_choices(
    id: &NexusId<'_>,
    files: &[NexusFile],
    fit: impl Fn(&NexusFile) -> Fit,
) -> Vec<FileChoice> {
    let choice = |file: &NexusFile, pattern: String| {
        let wildcard = pattern.contains('*').to_string();
        let description = match file.version.as_deref().filter(|v| !v.is_empty()) {
            Some(v) => tr!(
                "nexus-file-version",
                version = v,
                pattern = pattern.as_str(),
                wildcard = wildcard
            ),
            None => tr!(
                "nexus-file",
                pattern = pattern.as_str(),
                wildcard = wildcard
            ),
        };
        FileChoice {
            id: id.with_name(&pattern),
            name: title(file).to_owned(),
            size: None,
            description: Some(description),
            ..Default::default()
        }
    };
    if let Some(FilePick::Named(_)) = id.file {
        return Vec::new();
    }
    if let Some(FilePick::Id(n)) = id.file {
        return files
            .iter()
            .find(|f| f.file_id == n)
            .map(|f| vec![choice(f, file_pattern(f))])
            .unwrap_or_default();
    }
    let mut main: Vec<&NexusFile> = files
        .iter()
        .filter(|f| current(f) && f.category_name == Some(FileCategory::Main))
        .collect();
    // files for other versions of the game aren't a choice; pick_file
    // leaves them out by itself
    if main.iter().any(|f| fit(f) != Fit::DoesNot) {
        main.retain(|f| fit(f) != Fit::DoesNot);
    }
    main.sort_by_key(|f| {
        (
            std::cmp::Reverse(f.is_primary.unwrap_or(false)),
            std::cmp::Reverse(f.uploaded_timestamp),
        )
    });
    let mut choices: Vec<FileChoice> = Vec::new();
    for file in main {
        let pattern = file_pattern(file);
        // the same file uploaded twice under one name is one choice
        if !choices.iter().any(|c| c.id == id.with_name(&pattern)) {
            choices.push(choice(file, pattern));
        }
    }
    if choices.len() < 2 {
        choices.clear();
    }
    choices
}

/// Why no file of mod `id` fits `pick` and `version`, listing the names
/// the mod's current files go by when it's the name that didn't fit.
fn no_file(
    id: &str,
    pick: Option<FilePick<'_>>,
    version: Option<&str>,
    files: &[NexusFile],
) -> patchwork_core::Error {
    match (pick, version) {
        (Some(FilePick::Named(p)), _) if !files.iter().any(|f| picked(pick, f)) => {
            let mut names: Vec<&str> = files.iter().filter(|f| current(f)).map(title).collect();
            names.sort_unstable();
            names.dedup();
            error(tr!(
                "nexus-no-named-file",
                id = id.to_string(),
                pattern = p,
                names = patchwork_core::i18n::and_list(&names)
            ))
        }
        (Some(FilePick::Id(n)), None) => error(tr!(
            "nexus-no-file",
            id = id.to_string(),
            file = n.to_string()
        )),
        (_, Some(v)) => error(tr!("nexus-no-version", id = id.to_string(), version = v)),
        (_, None) => error(tr!("nexus-no-files", id = id.to_string())),
    }
}

/// The page showing `file` of mod `id`, in its Files tab.
fn file_page(domain: &str, id: &str, file: &str) -> String {
    format!("https://www.nexusmods.com/{domain}/mods/{id}?tab=files&file_id={file}")
}

/// The page where a user starts the download of `file` of mod `id`
/// themselves: Nexus's "Mod Manager Download" one (`nmm=1`), whose
/// download comes back to patchwork as an `nxm://` link. Without it, the
/// Files tab's download button hands the browser the archive instead.
fn download_page(domain: &str, id: &str, file: &str) -> String {
    format!("{}&nmm=1", file_page(domain, id, file))
}

/// Picks which of a mod's files `version` refers to. Without a version,
/// files that `fit` the game best win, then main files over optional ones,
/// then the newest upload; old and archived files are only considered when
/// a version is asked for.
fn pick_file<'a>(
    files: impl IntoIterator<Item = &'a NexusFile>,
    version: Option<&str>,
    fit: impl Fn(&NexusFile) -> Fit,
) -> Option<&'a NexusFile> {
    let rank = |f: &NexusFile| match f.category_name {
        Some(FileCategory::Main) => 3,
        Some(FileCategory::Update) => 2,
        Some(FileCategory::Optional) => 1,
        _ => 0,
    };
    files
        .into_iter()
        .filter(|f| match version {
            Some(v) => f.version.as_deref() == Some(v),
            None => current(f),
        })
        .max_by_key(|f| {
            let fit = if version.is_some() {
                Fit::Unknown
            } else {
                fit(f)
            };
            (
                fit,
                f.is_primary.unwrap_or(false),
                rank(f),
                f.uploaded_timestamp,
            )
        })
}

/// Which versions of the game `file` is for, going by the words in its
/// name and description, since Nexus has nowhere to say.
fn game_versions(game: &GameDef, file: &NexusFile) -> Option<GameVersions> {
    let texts = [
        file.name.as_deref(),
        Some(file.file_name.as_str()),
        file.description.as_deref(),
    ];
    compat::guess(game, texts.into_iter().flatten())
}

/// How well `file` suits the installed game.
fn fit(game: &GameDef, installed: Option<&str>, file: &NexusFile) -> Fit {
    Fit::of(game_versions(game, file).as_ref(), installed)
}

/// The distinct versions among `files`, newest upload first, since Nexus
/// versions are free text. The default is the version of the file
/// [`pick_file`] picks, which is what the mod gets when no version is asked
/// for, though another may have been uploaded since. For a `whole_mod`,
/// optional and miscellaneous files are left out (unless picked): their
/// versions number add-ons and patches, not the mod, and asking for one
/// would install that file. Each says which game versions its file is
/// for (`supports`), and the default goes by how well they suit
/// `installed`.
fn file_versions(
    files: &[NexusFile],
    whole_mod: bool,
    installed: Option<&str>,
    supports: impl Fn(&NexusFile) -> Option<GameVersions>,
) -> Versions {
    let latest = pick_file(files, None, |f| Fit::of(supports(f).as_ref(), installed));
    let mut listed: Vec<&NexusFile> = files
        .iter()
        .filter(|f| {
            !whole_mod
                || latest.is_some_and(|l| std::ptr::eq(l, *f))
                || !matches!(
                    f.category_name,
                    Some(FileCategory::Optional | FileCategory::Miscellaneous)
                )
        })
        .collect();
    listed.sort_by_key(|f| std::cmp::Reverse(f.uploaded_timestamp));
    Versions::from_newest_first(
        listed.into_iter().filter_map(|f| {
            Some(VersionInfo::release(f.version.as_deref()?).for_game(supports(f)))
        }),
        latest
            .and_then(|f| f.version.clone())
            .filter(|v| !v.is_empty()),
    )
}

/// Turns a mod's changelogs into entries, newest first: by version number
/// if every version is one, or else the reverse of the order Nexus lists
/// them in, which is oldest first.
fn changelog_entries(changelogs: NexusChangelogs) -> Vec<ChangelogEntry> {
    let mut versions = changelogs.0;
    let numbered = versions
        .iter()
        .all(|(v, _)| version::compare(v, "0").is_some());
    if numbered {
        versions.sort_by(|(a, _), (b, _)| version::compare(b, a).unwrap());
    } else {
        versions.reverse();
    }
    versions
        .into_iter()
        .map(|(version, lines)| ChangelogEntry {
            // Nexus's changelogs aren't dated
            released: None,
            version: Some(version),
            notes: lines
                .iter()
                .map(|line| line.trim())
                .filter(|line| !line.is_empty())
                .map(|line| format!("- {line}"))
                .collect::<Vec<_>>()
                .join("\n"),
        })
        .collect()
}

// converts a nexus mod file to our internal version of a mod
fn nexus_to_resolved_mod(game: &GameDef, mod_: &NexusMod, file: &NexusFile) -> ResolvedMod {
    let id = mod_.mod_id.to_string();
    ResolvedMod {
        size: None,
        name: mod_.name.clone().unwrap_or_else(|| id.clone()),
        id,
        version: file.version.clone(),
        // download links expire, so they're asked for at download time
        artifact: ArtifactLocation::Source {
            file: file.file_id.to_string(),
            name: file.file_name.clone(),
        },
        format: match is_archive_name(&file.file_name) {
            true => ArtifactFormat::Archive,
            false => ArtifactFormat::File,
        },
        // Nexus doesn't say which requirements are optional, so none are
        // installed by themselves; see `Nexus::requirements`.
        dependencies: Vec::new(),
        soft_dependencies: Vec::new(),
        incompatible: Default::default(),
        game_versions: game_versions(game, file),
        env: Default::default(),
        kind: None,
    }
}

#[async_trait]
impl Source for Nexus {
    fn id(&self) -> &str {
        "nexus"
    }

    fn name(&self) -> String {
        "Nexus Mods".to_owned()
    }

    fn wide_images(&self) -> bool {
        true
    }

    /// `4597` for `4597`, `4597/Main File` or `4597/@103526`, the same as
    /// the `nxm://` links for its files.
    fn mod_id<'a>(&self, id: &'a str) -> &'a str {
        id.split_once('/').map_or(id, |(m, _)| m).trim()
    }

    fn settings(&self) -> Vec<SettingSpec> {
        vec![api_key_setting()]
    }

    fn game_settings(&self) -> Option<Vec<SettingSpec>> {
        Some(vec![
            SettingSpec::new("game_domain", tr!("nexus-game-domain"), SettingKind::Text)
                .help(tr!("nexus-game-domain-help")),
        ])
    }

    fn ready(&self, settings: Option<&toml::Table>) -> bool {
        api_key(settings).is_some()
    }

    async fn check_settings(&self, settings: Option<&toml::Table>) -> Result<Option<String>> {
        let Some(api_key) = api_key(settings) else {
            return Ok(None);
        };
        let url = format!("{API}/users/validate.json");
        let response = self.get(&url, api_key).await?;
        if response.status() == reqwest::StatusCode::UNAUTHORIZED {
            return Err(error(tr!("nexus-key-refused")));
        }
        let user: NexusUser = decode(&url, response).await?;
        Ok(Some(if user.is_premium {
            tr!("nexus-signed-in-premium", user = user.name.as_str())
        } else {
            tr!("nexus-signed-in", user = user.name.as_str())
        }))
    }

    async fn resolve(
        &self,
        ctx: &SourceContext<'_>,
        id: &str,
        version: Option<&str>,
    ) -> Result<ResolvedMod> {
        let nexus_id = NexusId::parse(id)?;
        let (base, api_key) = self.mod_api(ctx, nexus_id.mod_id)?;
        let mod_: NexusMod = self.get_json(&format!("{base}.json"), api_key).await?;
        let files: NexusFiles = self
            .get_json(&format!("{base}/files.json"), api_key)
            .await?;
        let installed = ctx.env.and_then(|env| env.version.as_deref());
        let file = match nexus_id.file {
            // the very file, however old, unless another version is asked for
            Some(FilePick::Id(n)) => files
                .files
                .iter()
                .find(|f| f.file_id == n)
                .filter(|f| version.is_none_or(|v| f.version.as_deref() == Some(v))),
            pick => pick_file(
                files.files.iter().filter(|f| picked(pick, f)),
                version,
                |f| fit(ctx.game, installed, f),
            ),
        };
        let file = file.ok_or_else(|| no_file(id, nexus_id.file, version, &files.files))?;
        let mut resolved = nexus_to_resolved_mod(ctx.game, &mod_, file);
        if let Some(pick) = nexus_id.file {
            resolved.id = nexus_id.to_string();
            let pattern = match pick {
                FilePick::Named(p) => p.to_owned(),
                FilePick::Id(_) => file_pattern(file),
            };
            resolved.name = file_mod_name(&resolved.name, &pattern);
        }
        // They're only shown, so the mod can do without them if the
        // GraphQL API is having a bad day.
        let domain = config(ctx)?.game_domain;
        resolved.soft_dependencies = self
            .requirements(&domain, nexus_id.mod_id)
            .await
            .unwrap_or_default();
        Ok(resolved)
    }

    async fn download(&self, ctx: &SourceContext<'_>, id: &str, file: &str) -> Result<Download> {
        let mod_id = NexusId::parse(id)?.mod_id;
        let (base, api_key) = self.mod_api(ctx, mod_id)?;
        let url = format!("{base}/files/{file}/download_link.json");
        let response = self.get(&url, api_key).await?;
        if response.status() == reqwest::StatusCode::FORBIDDEN {
            let domain = config(ctx)?.game_domain;
            return Ok(Download::NeedsUser {
                page: download_page(&domain, &mod_id.to_string(), file),
                expect: None,
            });
        }
        let links: Vec<NexusDownloadLink> = decode(&url, response).await?;
        Ok(Download::Url(first_link(links, id)?))
    }

    /// Takes the `nxm://` links the site hands out for "Mod Manager
    /// Download".
    async fn accept_link(&self, ctx: &SourceContext<'_>, link: &str) -> Result<Option<Handoff>> {
        let Some(nxm) = parse_nxm(link) else {
            return Ok(None);
        };
        if !nxm.domain.eq_ignore_ascii_case(&config(ctx)?.game_domain) {
            return Ok(None);
        }
        let (base, api_key) = self.mod_api(ctx, NexusId::parse(nxm.id)?.mod_id)?;
        // the key and expiry came from a URL, so they're still encoded
        let url = format!(
            "{base}/files/{}/download_link.json?key={}&expires={}",
            nxm.file, nxm.key, nxm.expires
        );
        let links: Vec<NexusDownloadLink> = self.get_json(&url, api_key).await?;
        Ok(Some(Handoff {
            id: nxm.id.to_owned(),
            file: nxm.file.to_owned(),
            url: first_link(links, nxm.id)?,
        }))
    }

    fn lists_versions(&self) -> bool {
        true
    }

    /// The versions of the mod's files (or of the ones `id` picks), the one
    /// an update would install first; see [`file_versions`].
    async fn versions(&self, ctx: &SourceContext<'_>, id: &str) -> Result<Versions> {
        let nexus_id = NexusId::parse(id)?;
        let (base, api_key) = self.mod_api(ctx, nexus_id.mod_id)?;
        let mut files: NexusFiles = self
            .get_json(&format!("{base}/files.json"), api_key)
            .await?;
        files.files.retain(|f| picked(nexus_id.file, f));
        let installed = ctx.env.and_then(|env| env.version.as_deref());
        Ok(file_versions(
            &files.files,
            nexus_id.file.is_none(),
            installed,
            |f| game_versions(ctx.game, f),
        ))
    }

    /// The mod's main files, when it has more than one that suits the
    /// installed game, like an SKSE plugin and its preloader. A link to one
    /// file (`<mod id>/@<file id>`) has just that one, under its name, so
    /// updates keep to it.
    async fn choices(&self, ctx: &SourceContext<'_>, id: &str) -> Result<Vec<FileChoice>> {
        let nexus_id = NexusId::parse(id)?;
        if matches!(nexus_id.file, Some(FilePick::Named(_))) {
            return Ok(Vec::new());
        }
        let (base, api_key) = self.mod_api(ctx, nexus_id.mod_id)?;
        let files: NexusFiles = self
            .get_json(&format!("{base}/files.json"), api_key)
            .await?;
        let installed = ctx.env.and_then(|env| env.version.as_deref());
        Ok(file_choices(&nexus_id, &files.files, |f| {
            fit(ctx.game, installed, f)
        }))
    }

    /// The mod's changelogs, which are for the whole mod rather than any one
    /// version of it, so `version` makes no difference.
    async fn changelog(
        &self,
        ctx: &SourceContext<'_>,
        id: &str,
        _version: Option<&str>,
    ) -> Result<Vec<ChangelogEntry>> {
        let (base, api_key) = self.mod_api(ctx, NexusId::parse(id)?.mod_id)?;
        let changelogs: NexusChangelogs = self
            .get_json(&format!("{base}/changelogs.json"), api_key)
            .await?;
        Ok(changelog_entries(changelogs))
    }

    /// Doesn't need an API key. An id for one of the mod's files says
    /// which in `file`, going by its name; an `@<file id>` can't say.
    async fn summary(&self, ctx: &SourceContext<'_>, id: &str) -> Result<Option<ModSummary>> {
        let id = NexusId::parse(id)?;
        let mut summary = self
            .mod_summary(&config(ctx)?.game_domain, id.mod_id)
            .await?;
        if let (Some(s), Some(FilePick::Named(p))) = (&mut summary, id.file) {
            s.file = pattern::label(p, &s.name, false);
        }
        Ok(summary)
    }

    /// Mod pages don't pin a version, so it's dropped, and they don't pick
    /// a file either, except for a link to one file (`@<file id>`).
    fn mod_url(&self, ctx: &SourceContext<'_>, id: &str, _version: Option<&str>) -> Option<String> {
        let domain = config(ctx).ok()?.game_domain;
        let nexus_id = NexusId::parse(id).ok()?;
        let mod_id = nexus_id.mod_id;
        Some(match nexus_id.file {
            Some(FilePick::Id(n)) => file_page(&domain, &mod_id.to_string(), &n.to_string()),
            _ => format!("https://www.nexusmods.com/{domain}/mods/{mod_id}"),
        })
    }

    /// Reads links to a mod's page, and to one of its files: a page link
    /// with `file_id=` in it, or an `nxm://` link.
    fn parse_url(&self, ctx: &SourceContext<'_>, url: &str) -> Result<Option<ModSpec>> {
        if let Some(nxm) = parse_nxm_path(url) {
            let expected = config(ctx)?.game_domain;
            if !nxm.0.eq_ignore_ascii_case(&expected) {
                return Ok(None);
            }
            return Ok(Some(ModSpec {
                source: "nexus".to_owned(),
                id: format!("{}/@{}", nxm.1, nxm.2),
                version: None,
            }));
        }
        let Some(("nexusmods.com", segments)) = url_parts(url) else {
            return Ok(None);
        };
        let [domain, "mods", id, ..] = segments.as_slice() else {
            return Ok(None);
        };
        if id.parse::<u64>().is_err() {
            return Ok(None);
        }
        let expected = config(ctx)?.game_domain;
        if *domain != expected {
            return Err(error(tr!(
                "nexus-other-game",
                url = url,
                game = *domain,
                expected = expected
            )));
        }
        let file_id = url
            .split_once('?')
            .map(|(_, query)| query.split('#').next().unwrap_or(query))
            .and_then(|query| {
                query
                    .split('&')
                    .find_map(|pair| pair.strip_prefix("file_id="))
            })
            .filter(|f| !f.is_empty() && f.bytes().all(|b| b.is_ascii_digit()));
        Ok(Some(ModSpec {
            source: "nexus".to_owned(),
            id: match file_id {
                Some(f) => format!("{id}/@{f}"),
                None => id.to_string(),
            },
            version: None,
        }))
    }

    /// Nexus doesn't say what a mod needs.
    fn list_sorts(&self) -> &[SortField] {
        &[SortField::Tags, SortField::Updated]
    }

    fn search_sorts(&self) -> Vec<SearchSort> {
        search::sorts()
    }

    /// Category ids are their names, e.g. `User Interface`.
    async fn search_categories(&self, ctx: &SourceContext<'_>) -> Result<Vec<Category>> {
        self.categories(&config(ctx)?.game_domain).await
    }

    /// Pages are 20 mods. Without a sort, text searches are by relevance
    /// and everything else is most downloaded first.
    async fn search(&self, ctx: &SourceContext<'_>, query: &SearchQuery) -> Result<SearchPage> {
        self.search_mods(&config(ctx)?.game_domain, query).await
    }
}

impl Nexus {
    /// The API URL for mod `id` in the game's domain, and the API key that
    /// requests for it need.
    fn mod_api<'a>(&self, ctx: &SourceContext<'a>, mod_id: u64) -> Result<(String, &'a str)> {
        let config = config(ctx)?;
        let api_key = api_key(ctx.settings).ok_or_else(|| {
            patchwork_core::Error::blocked(
                tr!("nexus-needs-key"),
                tr!("nexus-needs-key-title"),
                tr!("nexus-needs-key-detail"),
                patchwork_core::fix::Fix::SourceSettings {
                    source: "nexus".to_owned(),
                    name: "Nexus Mods".to_owned(),
                },
            )
        })?;
        Ok((
            format!("{API}/games/{}/mods/{mod_id}", config.game_domain),
            api_key,
        ))
    }

    async fn get_json<T: DeserializeOwned>(&self, url: &str, api_key: &str) -> Result<T> {
        decode(url, self.get(url, api_key).await?).await
    }

    /// Sends an API request, whatever status it gets back.
    async fn get(&self, url: &str, api_key: &str) -> Result<reqwest::Response> {
        self.client
            .get(url)
            .header("apikey", api_key)
            .send()
            .await
            .map_err(|result| patchwork_core::Error::Reqwest {
                url: url.to_owned(),
                result,
            })
    }
}

/// The user's API key, if they've set one.
fn api_key(settings: Option<&toml::Table>) -> Option<&str> {
    settings?.get(API_KEY)?.as_str()
}

fn first_link(links: Vec<NexusDownloadLink>, id: &str) -> Result<String> {
    links
        .into_iter()
        .next()
        .map(|link| link.uri)
        .ok_or_else(|| error(tr!("nexus-no-link", id = id)))
}

/// The JSON body of a successful response to `url`.
async fn decode<T: DeserializeOwned>(url: &str, response: reqwest::Response) -> Result<T> {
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
