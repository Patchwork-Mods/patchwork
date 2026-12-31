//! The ModLinks source, ported to WebAssembly (`wasm/modlinks`): the same
//! catalog as the built-in source's tests (`patchwork-sources`), fetched
//! with a fake [`Fetch`], has to give what those tests expect of it.

use std::sync::{Arc, Mutex, OnceLock};

use async_trait::async_trait;
use patchwork_core::action::Fetch;
use patchwork_core::environment::GameEnv;
use patchwork_core::game::GameDef;
use patchwork_core::order::SortField;
use patchwork_core::search::{SearchQuery, SortBy};
use patchwork_core::source::{ArtifactFormat, ArtifactLocation, Source, SourceContext};
use patchwork_core::{Error, Result};

use super::WasmExtension;
use super::source::WasmSource;
use super::tests::component;

const MODS_URL: &str = "https://raw.githubusercontent.com/hk-modding/modlinks/main/ModLinks.xml";
const API_URL: &str = "https://raw.githubusercontent.com/hk-modding/modlinks/main/ApiLinks.xml";
const MODS: &str = include_str!("../../patchwork-sources/src/modlinks/testdata/ModLinks.xml");
const API: &str = include_str!("../../patchwork-sources/src/modlinks/testdata/ApiLinks.xml");

/// Answers with the catalogs, and notes what it was asked for.
#[derive(Default)]
struct FakeFetch {
    asked: Mutex<Vec<String>>,
}

#[async_trait]
impl Fetch for FakeFetch {
    async fn fetch(&self, url: &str) -> Result<(Vec<u8>, Option<String>)> {
        self.asked.lock().unwrap().push(url.to_owned());
        match url {
            MODS_URL => Ok((MODS.as_bytes().to_vec(), None)),
            API_URL => Ok((API.as_bytes().to_vec(), None)),
            _ => Err(Error::invalid(format!("nothing at {url}"))),
        }
    }
}

fn loaded() -> &'static WasmExtension {
    static LOADED: OnceLock<WasmExtension> = OnceLock::new();
    LOADED.get_or_init(|| WasmExtension::load(&component("modlinks")).unwrap())
}

fn source_of(ext: &WasmExtension, fetch: Arc<FakeFetch>) -> WasmSource {
    WasmSource::new(ext.inner.clone(), ext.hooks.sources[0].clone(), fetch)
}

fn modlinks(fetch: Arc<FakeFetch>) -> WasmSource {
    source_of(loaded(), fetch)
}

fn def(mods: &str) -> GameDef {
    toml::from_str(&format!(
        r#"
        schema = 1
        id = "hollow-knight"
        name = "Hollow Knight"
        [env.platform]
        name = "Game build"
        choices = ["windows", "linux"]
        [sources.modlinks]
        mods = "{mods}"
        api = "{API_URL}"
        [deployer]
        kind = "rules"
        "#
    ))
    .unwrap()
}

fn ctx<'a>(def: &'a GameDef, env: Option<&'a GameEnv>) -> SourceContext<'a> {
    SourceContext {
        game: def,
        config: def.sources.get("modlinks"),
        settings: None,
        env,
        links: patchwork_core::links::Links::none(),
    }
}

fn on(platform: &str) -> GameEnv {
    GameEnv::from_picks(&[("platform".into(), platform.into())].into())
}

fn url(artifact: ArtifactLocation) -> String {
    match artifact {
        ArtifactLocation::Url { url } => url,
        other => panic!("{other:?}"),
    }
}

fn query(text: &str) -> SearchQuery {
    SearchQuery {
        text: Some(text.into()),
        ..SearchQuery::default()
    }
}

