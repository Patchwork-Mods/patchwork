//! The ModLinks source as a WebAssembly extension: mods from the XML
//! catalogs Hollow Knight's mod installers (Scarab, Lumafly) read. It's the
//! built-in `modlinks` source (`patchwork-sources/src/modlinks`) written
//! against `patchwork-ext`, the first source ported, to try sources across
//! the WebAssembly interface (see docs/design/extensions.md). It keeps as
//! close to the built-in one as it can; the comments that explain ModLinks
//! are there.
//!
//! What's different:
//! - Catalogs are fetched with `fetch_cached`, which patchwork keeps for
//!   ten minutes, as the built-in source keeps them itself: nothing in an
//!   extension lasts past the call it's in. They're parsed again each call.
//! - With no `platform` picked, the file is for the system patchwork says
//!   it runs on (`ctx.os`), since a component's own is always WASI.
//! - Its messages are its own (`locales/`), the sorts' names included.

use std::time::Duration;

use patchwork_ext::{
    Category, Dependency, Extension, ModSummary, Os, Registrar, ResolvedMod, SearchPage,
    SearchQuery, SearchSort, SortBy, SortField, Source, SourceContext, SourceError, SourceResult,
    VersionReq, Versions, fetch_cached, or_list, tr,
};

pub struct ModLinksExtension;

impl Extension for ModLinksExtension {
    fn id(&self) -> &'static str {
        "modlinks"
    }

    fn messages(&self) -> &'static [(&'static str, &'static str)] {
        &[("en-US", include_str!("../locales/en-US/modlinks.ftl"))]
    }

    fn register(&self, ext: &mut Registrar) {
        ext.source(ModLinks)
            .fetches_from("raw.githubusercontent.com");
    }
}

patchwork_ext::export!(ModLinksExtension);

const ID: &str = "modlinks";
/// The modding API's id and kind.
const API_ID: &str = "api";
const API_NAME: &str = "Modding API";
/// The `[env]` axis that picks which system's file to use.
const PLATFORM: &str = "platform";
/// How long a catalog is reused for.
const FRESH_FOR: Duration = Duration::from_secs(10 * 60);
const PAGE_SIZE: usize = 50;

pub struct ModLinks;

/// One `<Manifest>` from a catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Manifest {
    name: String,
    display_name: Option<String>,
    description: Option<String>,
    version: String,
    links: Links,
    dependencies: Vec<String>,
    repository: Option<String>,
    tags: Vec<String>,
    authors: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Links {
    One(String),
    /// `(system, link)`, with systems as the catalog spells them.
    PerSystem(Vec<(String, String)>),
}

impl Manifest {
    fn shown_name(&self) -> &str {
        self.display_name.as_deref().unwrap_or(&self.name)
    }

    /// The link for `platform`, or the only one.
    fn link(&self, platform: &str) -> SourceResult<&str> {
        match &self.links {
            Links::One(link) => Ok(link),
            Links::PerSystem(links) => links
                .iter()
                .find(|(system, _)| system.eq_ignore_ascii_case(platform))
                .map(|(_, link)| link.as_str())
                .ok_or_else(|| {
                    let systems: Vec<&str> = links.iter().map(|(s, _)| s.as_str()).collect();
                    SourceError::NoFit(tr!(
                        "modlinks-no-platform-file",
                        name = self.name.as_str(),
                        platform = platform,
                        platforms = or_list(&systems)
                    ))
                }),
        }
    }
}

fn error(message: String) -> SourceError {
    SourceError::Failed(message)
}

// --- Parsing ---

/// The `<Manifest>`s in a ModLinks or ApiLinks file. Ones without a name,
/// version or link are left out.
fn parse(xml: &str) -> SourceResult<Vec<Manifest>> {
    let doc = roxmltree::Document::parse(xml)
        .map_err(|e| error(tr!("modlinks-bad-xml", error = e.to_string())))?;
    Ok(doc
        .root_element()
        .children()
        .filter(|n| n.has_tag_name("Manifest"))
        .filter_map(manifest)
        .collect())
}

