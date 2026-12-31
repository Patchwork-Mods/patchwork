//! Sources. Their calls can fetch (see `fetch`), apart from
//! `search-sorts`, `mod-url` and `parse-url`, which are answered right
//! away.
//!
//! What a source says about itself that doesn't change (its name, whether
//! it lists versions, the fields a profile can be sorted by) comes with the
//! extension's `meta.hooks`, so core can ask for it without a call. Core's
//! `Source` methods that aren't in the interface yet keep their defaults:
//! `compare_versions` (called too often to be a call each), `mod_id`,
//! `accept_link`, `fits`, `pack`, `version_number`, `identify`,
//! `changelog`, and settings.

use std::borrow::Cow;
use std::sync::Arc;

use async_trait::async_trait;
use patchwork_core::action::Fetch;
use patchwork_core::compat::{EnvSupport, GameVersions};
use patchwork_core::deploy::Os;
use patchwork_core::order::SortField;
use patchwork_core::search::{Category, ModSummary, SearchPage, SearchQuery, SearchSort, SortBy};
use patchwork_core::source::{
    ArtifactFormat, ArtifactLocation, Dependency, Download, ExpectedFile, FileChoice, ModSpec,
    Need, ResolvedMod, SoftDependency, Source, SourceContext,
};
use patchwork_core::versions::{Channel, VersionInfo, Versions};
use patchwork_core::{Error, Result};
use wasmtime::Store;

use crate::bindings::Extension as Bindings;
use crate::bindings::exports::patchwork::extension::meta::SourceInfo;
use crate::{Call, Env, Inner, wit};

pub(crate) struct WasmSource {
    inner: Arc<Inner>,
    info: SourceInfo,
    list_sorts: Vec<SortField>,
    fetcher: Arc<dyn Fetch>,
}

type Answer<R> = std::result::Result<R, wit::SourceError>;

impl WasmSource {
    pub fn new(inner: Arc<Inner>, info: SourceInfo, fetcher: Arc<dyn Fetch>) -> Self {
        let list_sorts = info
            .list_sorts
            .iter()
            .filter_map(|name| {
                SortField::ALL.into_iter().find(|f| {
                    f.as_str() == name && !matches!(f, SortField::Name | SortField::Source)
                })
            })
            .collect();
        Self {
            inner,
            info,
            list_sorts,
            fetcher,
        }
    }

    fn error(&self, e: wit::SourceError) -> Error {
        match e {
            wit::SourceError::Failed(message) => Error::Source {
                source_id: self.info.id.clone(),
                message,
            },
            wit::SourceError::NoFit(message) => Error::no_fit(&self.info.id, message),
        }
    }

    /// Something wrong with what the component gave back.
    fn bad(&self, message: String) -> Error {
        self.inner
            .error(format!("source `{}` gave back {message}", self.info.id))
    }

    /// Runs `f` on a fresh instance that can fetch.
    async fn fetching<R: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Store<Call>, &Bindings) -> wasmtime::Result<Answer<R>> + Send + 'static,
    ) -> Result<R> {
        self.inner
            .fetching(&*self.fetcher, None, f)
            .await
            .map_err(|e| self.inner.error(e))?
            .map_err(|e| self.error(e))
    }

    /// Runs `f` on a fresh instance that can't fetch.
    fn now<R: Send>(
        &self,
        f: impl FnOnce(&mut Store<Call>, &Bindings) -> wasmtime::Result<R> + Send,
    ) -> std::result::Result<R, String> {
        self.inner.call(Env::default(), None, f)
    }

    /// The source's id and `ctx`, owned, for a call.
    fn args(&self, ctx: &SourceContext<'_>) -> (String, wit::SourceContext) {
        (self.info.id.clone(), source_context(ctx))
    }
}

fn source_context(ctx: &SourceContext<'_>) -> wit::SourceContext {
    wit::SourceContext {
        game: ctx.game.id.clone(),
        game_name: ctx.game.name.clone(),
        config: ctx.config.map(toml::Table::to_string),
        settings: ctx.settings.map(toml::Table::to_string),
        env: ctx.env.map(|env| wit::GameEnv {
            version: env.version.clone(),
            axes: env
                .axes
                .iter()
                .map(|(axis, value)| (axis.clone(), value.clone()))
                .collect(),
        }),
        os: crate::setup::os(Os::current()),
    }
}

fn game_versions(
    versions: Option<Vec<String>>,
) -> std::result::Result<Option<GameVersions>, String> {
    versions
        .map(|v| GameVersions::try_from(v).map_err(|e| format!("bad game versions: {e}")))
        .transpose()
}

fn dependency(d: wit::Dependency) -> std::result::Result<Dependency, String> {
    Ok(Dependency {
        req: d.req.parse()?,
        source: d.source,
        id: d.id,
    })
}

