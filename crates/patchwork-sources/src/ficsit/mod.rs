//! Mods from ficsit.app (<https://ficsit.app>), the Satisfactory Mod
//! Repository that Satisfactory Mod Manager installs from, through its
//! GraphQL API.
//!
//! ```toml
//! [sources.ficsit]
//! target = "Windows"   # the default; or WindowsServer, LinuxServer
//! ```
//!
//! A game `[env]` axis called `target` overrides `target`, so a profile
//! can pick a dedicated server's files.
//!
//! Ids are mods' references, like `ficsit:SmartFoundations`, which is also
//! the folder each goes in; a mod's other id (from a link to its page)
//! works too, and resolves to its reference. Each version has a file for
//! each target, and says which builds of the game (changelists, like
//! `>=520140`) it works with. With no version asked for, it's the newest
//! release for the installed build that has a file for the target, or
//! failing a release, the newest beta or alpha.
//!
//! Every mod needs the mod loader, SML, which is a mod like any other and
//! comes along as a dependency. Dependencies' ranges, like `^3.12.1`, are
//! taken as minimums, as BeatMods' are; optional ones are soft.

use std::any::Any;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use jiff::Timestamp;
use patchwork_core::Result;
use patchwork_core::changelog::{ChangelogEntry, Released};
use patchwork_core::compat::GameVersions;
use patchwork_core::environment::GameEnv;
use patchwork_core::lock::mod_key;
use patchwork_core::order::SortField;
use patchwork_core::search::{Category, ModSummary, SearchPage, SearchQuery, SearchSort, SortBy};
use patchwork_core::source::{
    ArtifactFormat, ArtifactLocation, Dependency, ModSpec, Need, ResolvedMod, SoftDependency,
    Source, SourceContext, url_parts,
};
use patchwork_core::versions::{Channel, VersionInfo, Versions};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::beatmods::{compare_semver, version_req};

const ID: &str = "ficsit";
const SITE: &str = "https://ficsit.app";
const API: &str = "https://api.ficsit.app";
const HOST: &str = "ficsit.app";
/// Which of a version's files are used unless the game says otherwise.
const TARGET: &str = "Windows";
/// The `[env]` axis that picks the target instead.
const TARGET_AXIS: &str = "target";
/// How long API responses are reused for.
const FRESH_FOR: Duration = Duration::from_secs(10 * 60);
/// Mods on a page of search results.
const PAGE_SIZE: usize = 50;
/// The most the API gives at once.
const MOST: usize = 100;

pub struct Ficsit;

fn error(message: impl Into<String>) -> patchwork_core::Error {
    patchwork_core::Error::Source {
        source_id: ID.to_owned(),
        message: message.into(),
    }
}

// --- The API's JSON ---

/// What's asked for of a mod. (Not `Version.sml_version`, which the API
/// fails on, even though its schema says it's always there.)
const MOD_FIELDS: &str = "name mod_reference short_description logo downloads \
    updated_at last_version_date tags { id name } authors { role user { username } }";

const VERSION_FIELDS: &str = "id version game_version stability changelog created_at \
    targets { targetName link size hash } dependencies { mod_reference condition optional }";

#[derive(Debug, Clone, Deserialize)]
struct Mod {
    name: String,
    mod_reference: String,
    #[serde(default)]
    short_description: Option<String>,
    #[serde(default)]
    logo: Option<String>,
    #[serde(default)]
    downloads: Option<u64>,
    #[serde(default)]
    updated_at: Option<Timestamp>,
    #[serde(default)]
    last_version_date: Option<Timestamp>,
    #[serde(default)]
    tags: Option<Vec<Tag>>,
    #[serde(default)]
    authors: Vec<Author>,
}

#[derive(Debug, Clone, Deserialize)]
struct Tag {
    id: String,
    name: String,
}

#[derive(Debug, Clone, Deserialize)]
struct Author {
    #[serde(default)]
    role: String,
    user: User,
}

#[derive(Debug, Clone, Deserialize)]
struct User {
    username: String,
}

