//! Searching: what reaches the source.

use super::*;
use crate::paths::Paths;
use crate::search::{Category, SearchSort};
use crate::source::SourceContext;

/// Finds one mod, whose name says what it was asked for: the kinds, the
/// categories and the env, like `kinds=shader categories=fx env=1.21.1/fabric`.
struct Echo;

#[async_trait::async_trait]
impl Source for Echo {
    fn id(&self) -> &str {
        "echo"
    }

    async fn resolve(
        &self,
        _ctx: &SourceContext<'_>,
        _id: &str,
        _requested: Option<&str>,
    ) -> Result<crate::source::ResolvedMod> {
        unreachable!("only searched")
    }

    fn search_sorts(&self) -> Vec<SearchSort> {
        vec![SearchSort::new("relevance", "Relevance", None)]
    }

    async fn search_categories(&self, _ctx: &SourceContext<'_>) -> Result<Vec<Category>> {
        Ok(vec![Category {
            id: "fx".to_owned(),
            name: "Effects".to_owned(),
        }])
    }

    async fn search(&self, ctx: &SourceContext<'_>, query: &SearchQuery) -> Result<SearchPage> {
        let env = ctx.env.map(|e| {
            format!(
                "{}/{}",
                e.version.as_deref().unwrap_or("-"),
                e.get("loader").unwrap_or("-")
            )
        });
        let name = format!(
            "kinds={} categories={} env={}",
            query.kinds.join(","),
            query.categories.join(","),
            env.as_deref().unwrap_or("none"),
        );
        let mut page = SearchPage::empty("relevance");
        page.items.push(ModSummary {
            source: "echo".to_owned(),
            id: "echo".to_owned(),
            name,
            file: None,
            url: None,
            author: None,
            author_url: None,
            summary: None,
            icon_url: None,
            downloads: None,
            rating: None,
            updated: None,
            latest_version: None,
            categories: Vec::new(),
        });
        Ok(page)
    }
}

/// A game searched on [`Echo`], with a version and a mod loader to pick,
/// and a profile of it on 1.21.1 with Fabric.
fn setup(tmp: &Path) -> (Patchwork, ProfileRef) {
    let pw = Patchwork::builder(Paths::rooted(tmp))
        .source(Echo)
        .deployer(NoDeployer)
        .open()
        .unwrap();
    let mut def = new_game("blocks", "none");
    def.env = toml::from_str(
        r#"
        version = { name = "Game version" }
        loader = { name = "Mod loader", choices = ["fabric", "forge"], default = "fabric" }
        "#,
    )
    .unwrap();
    def.sources.insert("echo".to_owned(), toml::Table::new());
    pw.add_game(def).unwrap();
    let profile = pw.create_profile("blocks", "default").unwrap();
    pw.set_env(&profile, "version", Some("1.21.1")).unwrap();
    pw.set_env(&profile, "loader", Some("fabric")).unwrap();
    (pw, profile)
}

async fn asked(pw: &Patchwork, profile: Option<&ProfileRef>, query: SearchQuery) -> String {
    let page = match profile {
        Some(profile) => pw.search_for(profile, "echo", &query).await,
        None => pw.search("blocks", "echo", &query).await,
    };
    page.unwrap().items.remove(0).name
}

#[tokio::test]
async fn kinds_are_kept_with_categories() {
    let tmp = tempfile::tempdir().unwrap();
    let (pw, _) = setup(tmp.path());
    let query = SearchQuery {
        categories: vec!["Effects".to_owned()],
        kinds: vec!["shader".to_owned()],
        ..SearchQuery::default()
    };
    assert_eq!(
        asked(&pw, None, query).await,
        "kinds=shader categories=fx env=none"
    );
}

#[tokio::test]
async fn a_profiles_search_goes_by_what_it_runs_on() {
    let tmp = tempfile::tempdir().unwrap();
    let (pw, profile) = setup(tmp.path());
    assert_eq!(
        asked(&pw, Some(&profile), SearchQuery::default()).await,
        "kinds= categories= env=1.21.1/fabric"
    );
    // and without one, anything goes
    assert_eq!(
        asked(&pw, None, SearchQuery::default()).await,
        "kinds= categories= env=none"
    );
}

/// A source like [`Echo`] that can't search until it's given a token.
struct NeedsToken;

#[async_trait::async_trait]
impl Source for NeedsToken {
    fn id(&self) -> &str {
        "needs-token"
    }

    fn settings(&self) -> Vec<crate::settings::SettingSpec> {
        vec![crate::settings::SettingSpec::new(
            "token",
            "Token",
            crate::settings::SettingKind::Secret,
        )]
    }

    fn ready(&self, settings: Option<&toml::Table>) -> bool {
        settings.is_some_and(|s| s.contains_key("token"))
    }

    async fn resolve(
        &self,
        _ctx: &SourceContext<'_>,
        _id: &str,
        _requested: Option<&str>,
    ) -> Result<crate::source::ResolvedMod> {
        unreachable!("only listed")
    }

    fn search_sorts(&self) -> Vec<SearchSort> {
        vec![SearchSort::new("relevance", "Relevance", None)]
    }
}

#[test]
fn sources_not_ready_are_left_out_of_searches() {
    let tmp = tempfile::tempdir().unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .source(Echo)
        .source(NeedsToken)
        .deployer(NoDeployer)
        .open()
        .unwrap();
    let mut def = new_game("blocks", "none");
    def.sources.insert("echo".to_owned(), toml::Table::new());
    def.sources
        .insert("needs-token".to_owned(), toml::Table::new());
    pw.add_game(def).unwrap();
    assert_eq!(pw.search_sources("blocks").unwrap(), ["echo"]);
    assert_eq!(
        pw.unready_search_sources("blocks").unwrap(),
        ["needs-token"]
    );

    pw.set_source_setting("needs-token", "token", Some("abc".into()))
        .unwrap();
    assert_eq!(
        pw.search_sources("blocks").unwrap(),
        ["echo", "needs-token"]
    );
    assert!(pw.unready_search_sources("blocks").unwrap().is_empty());
}