fn artifact(a: wit::ArtifactLocation) -> ArtifactLocation {
    match a {
        wit::ArtifactLocation::Url(url) => ArtifactLocation::Url { url },
        wit::ArtifactLocation::Source(f) => ArtifactLocation::Source {
            file: f.file,
            name: f.name,
        },
    }
}

fn resolved(m: wit::ResolvedMod) -> std::result::Result<ResolvedMod, String> {
    let deps = |ds: Vec<wit::Dependency>| {
        ds.into_iter()
            .map(dependency)
            .collect::<std::result::Result<Vec<_>, _>>()
    };
    if let wit::ArtifactLocation::Url(url) = &m.artifact
        && !(url.starts_with("https://") || url.starts_with("http://"))
    {
        return Err(format!(
            "`{url}` as a download, which isn't an http or https URL"
        ));
    }
    Ok(ResolvedMod {
        id: m.id,
        name: m.name,
        version: m.version,
        artifact: artifact(m.artifact),
        format: match m.format {
            wit::ArtifactFormat::Archive => ArtifactFormat::Archive,
            wit::ArtifactFormat::Dir => ArtifactFormat::Dir,
            wit::ArtifactFormat::File => ArtifactFormat::File,
        },
        dependencies: deps(m.dependencies)?,
        soft_dependencies: m
            .soft_dependencies
            .into_iter()
            .map(|d| SoftDependency {
                key: d.key,
                name: d.name,
                need: match d.need {
                    wit::Need::Optional => Need::Optional,
                    wit::Need::Unknown => Need::Unknown,
                },
                notes: d.notes,
                note: None,
                url: d.url,
            })
            .collect(),
        incompatible: deps(m.incompatible)?,
        game_versions: game_versions(m.game_versions)?,
        env: m
            .env
            .into_iter()
            .fold(EnvSupport::default(), |env, (axis, values)| {
                env.with(&axis, values)
            }),
        kind: m.kind,
        size: m.size,
    })
}

fn channel(c: wit::Channel) -> Channel {
    match c {
        wit::Channel::Release => Channel::Release,
        wit::Channel::Beta => Channel::Beta,
        wit::Channel::Alpha => Channel::Alpha,
    }
}

fn versions(v: wit::VersionList) -> std::result::Result<Versions, String> {
    Ok(Versions {
        all: v
            .all
            .into_iter()
            .map(|v| {
                Ok(VersionInfo {
                    number: v.number,
                    channel: channel(v.channel),
                    game_versions: game_versions(v.game_versions)?,
                })
            })
            .collect::<std::result::Result<_, String>>()?,
        default: v.default,
    })
}

fn category(c: wit::Category) -> Category {
    Category {
        id: c.id,
        name: c.name,
    }
}

fn summary(s: wit::ModSummary) -> std::result::Result<ModSummary, String> {
    Ok(ModSummary {
        updated: s
            .updated
            .map(|t| t.parse().map_err(|e| format!("`{t}` as a time: {e}")))
            .transpose()?,
        source: s.source,
        id: s.id,
        name: s.name,
        file: s.file,
        url: s.url,
        author: s.author,
        author_url: s.author_url,
        summary: s.summary,
        icon_url: s.icon_url,
        downloads: s.downloads,
        rating: s.rating,
        latest_version: s.latest_version,
        categories: s.categories.into_iter().map(category).collect(),
    })
}

fn sort_by(s: wit::SortBy) -> SortBy {
    match s {
        wit::SortBy::Relevance => SortBy::Relevance,
        wit::SortBy::Downloads => SortBy::Downloads,
        wit::SortBy::Updated => SortBy::Updated,
        wit::SortBy::Newest => SortBy::Newest,
        wit::SortBy::Rating => SortBy::Rating,
        wit::SortBy::Name => SortBy::Name,
    }
}

fn query(q: &SearchQuery) -> wit::SearchQuery {
    wit::SearchQuery {
        text: q.text.clone(),
        sort: q.sort.clone(),
        categories: q.categories.clone(),
        excluded_categories: q.excluded_categories.clone(),
        kinds: q.kinds.clone(),
        page: q.page,
    }
}

#[async_trait]
impl Source for WasmSource {
    fn id(&self) -> &str {
        &self.info.id
    }

    fn name(&self) -> String {
        self.info.name.clone()
    }

    fn wide_images(&self) -> bool {
        self.info.wide_images
    }

    async fn resolve(
        &self,
        ctx: &SourceContext<'_>,
        id: &str,
        version: Option<&str>,
    ) -> Result<ResolvedMod> {
        let (source, wctx) = self.args(ctx);
        let (id, version) = (id.to_owned(), version.map(str::to_owned));
        let got = self
            .fetching(move |store, ext| {
                ext.patchwork_extension_source().call_resolve(
                    store,
                    &source,
                    &wctx,
                    &id,
                    version.as_deref(),
                )
            })
            .await?;
        resolved(got).map_err(|e| self.bad(e))
    }