/// A mod with every version it has, newest first.
#[derive(Debug, Clone, Deserialize)]
struct ModPage {
    #[serde(flatten)]
    info: Mod,
    #[serde(default)]
    versions: Vec<Version>,
}

#[derive(Debug, Clone, Deserialize)]
struct Version {
    version: String,
    #[serde(default)]
    game_version: String,
    #[serde(default)]
    stability: String,
    #[serde(default)]
    changelog: String,
    #[serde(default)]
    created_at: Option<Timestamp>,
    #[serde(default)]
    targets: Vec<Target>,
    #[serde(default)]
    dependencies: Vec<Dep>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Target {
    target_name: String,
    link: String,
    #[serde(default)]
    size: Option<u64>,
}

#[derive(Debug, Clone, Deserialize)]
struct Dep {
    mod_reference: String,
    #[serde(default)]
    condition: String,
    #[serde(default)]
    optional: bool,
}

#[derive(Debug, Deserialize)]
struct GraphqlResponse<T> {
    data: Option<T>,
    #[serde(default)]
    errors: Vec<GraphqlError>,
}

#[derive(Debug, Deserialize)]
struct GraphqlError {
    message: String,
}

impl Mod {
    fn page(&self) -> String {
        format!("{SITE}/mod/{}", self.mod_reference)
    }

    /// Its authors, its creator first.
    fn authors(&self) -> Option<String> {
        let mut authors: Vec<&Author> = self.authors.iter().collect();
        authors.sort_by_key(|a| a.role != "creator");
        let names: Vec<&str> = authors.iter().map(|a| a.user.username.as_str()).collect();
        (!names.is_empty()).then(|| names.join(", "))
    }

    fn categories(&self) -> Vec<Category> {
        self.tags.iter().flatten().map(category).collect()
    }
}

fn category(tag: &Tag) -> Category {
    Category {
        id: tag.id.clone(),
        name: tag.name.clone(),
    }
}

impl Version {
    fn target(&self, target: &str) -> Option<&Target> {
        self.targets
            .iter()
            .find(|t| t.target_name.eq_ignore_ascii_case(target))
    }

    /// The builds of the game it works with, if it says.
    fn game_versions(&self) -> Option<GameVersions> {
        let range = self.game_version.trim();
        (!range.is_empty()).then(|| range.parse().ok()).flatten()
    }

    /// Whether it works with build `build`; one that doesn't say, or that
    /// can't be compared, is taken to.
    fn fits(&self, build: Option<&str>) -> bool {
        match (build, self.game_versions()) {
            (Some(build), Some(versions)) => versions.matches(build) != Some(false),
            _ => true,
        }
    }

    fn channel(&self) -> Channel {
        match self.stability.as_str() {
            "alpha" => Channel::Alpha,
            "beta" => Channel::Beta,
            _ => Channel::Release,
        }
    }
}

// --- Fetching ---

/// Which of a version's files to use: the game's `[env]` axis, or its
/// `[sources.ficsit] target`, or [`TARGET`].
fn target<'a>(ctx: &SourceContext<'a>) -> &'a str {
    ctx.env
        .and_then(|env| env.axes.get(TARGET_AXIS))
        .map(String::as_str)
        .or_else(|| ctx.config.and_then(|t| t.get("target")?.as_str()))
        .unwrap_or(TARGET)
}

/// The build of the game mods are being picked for, if it's known.
fn build<'a>(ctx: &SourceContext<'a>) -> Option<&'a str> {
    ctx.env.and_then(|env| env.version.as_deref())
}