#[test]
fn loads_and_says_what_it_registers() {
    let ext = loaded();
    assert_eq!(ext.id, "modlinks");
    assert_eq!(ext.hooks.hosts, ["raw.githubusercontent.com"]);
    let source = modlinks(Arc::default());
    assert_eq!(source.id(), "modlinks");
    assert_eq!(source.name(), "ModLinks");
    assert!(source.lists_versions());
    assert!(!source.wide_images());
    assert_eq!(
        source.list_sorts(),
        [
            SortField::Tags,
            SortField::Dependencies,
            SortField::Dependents
        ]
    );
    let sorts: Vec<_> = source
        .search_sorts()
        .into_iter()
        .map(|s| (s.id.into_owned(), s.label.into_owned(), s.by))
        .collect();
    assert_eq!(
        sorts,
        [
            (
                "relevance".into(),
                "Relevance".into(),
                Some(SortBy::Relevance)
            ),
            ("name".into(), "Name".into(), Some(SortBy::Name)),
        ]
    );
}

#[tokio::test]
async fn resolves_mods() {
    let def = def(MODS_URL);
    let linux = on("linux");
    let ctx = ctx(&def, Some(&linux));
    let source = modlinks(Arc::default());

    let reveal = source.resolve(&ctx, "ItemReveal", None).await.unwrap();
    assert_eq!(reveal.id, "ItemReveal");
    assert_eq!(reveal.version.as_deref(), Some("0.1.0.0"));
    assert_eq!(reveal.format, ArtifactFormat::Archive);
    assert_eq!(reveal.kind, None);
    let deps: Vec<&str> = reveal.dependencies.iter().map(|d| d.id.as_str()).collect();
    assert_eq!(deps, ["api", "Randomizer 4", "MenuChanger"]);
    assert!(reveal.dependencies.iter().all(|d| d.source == "modlinks"));
    assert!(reveal.dependencies.iter().all(|d| d.req.is_any()));

    // by name, ignoring case
    let menu = source.resolve(&ctx, "menuchanger", None).await.unwrap();
    assert_eq!(menu.id, "MenuChanger");
    assert_eq!(menu.name, "Menu Changer");
    assert_eq!(menu.format, ArtifactFormat::File);

    // only the newest version
    let err = source
        .resolve(&ctx, "MenuChanger", Some("1.0.0.9"))
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("only has the newest version"), "{err}");
    let err = source.resolve(&ctx, "Nothing", None).await.unwrap_err();
    assert!(err.to_string().contains("no mod `Nothing`"), "{err}");
}

#[tokio::test]
async fn picks_each_systems_file() {
    let def = def(MODS_URL);
    let source = modlinks(Arc::default());
    for (platform, file) in [
        ("windows", "PaleCourt-Win.zip"),
        ("linux", "PaleCourt-Lin.zip"),
        ("mac", "PaleCourt-Mac.zip"),
    ] {
        let env = on(platform);
        let court = source
            .resolve(&ctx(&def, Some(&env)), "Pale Court", None)
            .await
            .unwrap();
        assert!(url(court.artifact).ends_with(file), "{platform}");
    }

    let windows = on("windows");
    let api = source
        .resolve(&ctx(&def, Some(&windows)), "api", None)
        .await
        .unwrap();
    assert_eq!(api.kind.as_deref(), Some("api"));
    assert_eq!(api.name, "Modding API");
    assert_eq!(api.version.as_deref(), Some("77"));
    assert!(api.dependencies.is_empty(), "the API needs nothing");
    assert!(url(api.artifact).ends_with("moddingapi.v77.windows.zip"));

    // a no-fit error, as the built-in source gives
    let mac = on("mac");
    let err = source
        .resolve(&ctx(&def, Some(&mac)), "api", None)
        .await
        .unwrap_err();
    assert!(matches!(err, Error::NoFit { .. }), "{err:?}");
    assert!(
        err.to_string().contains("only for Linux or Windows"),
        "{err}"
    );

    // with no profile, the system patchwork runs on (Linux, in CI)
    let own = source
        .resolve(&ctx(&def, None), "Pale Court", None)
        .await
        .unwrap();
    let own = url(own.artifact);
    let expected = match std::env::consts::OS {
        "windows" => "Win",
        "macos" => "Mac",
        _ => "Lin",
    };
    assert!(own.ends_with(&format!("PaleCourt-{expected}.zip")), "{own}");
}