    async fn download(&self, ctx: &SourceContext<'_>, id: &str, file: &str) -> Result<Download> {
        let (source, wctx) = self.args(ctx);
        let (id, file) = (id.to_owned(), file.to_owned());
        let got = self
            .fetching(move |store, ext| {
                ext.patchwork_extension_source()
                    .call_download(store, &source, &wctx, &id, &file)
            })
            .await?;
        Ok(match got {
            wit::HowToDownload::Url(url) => Download::Url(url),
            wit::HowToDownload::NeedsUser(n) => Download::NeedsUser {
                page: n.page,
                expect: n.expect.map(|e| ExpectedFile {
                    name: e.name,
                    size: e.size,
                    sha1: e.sha1,
                }),
            },
        })
    }

    async fn choices(&self, ctx: &SourceContext<'_>, id: &str) -> Result<Vec<FileChoice>> {
        let (source, wctx) = self.args(ctx);
        let id = id.to_owned();
        let got = self
            .fetching(move |store, ext| {
                ext.patchwork_extension_source()
                    .call_choices(store, &source, &wctx, &id)
            })
            .await?;
        Ok(got
            .into_iter()
            .map(|c| FileChoice {
                id: c.id,
                name: c.name,
                size: c.size,
                description: c.description,
                folder: c.folder,
                not_mod: c.not_mod,
            })
            .collect())
    }

    fn lists_versions(&self) -> bool {
        self.info.lists_versions
    }

    async fn versions(&self, ctx: &SourceContext<'_>, id: &str) -> Result<Versions> {
        let (source, wctx) = self.args(ctx);
        let id = id.to_owned();
        let got = self
            .fetching(move |store, ext| {
                ext.patchwork_extension_source()
                    .call_versions(store, &source, &wctx, &id)
            })
            .await?;
        versions(got).map_err(|e| self.bad(e))
    }

    async fn summary(&self, ctx: &SourceContext<'_>, id: &str) -> Result<Option<ModSummary>> {
        let (source, wctx) = self.args(ctx);
        let id = id.to_owned();
        let got = self
            .fetching(move |store, ext| {
                ext.patchwork_extension_source()
                    .call_summary(store, &source, &wctx, &id)
            })
            .await?;
        got.map(summary).transpose().map_err(|e| self.bad(e))
    }

    fn mod_url(&self, ctx: &SourceContext<'_>, id: &str, version: Option<&str>) -> Option<String> {
        let wctx = source_context(ctx);
        self.now(|store, ext| {
            ext.patchwork_extension_source()
                .call_mod_url(store, &self.info.id, &wctx, id, version)
        })
        .ok()
        .flatten()
    }

    fn parse_url(&self, ctx: &SourceContext<'_>, url: &str) -> Result<Option<ModSpec>> {
        let wctx = source_context(ctx);
        let got = self
            .now(|store, ext| {
                ext.patchwork_extension_source()
                    .call_parse_url(store, &self.info.id, &wctx, url)
            })
            .map_err(|e| self.inner.error(e))?
            .map_err(|e| self.error(e))?;
        Ok(got.map(|s| ModSpec {
            source: s.source,
            id: s.id,
            version: s.version,
        }))
    }

    fn list_sorts(&self) -> &[SortField] {
        &self.list_sorts
    }

    fn search_sorts(&self) -> Vec<SearchSort> {
        let sorts = self.now(|store, ext| {
            ext.patchwork_extension_source()
                .call_search_sorts(store, &self.info.id)
        });
        // Without its sorts it can't be searched, which is better than
        // failing every search of the game.
        sorts
            .unwrap_or_default()
            .into_iter()
            .map(|s| SearchSort {
                id: Cow::Owned(s.id),
                label: Cow::Owned(s.label),
                by: s.by.map(sort_by),
                counts: s.counts.map(Cow::Owned),
            })
            .collect()
    }

    async fn search_categories(&self, ctx: &SourceContext<'_>) -> Result<Vec<Category>> {
        let (source, wctx) = self.args(ctx);
        let got = self
            .fetching(move |store, ext| {
                ext.patchwork_extension_source()
                    .call_search_categories(store, &source, &wctx)
            })
            .await?;
        Ok(got.into_iter().map(category).collect())
    }

    async fn search(&self, ctx: &SourceContext<'_>, q: &SearchQuery) -> Result<SearchPage> {
        let (source, wctx) = self.args(ctx);
        let q = query(q);
        let got = self
            .fetching(move |store, ext| {
                ext.patchwork_extension_source()
                    .call_search(store, &source, &wctx, &q)
            })
            .await?;
        Ok(SearchPage {
            items: got
                .items
                .into_iter()
                .map(summary)
                .collect::<std::result::Result<_, _>>()
                .map_err(|e| self.bad(e))?,
            total: got.total,
            has_more: got.has_more,
            sort: got.sort,
        })
    }
}