/// What `query` with `variables` gives, reused for [`FRESH_FOR`]. A field
/// the API couldn't find comes back `null`, with an error, which is left
/// for the caller to make sense of; other errors fail.
async fn graphql<T: DeserializeOwned + Send + Sync + 'static>(
    query: &str,
    variables: Value,
) -> Result<Arc<T>> {
    type Known = HashMap<String, (Instant, Arc<dyn Any + Send + Sync>)>;
    static KNOWN: LazyLock<Mutex<Known>> = LazyLock::new(Mutex::default);
    let body = json!({ "query": query, "variables": variables });
    let key = body.to_string();
    if let Some((at, known)) = KNOWN.lock().unwrap().get(&key)
        && at.elapsed() < FRESH_FOR
        && let Ok(known) = known.clone().downcast::<T>()
    {
        return Ok(known);
    }
    let url = format!("{API}/v2/query");
    let reqwest_error = |result| patchwork_core::Error::Reqwest {
        url: url.clone(),
        result,
    };
    let text = patchwork_core::http()
        .post(&url)
        .json(&body)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(reqwest_error)?
        .text()
        .await
        .map_err(reqwest_error)?;
    let found = Arc::new(parse_response::<T>(&text)?);
    KNOWN
        .lock()
        .unwrap()
        .insert(key, (Instant::now(), found.clone()));
    Ok(found)
}

/// The data in a GraphQL response, failing on errors only when there's no
/// data with them: a mod that isn't there comes back as data with a `null`
/// and a "not found" error.
fn parse_response<T: DeserializeOwned>(text: &str) -> Result<T> {
    let response: GraphqlResponse<T> = serde_json::from_str(text)
        .map_err(|e| error(tr!("ficsit-unexpected", error = e.to_string())))?;
    match (response.data, response.errors.first()) {
        (Some(data), _) => Ok(data),
        (None, Some(e)) => Err(error(tr!("ficsit-failed", error = e.message.as_str()))),
        (None, None) => Err(error(tr!("ficsit-unexpected", error = "no data"))),
    }
}

#[derive(Debug, Deserialize)]
struct ModData {
    #[serde(rename = "getModByIdOrReference")]
    found: Option<ModPage>,
}

/// The mod `id` (its reference, or its other id) with every version it
/// has, or `None` if there's no such mod.
async fn find_mod(id: &str) -> Result<Option<ModPage>> {
    let query = format!(
        "query($id: String!, $offset: Int) {{ getModByIdOrReference(modIdOrReference: $id) {{ \
         {MOD_FIELDS} versions(filter: {{limit: {MOST}, offset: $offset, \
         order_by: created_at, order: desc}}) {{ {VERSION_FIELDS} }} }} }}"
    );
    let mut page: Option<ModPage> = None;
    // a page at a time: it gives ten versions unless asked for more, and at
    // most a hundred
    for offset in (0..).step_by(MOST) {
        let data: Arc<ModData> = graphql(&query, json!({ "id": id, "offset": offset })).await?;
        let Some(found) = &data.found else {
            return Ok(page);
        };
        let more = found.versions.len() == MOST;
        match &mut page {
            None => page = Some(found.clone()),
            Some(page) => page.versions.extend(found.versions.iter().cloned()),
        }
        if !more {
            break;
        }
    }
    Ok(page)
}

async fn get_mod(id: &str) -> Result<ModPage> {
    find_mod(id)
        .await?
        .ok_or_else(|| error(tr!("ficsit-no-mod", id = id)))
}

#[derive(Debug, Deserialize)]
struct ModsData {
    #[serde(rename = "getMods")]
    mods: Mods,
}

#[derive(Debug, Deserialize)]
struct Mods {
    count: u64,
    mods: Vec<Mod>,
}

async fn get_mods(filter: Value) -> Result<Arc<ModsData>> {
    let query = format!(
        "query($filter: ModFilter) {{ getMods(filter: $filter) {{ count mods {{ {MOD_FIELDS} }} }} }}"
    );
    graphql(&query, json!({ "filter": filter })).await
}

// --- Picking ---

/// The newest of `versions` that `allowed`, by semver.
fn newest<'p>(versions: impl Iterator<Item = &'p Version>) -> Option<&'p Version> {
    versions.max_by(|a, b| compare_semver(&a.version, &b.version).unwrap_or(Ordering::Equal))
}