#[tokio::test]
async fn lists_summarizes_and_searches() {
    let def = def(MODS_URL);
    let ctx = ctx(&def, None);
    let source = modlinks(Arc::default());

    let versions = source.versions(&ctx, "Pale Court").await.unwrap();
    assert_eq!(versions.all.len(), 1);
    assert_eq!(versions.all[0].number, "1.1.1.7");
    assert_eq!(versions.default.as_deref(), Some("1.1.1.7"));

    let summary = source.summary(&ctx, "ItemReveal").await.unwrap().unwrap();
    assert_eq!(summary.author.as_deref(), Some("someone, someone else"));
    assert_eq!(summary.latest_version.as_deref(), Some("0.1.0.0"));
    assert_eq!(summary.categories[0].id, "Gameplay");
    assert_eq!(
        summary.url.as_deref(),
        Some("https://github.com/x/ItemReveal")
    );

    let categories: Vec<String> = source
        .search_categories(&ctx)
        .await
        .unwrap()
        .into_iter()
        .map(|c| c.id)
        .collect();
    assert_eq!(categories, ["Boss", "Expansion", "Gameplay", "Library"]);

    let names = |page: patchwork_core::search::SearchPage| -> Vec<String> {
        page.items.into_iter().map(|m| m.id).collect()
    };
    let everything = source.search(&ctx, &query("")).await.unwrap();
    assert_eq!(everything.sort, "name");
    assert_eq!(everything.total, Some(3));
    assert_eq!(
        names(everything),
        ["ItemReveal", "MenuChanger", "Pale Court"]
    );
    let menu = source.search(&ctx, &query("menu")).await.unwrap();
    assert_eq!(menu.sort, "relevance");
    assert_eq!(names(menu), ["MenuChanger"]);
    assert_eq!(
        names(source.search(&ctx, &query("HALLOWNEST")).await.unwrap()),
        ["Pale Court"]
    );
    let mut tagged = query("");
    tagged.excluded_categories = vec!["Boss".into()];
    assert_eq!(
        names(source.search(&ctx, &tagged).await.unwrap()),
        ["ItemReveal", "MenuChanger"]
    );
}

#[tokio::test]
async fn keeps_catalogs_between_calls() {
    // an extension of its own, so other tests' fetches aren't kept here
    let ext = WasmExtension::load(&component("modlinks")).unwrap();
    let fetch = Arc::new(FakeFetch::default());
    let source = source_of(&ext, fetch.clone());
    let def = def(MODS_URL);
    let ctx = ctx(&def, None);
    source.resolve(&ctx, "ItemReveal", None).await.unwrap();
    source.search(&ctx, &query("menu")).await.unwrap();
    source.resolve(&ctx, "api", None).await.unwrap();
    source.summary(&ctx, "MenuChanger").await.unwrap();
    assert_eq!(*fetch.asked.lock().unwrap(), [MODS_URL, API_URL]);
}

#[tokio::test]
async fn only_fetches_from_its_hosts() {
    let def = def("https://example.org/ModLinks.xml");
    let fetch = Arc::new(FakeFetch::default());
    let source = modlinks(fetch.clone());
    let err = source
        .search(&ctx(&def, None), &query(""))
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("can't fetch from example.org"),
        "{err}"
    );
    assert!(fetch.asked.lock().unwrap().is_empty());
}

#[tokio::test]
async fn says_when_a_game_has_no_catalog() {
    let def: GameDef = toml::from_str(
        r#"
        schema = 1
        id = "other"
        name = "Other Game"
        [deployer]
        kind = "rules"
        "#,
    )
    .unwrap();
    let err = modlinks(Arc::default())
        .resolve(&ctx(&def, None), "ItemReveal", None)
        .await
        .unwrap_err();
    assert!(matches!(err, Error::Source { .. }), "{err:?}");
    assert!(
        err.to_string()
            .contains("Other Game has no ModLinks catalog"),
        "{err}"
    );
}