fn text(node: roxmltree::Node<'_, '_>) -> Option<String> {
    // CDATA and the whitespace around it are separate text nodes.
    let text: String = node
        .children()
        .filter(|c| c.is_text())
        .filter_map(|c| c.text())
        .collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

fn child<'a, 'i>(node: roxmltree::Node<'a, 'i>, name: &str) -> Option<roxmltree::Node<'a, 'i>> {
    node.children().find(|c| c.has_tag_name(name))
}

fn child_text(node: roxmltree::Node<'_, '_>, name: &str) -> Option<String> {
    child(node, name).and_then(text)
}

/// The text of each `<item>` in `<list>`.
fn list(node: roxmltree::Node<'_, '_>, list: &str, item: &str) -> Vec<String> {
    child(node, list)
        .into_iter()
        .flat_map(|l| l.children().filter(move |c| c.has_tag_name(item)))
        .filter_map(text)
        .collect()
}

fn manifest(node: roxmltree::Node<'_, '_>) -> Option<Manifest> {
    let links = match child_text(node, "Link") {
        Some(link) => Links::One(link),
        None => {
            let links: Vec<(String, String)> = child(node, "Links")?
                .children()
                .filter(|c| c.is_element())
                .filter_map(|c| Some((c.tag_name().name().to_owned(), text(c)?)))
                .collect();
            if links.is_empty() {
                return None;
            }
            Links::PerSystem(links)
        }
    };
    Some(Manifest {
        // The API's catalog has no names; `find` gives it one.
        name: child_text(node, "Name").unwrap_or_default(),
        display_name: child_text(node, "DisplayName"),
        description: child_text(node, "Description"),
        version: child_text(node, "Version")?,
        links,
        dependencies: list(node, "Dependencies", "Dependency"),
        repository: child_text(node, "Repository"),
        tags: list(node, "Tags", "Tag"),
        authors: list(node, "Authors", "Author"),
    })
}

// --- Catalogs ---

/// What a game's `[sources.modlinks]` says.
struct Config<'a> {
    mods: &'a str,
    api: Option<&'a str>,
}

fn config(ctx: &SourceContext) -> SourceResult<Config<'_>> {
    let mods = ctx
        .config_str("mods")
        .ok_or_else(|| error(tr!("modlinks-not-for-game", game = ctx.game_name.as_str())))?;
    Ok(Config {
        mods,
        api: ctx.config_str("api"),
    })
}

/// The manifests at `url`, which patchwork keeps for [`FRESH_FOR`].
fn catalog(url: &str) -> SourceResult<Vec<Manifest>> {
    let bytes = fetch_cached(url, FRESH_FOR)?;
    parse(&String::from_utf8_lossy(&bytes))
}

/// The manifest for `id`, from the API's catalog for [`API_ID`].
fn find(ctx: &SourceContext, id: &str) -> SourceResult<Manifest> {
    let config = config(ctx)?;
    if id == API_ID {
        let url = config
            .api
            .ok_or_else(|| error(tr!("modlinks-no-api", game = ctx.game_name.as_str())))?;
        let mut api = catalog(url)?
            .into_iter()
            .next()
            .ok_or_else(|| error(tr!("modlinks-api-empty")))?;
        api.name = API_ID.to_owned();
        api.display_name = Some(API_NAME.to_owned());
        return Ok(api);
    }
    let mut mods = catalog(config.mods)?;
    let at = mods
        .iter()
        .position(|m| m.name == id)
        .or_else(|| mods.iter().position(|m| m.name.eq_ignore_ascii_case(id)))
        .ok_or_else(|| error(tr!("modlinks-no-mod", id = id)))?;
    Ok(mods.swap_remove(at))
}

/// Which system's file to use: the profile's `platform`, or the one
/// patchwork runs on.
fn platform(ctx: &SourceContext) -> &str {
    ctx.env
        .as_ref()
        .and_then(|env| env.get(PLATFORM))
        .unwrap_or(match ctx.os {
            Os::Macos => "mac",
            Os::Linux => "linux",
            Os::Windows => "windows",
        })
}

fn to_resolved(manifest: &Manifest, platform: &str, has_api: bool) -> SourceResult<ResolvedMod> {
    let link = manifest.link(platform)?;
    let is_api = manifest.name == API_ID;
    let mut dependencies: Vec<Dependency> = manifest
        .dependencies
        .iter()
        .map(|name| Dependency {
            source: ID.to_owned(),
            id: name.clone(),
            req: VersionReq::Any,
        })
        .collect();
    if has_api && !is_api {
        dependencies.insert(
            0,
            Dependency {
                source: ID.to_owned(),
                id: API_ID.to_owned(),
                req: VersionReq::Any,
            },
        );
    }
    let mut resolved = ResolvedMod::new(&manifest.name, Some(manifest.version.clone()), link);
    resolved.name = manifest.shown_name().to_owned();
    resolved.dependencies = dependencies;
    resolved.kind = is_api.then(|| API_ID.to_owned());
    Ok(resolved)
}

fn to_summary(manifest: &Manifest) -> ModSummary {
    ModSummary {
        source: ID.to_owned(),
        id: manifest.name.clone(),
        name: manifest.shown_name().to_owned(),
        url: manifest.repository.clone(),
        author: (!manifest.authors.is_empty()).then(|| manifest.authors.join(", ")),
        summary: manifest.description.clone(),
        latest_version: Some(manifest.version.clone()),
        categories: manifest.tags.iter().map(|t| category(t)).collect(),
        ..ModSummary::default()
    }
}

fn category(tag: &str) -> Category {
    Category {
        id: tag.to_owned(),
        name: tag.to_owned(),
    }
}