/// The version of `page` to use: the one numbered `wanted`, or else the
/// newest release (failing that, beta or alpha) that works with `build`.
/// Only versions with a file for `target` count. `game` is the game's
/// name, for errors.
fn pick<'p>(
    page: &'p ModPage,
    wanted: Option<&str>,
    target: &str,
    build: Option<&str>,
    game: &str,
) -> Result<&'p Version> {
    let name = page.info.name.as_str();
    let has_file = || page.versions.iter().filter(|v| v.target(target).is_some());
    if let Some(wanted) = wanted {
        // A pinned version for another build is still what was asked for;
        // that shows up as an issue.
        let Some(version) = page.versions.iter().find(|v| v.version == wanted) else {
            return Err(error(tr!(
                "ficsit-no-version",
                name = name,
                version = wanted
            )));
        };
        return match version.target(target) {
            Some(_) => Ok(version),
            None => Err(error(tr!(
                "ficsit-no-target",
                name = name,
                version = wanted,
                target = target
            ))),
        };
    }
    let fitting = || has_file().filter(|v| v.fits(build));
    if let Some(version) =
        newest(fitting().filter(|v| v.channel().is_release())).or_else(|| newest(fitting()))
    {
        return Ok(version);
    }
    let Some(newest) = newest(has_file()) else {
        return Err(error(match page.versions.is_empty() {
            true => tr!("ficsit-no-versions", name = name),
            false => tr!("ficsit-no-target-any", name = name, target = target),
        }));
    };
    // only a build can have ruled them out
    let build = build.unwrap_or_default();
    Err(patchwork_core::Error::no_fit(
        ID,
        tr!(
            "ficsit-no-fit",
            name = name,
            game = game,
            build = build,
            newest = newest.version.as_str(),
            builds = newest.game_version.as_str()
        ),
    ))
}

/// `page` at `version`, its file being `target`'s.
fn to_resolved(page: &ModPage, version: &Version, target: &str) -> Result<ResolvedMod> {
    let file = version.target(target).ok_or_else(|| {
        error(tr!(
            "ficsit-no-target",
            name = page.info.name.as_str(),
            version = version.version.as_str(),
            target = target
        ))
    })?;
    let (optional, needed): (Vec<&Dep>, Vec<&Dep>) =
        version.dependencies.iter().partition(|d| d.optional);
    Ok(ResolvedMod {
        id: page.info.mod_reference.clone(),
        name: page.info.name.clone(),
        version: Some(version.version.clone()),
        artifact: ArtifactLocation::Url {
            url: format!("{API}{}", file.link),
        },
        format: ArtifactFormat::Archive,
        dependencies: needed
            .into_iter()
            .map(|d| Dependency {
                source: ID.to_owned(),
                id: d.mod_reference.clone(),
                req: version_req(&d.condition),
            })
            .collect(),
        soft_dependencies: optional
            .into_iter()
            .map(|d| SoftDependency {
                key: Some(mod_key(ID, &d.mod_reference)),
                name: None,
                need: Need::Optional,
                notes: None,
                note: None,
                url: Some(format!("{SITE}/mod/{}", d.mod_reference)),
            })
            .collect(),
        incompatible: Vec::new(),
        game_versions: version.game_versions(),
        env: Default::default(),
        kind: None,
        size: file.size,
    })
}

/// Its versions with a file for `target` that work with `build`, newest
/// first. Ones for other builds are left out, as Modrinth's for other game
/// versions are, so that a profile on the beta channel isn't offered one
/// the game can't load.
fn to_versions(page: &ModPage, target: &str, build: Option<&str>, game: &str) -> Versions {
    let mut versions: Vec<&Version> = page
        .versions
        .iter()
        .filter(|v| v.target(target).is_some() && v.fits(build))
        .collect();
    versions.sort_by(|a, b| compare_semver(&b.version, &a.version).unwrap_or(Ordering::Equal));
    let default = pick(page, None, target, build, game)
        .ok()
        .map(|v| v.version.clone());
    Versions::from_newest_first(
        versions.into_iter().map(|v| VersionInfo {
            number: v.version.clone(),
            channel: v.channel(),
            game_versions: v.game_versions(),
        }),
        default,
    )
}

fn to_summary(info: &Mod, version: Option<&Version>) -> ModSummary {
    ModSummary {
        source: ID.to_owned(),
        id: info.mod_reference.clone(),
        name: info.name.clone(),
        file: None,
        url: Some(info.page()),
        author: info.authors(),
        author_url: None,
        summary: info
            .short_description
            .clone()
            .filter(|s| !s.trim().is_empty()),
        icon_url: info.logo.clone().filter(|l| !l.is_empty()),
        downloads: info.downloads,
        rating: None,
        updated: info.last_version_date.or(info.updated_at),
        latest_version: version.map(|v| v.version.clone()),
        categories: info.categories(),
    }
}

// --- Searching ---

/// `getMods`' filter for `query`, and the sort it ends up with.
fn search_filter(query: &SearchQuery) -> (Value, &'static str) {
    let text = query.text();
    let (sort, order_by, order) = match (query.sort.as_deref(), text) {
        (Some("relevance") | None, Some(_)) => ("relevance", "search", "desc"),
        (Some("downloads"), _) => ("downloads", "downloads", "desc"),
        (Some("updated"), _) => ("updated", "last_version_date", "desc"),
        (Some("newest"), _) => ("newest", "created_at", "desc"),
        (Some("name"), _) => ("name", "name", "asc"),
        // with no text, relevance is popularity
        _ => ("popular", "popularity", "desc"),
    };
    let mut filter = json!({
        "limit": PAGE_SIZE,
        "offset": query.page as usize * PAGE_SIZE,
        "order_by": order_by,
        "order": order,
    });
    if let Some(text) = text {
        filter["search"] = json!(text);
    }
    if !query.categories.is_empty() {
        filter["tagIDs"] = json!(query.categories);
    }
    (filter, sort)
}

/// The page of results `query` asked for, from `mods`. Excluded categories
/// are left out here, since the API can't, so a page can come up short.
fn to_search_page(mods: &Mods, query: &SearchQuery, sort: &str) -> SearchPage {
    let start = query.page as usize * PAGE_SIZE;
    SearchPage {
        total: Some(mods.count),
        has_more: (start + mods.mods.len()) < mods.count as usize && !mods.mods.is_empty(),
        items: mods
            .mods
            .iter()
            .filter(|m| {
                !m.tags
                    .iter()
                    .flatten()
                    .any(|t| query.excluded_categories.contains(&t.id))
            })
            .map(|m| to_summary(m, None))
            .collect(),
        sort: sort.to_owned(),
    }
}

#[async_trait]
impl Source for Ficsit {
    fn id(&self) -> &str {
        ID
    }

    fn name(&self) -> String {
        "ficsit.app".to_owned()
    }

    async fn resolve(
        &self,
        ctx: &SourceContext<'_>,
        id: &str,
        version: Option<&str>,
    ) -> Result<ResolvedMod> {
        let page = get_mod(id).await?;
        let target = target(ctx);
        let chosen = pick(&page, version, target, build(ctx), &ctx.game.name)?;
        to_resolved(&page, chosen, target)
    }

    fn compare_versions(&self, a: &str, b: &str) -> Option<Ordering> {
        compare_semver(a, b)
    }

    fn lists_versions(&self) -> bool {
        true
    }

    /// Its versions for the target and the installed build, newest first,
    /// with their stability as channels; the default is what
    /// [`Source::resolve`] picks.
    async fn versions(&self, ctx: &SourceContext<'_>, id: &str) -> Result<Versions> {
        let page = get_mod(id).await?;
        Ok(to_versions(&page, target(ctx), build(ctx), &ctx.game.name))
    }

    /// Whether it has a version for each of `envs`' builds and targets.
    async fn fits(
        &self,
        ctx: &SourceContext<'_>,
        id: &str,
        envs: &[GameEnv],
    ) -> Result<Option<Vec<bool>>> {
        let page = get_mod(id).await?;
        let base = target(ctx);
        Ok(Some(
            envs.iter()
                .map(|env| {
                    let target = env.axes.get(TARGET_AXIS).map_or(base, String::as_str);
                    pick(&page, None, target, env.version.as_deref(), "").is_ok()
                })
                .collect(),
        ))
    }