/// Whether every word of `text` is in `manifest`'s names, description or
/// authors, ignoring case.
fn matches_text(manifest: &Manifest, text: &str) -> bool {
    let shown = [
        Some(manifest.name.as_str()),
        manifest.display_name.as_deref(),
        manifest.description.as_deref(),
    ]
    .into_iter()
    .flatten()
    .chain(manifest.authors.iter().map(String::as_str))
    .collect::<Vec<_>>()
    .join(" ")
    .to_lowercase();
    text.split_whitespace()
        .all(|word| shown.contains(&word.to_lowercase()))
}

fn has_tag(manifest: &Manifest, tags: &[String]) -> bool {
    manifest
        .tags
        .iter()
        .any(|t| tags.iter().any(|c| c.eq_ignore_ascii_case(t)))
}

/// How well `manifest`'s name matches search `text`: 0 if the name starts
/// with it, 1 if it has every word, 2 if only the rest does.
fn rank(manifest: &Manifest, text: &str) -> u8 {
    let text = text.to_lowercase();
    let names = [
        Some(manifest.name.as_str()),
        manifest.display_name.as_deref(),
    ];
    let names = names.into_iter().flatten().map(str::to_lowercase);
    names
        .map(|name| match name.starts_with(&text) {
            true => 0,
            false if text.split_whitespace().all(|w| name.contains(w)) => 1,
            false => 2,
        })
        .min()
        .unwrap_or(2)
}

/// One page of the mods in `mods` that `query` asks for: by name when asked
/// or with no search text, or else ones whose name matches first, then in
/// the catalog's order.
fn search_page(mods: &[Manifest], query: &SearchQuery) -> SearchPage {
    let mut found: Vec<&Manifest> = mods
        .iter()
        .filter(|m| !m.name.is_empty())
        .filter(|m| query.text().is_none_or(|text| matches_text(m, text)))
        .filter(|m| query.categories.is_empty() || has_tag(m, &query.categories))
        .filter(|m| !has_tag(m, &query.excluded_categories))
        .collect();
    let sort = match (query.sort.as_deref(), query.text()) {
        (Some("relevance") | None, Some(text)) => {
            found.sort_by_cached_key(|m| rank(m, text));
            "relevance"
        }
        _ => {
            found.sort_by_cached_key(|m| m.shown_name().to_lowercase());
            "name"
        }
    };
    let start = query.page as usize * PAGE_SIZE;
    SearchPage {
        total: Some(found.len() as u64),
        has_more: found.len() > start + PAGE_SIZE,
        items: found
            .into_iter()
            .skip(start)
            .take(PAGE_SIZE)
            .map(to_summary)
            .collect(),
        sort: sort.to_owned(),
    }
}

impl Source for ModLinks {
    fn id(&self) -> &str {
        ID
    }

    fn name(&self) -> String {
        "ModLinks".to_owned()
    }

    fn resolve(
        &self,
        ctx: &SourceContext,
        id: &str,
        version: Option<&str>,
    ) -> SourceResult<ResolvedMod> {
        let manifest = find(ctx, id)?;
        if let Some(version) = version
            && version != manifest.version
        {
            return Err(error(tr!(
                "modlinks-newest-only",
                name = manifest.name.as_str(),
                newest = manifest.version.as_str(),
                version = version
            )));
        }
        to_resolved(&manifest, platform(ctx), config(ctx)?.api.is_some())
    }

    fn lists_versions(&self) -> bool {
        true
    }

    /// Just the newest, which is all a catalog has.
    fn versions(&self, ctx: &SourceContext, id: &str) -> SourceResult<Versions> {
        Ok(Versions::newest_first([find(ctx, id)?.version]))
    }

    fn summary(&self, ctx: &SourceContext, id: &str) -> SourceResult<Option<ModSummary>> {
        Ok(Some(to_summary(&find(ctx, id)?)))
    }

    /// The list doesn't say when mods were updated.
    fn list_sorts(&self) -> &[SortField] {
        &[
            SortField::Tags,
            SortField::Dependencies,
            SortField::Dependents,
        ]
    }

    fn search_sorts(&self) -> Vec<SearchSort> {
        vec![
            SearchSort::new(
                "relevance",
                tr!("modlinks-sort-relevance"),
                Some(SortBy::Relevance),
            ),
            SearchSort::new("name", tr!("modlinks-sort-name"), Some(SortBy::Name)),
        ]
    }

    /// The catalog's tags.
    fn search_categories(&self, ctx: &SourceContext) -> SourceResult<Vec<Category>> {
        let mods = catalog(config(ctx)?.mods)?;
        let mut tags: Vec<&str> = mods
            .iter()
            .flat_map(|m| &m.tags)
            .map(String::as_str)
            .collect();
        tags.sort_unstable();
        tags.dedup();
        Ok(tags.into_iter().map(category).collect())
    }

    /// Every word of the search text in a mod's name, description or
    /// authors. The API isn't listed, since every mod brings it along.
    fn search(&self, ctx: &SourceContext, query: &SearchQuery) -> SourceResult<SearchPage> {
        let mods = catalog(config(ctx)?.mods)?;
        Ok(search_page(&mods, query))
    }
}