    async fn summary(&self, ctx: &SourceContext<'_>, id: &str) -> Result<Option<ModSummary>> {
        let Some(page) = find_mod(id).await? else {
            return Ok(None);
        };
        let target = target(ctx);
        let newest = pick(&page, None, target, build(ctx), &ctx.game.name)
            .or_else(|_| pick(&page, None, target, None, &ctx.game.name))
            .ok();
        Ok(Some(to_summary(&page.info, newest)))
    }

    /// Up to a hundred at a time, by reference; without their newest
    /// versions, which would take a request each.
    async fn summaries(
        &self,
        _ctx: &SourceContext<'_>,
        ids: &[String],
    ) -> Result<Vec<Option<ModSummary>>> {
        let mut found: HashMap<String, ModSummary> = HashMap::new();
        for chunk in ids.chunks(MOST) {
            let data = get_mods(json!({ "references": chunk, "limit": MOST })).await?;
            for m in &data.mods.mods {
                found.insert(m.mod_reference.clone(), to_summary(m, None));
            }
        }
        Ok(ids.iter().map(|id| found.get(id).cloned()).collect())
    }

    async fn changelog(
        &self,
        _ctx: &SourceContext<'_>,
        id: &str,
        version: Option<&str>,
    ) -> Result<Vec<ChangelogEntry>> {
        let page = get_mod(id).await?;
        let mut versions: Vec<&Version> = page.versions.iter().collect();
        versions.sort_by(|a, b| compare_semver(&b.version, &a.version).unwrap_or(Ordering::Equal));
        let start = version
            .and_then(|want| versions.iter().position(|v| v.version == want))
            .unwrap_or(0);
        Ok(versions[start..]
            .iter()
            .filter(|v| !v.changelog.trim().is_empty())
            .map(|v| ChangelogEntry {
                version: Some(v.version.clone()),
                notes: v.changelog.clone(),
                released: v.created_at.map(Released::At),
            })
            .collect())
    }

    fn mod_url(
        &self,
        _ctx: &SourceContext<'_>,
        id: &str,
        _version: Option<&str>,
    ) -> Option<String> {
        Some(format!("{SITE}/mod/{id}"))
    }

    /// `https://ficsit.app/mod/{reference or id}`, and the pages under it.
    fn parse_url(&self, _ctx: &SourceContext<'_>, url: &str) -> Result<Option<ModSpec>> {
        let Some((HOST, path)) = url_parts(url) else {
            return Ok(None);
        };
        Ok(match path.as_slice() {
            ["mod", id, ..] => Some(ModSpec {
                source: ID.to_owned(),
                id: (*id).to_owned(),
                version: None,
            }),
            _ => None,
        })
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
        vec![
            SearchSort::new("relevance", tr!("sort-relevance"), Some(SortBy::Relevance)),
            SearchSort::new("popular", tr!("sort-popular"), None),
            SearchSort::new("downloads", tr!("sort-downloads"), Some(SortBy::Downloads)),
            SearchSort::new("updated", tr!("sort-updated"), Some(SortBy::Updated)),
            SearchSort::new("newest", tr!("sort-newest"), Some(SortBy::Newest)),
            SearchSort::new("name", tr!("sort-name"), Some(SortBy::Name)),
        ]
    }

    /// ficsit.app's tags.
    async fn search_categories(&self, _ctx: &SourceContext<'_>) -> Result<Vec<Category>> {
        #[derive(Deserialize)]
        struct TagsData {
            #[serde(rename = "getTags")]
            tags: Vec<Tag>,
        }
        let data: Arc<TagsData> = graphql("{ getTags { id name } }", json!({})).await?;
        let mut categories: Vec<Category> = data.tags.iter().map(category).collect();
        categories.sort_by_cached_key(|c| c.name.to_lowercase());
        Ok(categories)
    }

    /// Mods that aren't hidden, which is all the API lists unless asked.
    async fn search(&self, _ctx: &SourceContext<'_>, query: &SearchQuery) -> Result<SearchPage> {
        let (filter, sort) = search_filter(query);
        let data = get_mods(filter).await?;
        Ok(to_search_page(&data.mods, query, sort))
    }
}

#[cfg(test)]
mod tests;
