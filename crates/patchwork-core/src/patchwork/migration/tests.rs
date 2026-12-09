use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::PathBuf;

use super::*;
use crate::patchwork::tests::{NoDeployer, new_game};
use crate::paths::Paths;
use crate::source::{ArtifactFormat, ArtifactLocation, Source, SourceContext};

/// Resolves mods to `<dir>/<loader>.jar`, at `<version>+<loader>`, except:
/// ids starting `fabric-` only have Fabric versions, `app` needs
/// `fabric-lib`, and a version asked for only fits if it's the one it'd
/// pick anyway. Ids starting `lenient` give any version asked for, as
/// Modrinth does, saying it's for the loader after its `+`.
struct ByEnv(PathBuf);

#[async_trait::async_trait]
impl Source for ByEnv {
    fn id(&self) -> &str {
        "by-env"
    }

    async fn resolve(
        &self,
        ctx: &SourceContext<'_>,
        id: &str,
        requested: Option<&str>,
    ) -> Result<crate::source::ResolvedMod> {
        let env = ctx.env.expect("the profile picks its env");
        let loader = env.get("loader").unwrap();
        let version = format!("{}+{loader}", env.get("version").unwrap());
        if id.starts_with("fabric-") && loader != "fabric" {
            return Err(Error::no_fit(
                "by-env",
                format!("{id} has no version for {loader}"),
            ));
        }
        let mut supports = crate::compat::EnvSupport::default();
        let version = match requested {
            Some(requested) if id.starts_with("lenient") => {
                let (_, for_loader) = requested.split_once('+').unwrap();
                supports = supports.with("loader", [for_loader]);
                requested.to_owned()
            }
            _ => version,
        };
        if let Some(requested) = requested
            && requested != version
        {
            return Err(Error::no_fit(
                "by-env",
                format!("{id} has no version {requested} for {loader}"),
            ));
        }
        let dependencies = match id {
            "app" => vec![crate::source::Dependency {
                source: "by-env".to_owned(),
                id: "fabric-lib".to_owned(),
                req: crate::source::VersionReq::Any,
            }],
            _ => Vec::new(),
        };
        Ok(crate::source::ResolvedMod {
            id: id.to_owned(),
            name: id.to_owned(),
            version: Some(version),
            artifact: ArtifactLocation::Path {
                path: self.0.join(format!("{loader}.jar")),
            },
            format: ArtifactFormat::File,
            dependencies,
            soft_dependencies: Vec::new(),
            incompatible: Default::default(),
            game_versions: None,
            env: supports,
            kind: None,
        })
    }

    /// Mods starting `fabric-` only fit Fabric, others fit anything but
    /// version `0.1`, and `app` can't tell.
    async fn fits(
        &self,
        _ctx: &SourceContext<'_>,
        id: &str,
        envs: &[crate::environment::GameEnv],
    ) -> Result<Option<Vec<bool>>> {
        if id == "app" {
            return Ok(None);
        }
        Ok(Some(
            envs.iter()
                .map(|env| {
                    env.get("version") != Some("0.1")
                        && (!id.starts_with("fabric-") || env.get("loader") == Some("fabric"))
                })
                .collect(),
        ))
    }

    fn search_sorts(&self) -> Vec<crate::search::SearchSort> {
        vec![crate::search::SearchSort::new(
            "relevance",
            "Relevance",
            None,
        )]
    }

    /// Searching for `fabric-only` finds it, a port of it that fits
    /// anything and a mod by another name.
    async fn search(
        &self,
        _ctx: &SourceContext<'_>,
        query: &crate::search::SearchQuery,
    ) -> Result<crate::search::SearchPage> {
        let mut page = crate::search::SearchPage::empty("relevance");
        if query.text() != Some("fabric-only") {
            return Ok(page);
        }
        for (id, name) in [
            ("fabric-only", "fabric-only"),
            ("fabric-only-extra", "Fabric Only Extra"),
            ("only-forge", "Fabric Only (Forge port)"),
        ] {
            page.items.push(crate::search::ModSummary {
                source: "by-env".to_owned(),
                id: id.to_owned(),
                name: name.to_owned(),
                file: None,
                url: Some(format!("https://example.com/{id}")),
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
        }
        Ok(page)
    }
}

fn spec(id: &str, version: Option<&str>) -> ModSpec {
    ModSpec {
        source: "by-env".to_owned(),
        id: id.to_owned(),
        version: version.map(str::to_owned),
    }
}

/// A profile on 1.21.1 with Fabric and the loader version picked, with
/// `both`, `fabric-only`, `app` (needing `fabric-lib`) and `pinned`
/// (pinned to its Fabric version), locked. The source isn't set up for
/// searching, so nothing's found to replace them.
async fn setup(tmp: &std::path::Path) -> (Patchwork, ProfileRef) {
    setup_with(tmp, false).await
}

/// [`setup`], with the source set up for searching if `searchable`.
async fn setup_with(tmp: &std::path::Path, searchable: bool) -> (Patchwork, ProfileRef) {
    let jars = tmp.join("jars");
    fs::create_dir_all(&jars).unwrap();
    for loader in ["fabric", "forge"] {
        fs::write(jars.join(format!("{loader}.jar")), loader).unwrap();
    }
    let pw = Patchwork::builder(Paths::rooted(tmp))
        .source(ByEnv(jars))
        .deployer(NoDeployer)
        .open()
        .unwrap();
    let mut def = new_game("blocks", "none");
    def.env = toml::from_str(
        r#"
        version = { name = "Game version" }
        loader = { name = "Mod loader", choices = ["fabric", "forge"], default = "fabric" }
        loader-version = { name = "Loader version", depends = ["version", "loader"] }
        "#,
    )
    .unwrap();
    if searchable {
        def.sources.insert("by-env".to_owned(), toml::Table::new());
    }
    pw.add_game(def).unwrap();
    let profile = pw.create_profile("blocks", "default").unwrap();
    pw.set_env(&profile, "version", Some("1.21.1")).unwrap();
    pw.set_env(&profile, "loader-version", Some("0.16"))
        .unwrap();
    for (id, version) in [
        ("both", None),
        ("fabric-only", None),
        ("app", None),
        ("pinned", Some("1.21.1+fabric")),
    ] {
        pw.add_mod(&profile, spec(id, version), None, true)
            .await
            .unwrap();
    }
    pw.lock(&profile, false).await.unwrap();
    (pw, profile)
}

/// The profile's lockfile, as it's saved.
fn locked(pw: &Patchwork, profile: &ProfileRef) -> String {
    toml::to_string(&pw.load_lock(profile).unwrap().unwrap()).unwrap()
}

fn to_forge() -> BTreeMap<String, Option<String>> {
    BTreeMap::from([("loader".to_owned(), Some("forge".to_owned()))])
}

fn outcome<'a>(plan: &'a MigrationPlan, name: &str) -> &'a Outcome {
    &plan.mods.iter().find(|m| m.name == name).unwrap().outcome
}

#[test]
fn picking_another_value_clears_the_axes_that_depend_on_it() {
    let defs: crate::game::EnvDefs = toml::from_str(
        r#"
        version = { name = "Version" }
        loader = { name = "Loader", choices = ["a", "b"], default = "a" }
        loader-version = { name = "Loader version", depends = ["loader"] }
        extra = { name = "Extra", depends = ["loader-version"] }
        "#,
    )
    .unwrap();
    assert_eq!(defs.dependents("version"), Vec::<&str>::new());
    let mut found = defs.dependents("loader");
    found.sort();
    assert_eq!(found, ["extra", "loader-version"]);

    let mut picks = BTreeMap::from([
        ("loader-version".to_owned(), "1".to_owned()),
        ("extra".to_owned(), "x".to_owned()),
    ]);
    // the default, picked: nothing changes
    set_pick(&defs, &mut picks, "loader", Some("A")).unwrap();
    assert_eq!(picks.len(), 3);
    set_pick(&defs, &mut picks, "loader", Some("b")).unwrap();
    assert_eq!(
        picks,
        BTreeMap::from([("loader".to_owned(), "b".to_owned())])
    );

    let bad: std::result::Result<crate::game::EnvDefs, _> =
        toml::from_str(r#"a = { name = "A", depends = ["b"] }"#);
    assert!(bad.unwrap_err().to_string().contains("depends on `b`"));
}

#[tokio::test]
async fn a_plan_says_what_moving_does_to_each_mod_without_changing_anything() {
    let tmp = tempfile::tempdir().unwrap();
    let (pw, profile) = setup(tmp.path()).await;
    let lock_before = locked(&pw, &profile);
    let env_before = pw.load_profile(&profile).unwrap().env;

    let plan = pw.plan_migration(&profile, &to_forge()).await.unwrap();
    assert!(plan.changes_env());
    assert_eq!(plan.from["loader"], "fabric");
    assert_eq!(plan.to["loader"], "forge");
    // the loader's version was for Fabric
    assert!(!plan.picks.contains_key("loader-version"));
    assert_eq!(plan.picks["version"], "1.21.1");

    assert_eq!(
        *outcome(&plan, "both"),
        Outcome::Moves {
            to: Some("1.21.1+forge".to_owned())
        }
    );
    assert_eq!(
        *outcome(&plan, "fabric-only"),
        Outcome::NoFit {
            problems: vec!["fabric-only has no version for forge".to_owned()]
        }
    );
    assert_eq!(
        *outcome(&plan, "app"),
        Outcome::NoFit {
            problems: vec!["fabric-lib has no version for forge (needed by app)".to_owned()]
        }
    );
    assert_eq!(
        *outcome(&plan, "pinned"),
        Outcome::Pinned {
            version: "1.21.1+fabric".to_owned(),
            latest: Some("1.21.1+forge".to_owned()),
        }
    );
    assert_eq!(plan.mods[0].from.as_deref(), Some("1.21.1+fabric"));
    assert!(plan.added.is_empty());
    assert!(plan.dropped.is_empty());

    assert_eq!(
        plan.default_actions(&ModAction::Disable),
        BTreeMap::from([
            ("app".to_owned(), ModAction::Disable),
            ("fabric-only".to_owned(), ModAction::Disable),
            ("pinned".to_owned(), ModAction::Unpin),
        ])
    );

    // nothing's saved
    assert_eq!(locked(&pw, &profile), lock_before);
    assert_eq!(pw.load_profile(&profile).unwrap().env, env_before);

    // and staying put changes nothing
    let plan = pw.plan_migration(&profile, &BTreeMap::new()).await.unwrap();
    assert!(!plan.changes_env());
    assert!(plan.mods.iter().all(|m| m.outcome == Outcome::Same));
}

#[tokio::test]
async fn a_pinned_version_that_says_its_for_something_else_doesnt_fit() {
    let tmp = tempfile::tempdir().unwrap();
    let (pw, profile) = setup(tmp.path()).await;
    pw.add_mod(&profile, spec("lenient", Some("1.21.1+fabric")), None, true)
        .await
        .unwrap();
    pw.lock(&profile, false).await.unwrap();

    // staying put, it fits
    let plan = pw.plan_migration(&profile, &BTreeMap::new()).await.unwrap();
    assert_eq!(*outcome(&plan, "lenient"), Outcome::Same);

    let plan = pw.plan_migration(&profile, &to_forge()).await.unwrap();
    assert_eq!(
        *outcome(&plan, "lenient"),
        Outcome::Pinned {
            version: "1.21.1+fabric".to_owned(),
            latest: Some("1.21.1+forge".to_owned()),
        }
    );
    assert_eq!(
        plan.default_actions(&ModAction::Disable)["lenient"],
        ModAction::Unpin
    );
}

#[tokio::test]
async fn migrating_disables_what_doesnt_fit_and_relocks() {
    let tmp = tempfile::tempdir().unwrap();
    let (pw, profile) = setup(tmp.path()).await;
    let plan = pw.plan_migration(&profile, &to_forge()).await.unwrap();
    let actions = plan.default_actions(&ModAction::Disable);

    let lock = pw.migrate(&profile, &to_forge(), &actions).await.unwrap();
    let loaded = pw.load_profile(&profile).unwrap();
    assert_eq!(loaded.env.get("loader").map(String::as_str), Some("forge"));
    assert!(!loaded.env.contains_key("loader-version"));
    assert!(!loaded.find("fabric-only").unwrap().enabled);
    assert!(!loaded.find("app").unwrap().enabled);
    assert_eq!(loaded.find("pinned").unwrap().version, None);

    // the ones put aside aren't locked
    let mut got: Vec<(&str, Option<&str>)> = lock
        .mods
        .iter()
        .map(|m| (m.name.as_str(), m.version.as_deref()))
        .collect();
    got.sort();
    assert_eq!(
        got,
        [
            ("both", Some("1.21.1+forge")),
            ("pinned", Some("1.21.1+forge"))
        ]
    );
    assert_eq!(locked(&pw, &profile), toml::to_string(&lock).unwrap());

    // turning one back on there needs it to fit again
    pw.set_enabled(&profile, "fabric-only", true).unwrap();
    let err = pw.lock(&profile, false).await.unwrap_err();
    assert!(err.blocker().is_some(), "{err}");
}

#[tokio::test]
async fn migrating_can_remove_what_doesnt_fit() {
    let tmp = tempfile::tempdir().unwrap();
    let (pw, profile) = setup(tmp.path()).await;
    let plan = pw.plan_migration(&profile, &to_forge()).await.unwrap();
    let actions = plan.default_actions(&ModAction::Remove);
    assert_eq!(actions["pinned"], ModAction::Unpin);

    pw.migrate(&profile, &to_forge(), &actions).await.unwrap();
    let loaded = pw.load_profile(&profile).unwrap();
    let names: Vec<&str> = loaded.mods.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["both", "pinned"]);
}

#[tokio::test]
async fn a_migration_that_cant_lock_leaves_the_profile_as_it_was() {
    let tmp = tempfile::tempdir().unwrap();
    let (pw, profile) = setup(tmp.path()).await;
    let lock_before = locked(&pw, &profile);
    let env_before = pw.load_profile(&profile).unwrap().env;

    // nothing done about the ones that don't fit
    let actions = BTreeMap::from([("pinned".to_owned(), ModAction::Unpin)]);
    let err = pw
        .migrate(&profile, &to_forge(), &actions)
        .await
        .unwrap_err();
    assert!(err.blocker().is_some(), "{err}");

    let loaded = pw.load_profile(&profile).unwrap();
    assert_eq!(loaded.env, env_before);
    assert_eq!(
        loaded.find("pinned").unwrap().version.as_deref(),
        Some("1.21.1+fabric")
    );
    assert_eq!(locked(&pw, &profile), lock_before);
}

#[test]
fn replacements_go_by_name() {
    let extra: HashSet<String> = ["forge", "port"].map(str::to_owned).into();
    let m = |name, found| name_match(name, found, &extra);
    assert_eq!(m("Xaero's Minimap", "Xaeros Minimap"), Some(0));
    assert_eq!(m("Fabric API", "fabric-api"), Some(0));
    assert_eq!(m("Fabric API", "Fabric API (Forge port)"), Some(1));
    assert_eq!(m("Fabric API", "Forge API"), None);
    assert_eq!(m("Sodium", "Sodium Extra"), None);
    assert_eq!(m("Sodium", "Forge"), None);
    assert_eq!(m("!!", "!!"), None);
}

#[tokio::test]
async fn a_mod_with_nothing_that_fits_can_be_replaced_by_one_of_the_same_name() {
    let tmp = tempfile::tempdir().unwrap();
    let (pw, profile) = setup_with(tmp.path(), true).await;
    let plan = pw.plan_migration(&profile, &to_forge()).await.unwrap();
    let found = |name: &str| {
        plan.mods
            .iter()
            .find(|m| m.name == name)
            .unwrap()
            .replacement
            .clone()
    };
    let replacement = found("fabric-only").unwrap();
    assert_eq!(
        replacement,
        Replacement {
            source: "by-env".to_owned(),
            id: "only-forge".to_owned(),
            name: "Fabric Only (Forge port)".to_owned(),
            version: Some("1.21.1+forge".to_owned()),
            url: Some("https://example.com/only-forge".to_owned()),
        }
    );
    // nothing by its name, and ones that fit aren't looked for
    assert_eq!(found("app"), None);
    assert_eq!(found("both"), None);

    let actions = plan.default_actions(&ModAction::Disable);
    assert_eq!(actions["fabric-only"], replacement.action());
    assert_eq!(actions["app"], ModAction::Disable);

    let lock = pw.migrate(&profile, &to_forge(), &actions).await.unwrap();
    let loaded = pw.load_profile(&profile).unwrap();
    let names: Vec<&str> = loaded.mods.iter().map(|m| m.name.as_str()).collect();
    // in the same place
    assert_eq!(names, ["both", "Fabric Only (Forge port)", "app", "pinned"]);
    let new = loaded.find("Fabric Only (Forge port)").unwrap();
    assert_eq!((new.id.as_str(), new.enabled), ("only-forge", true));
    assert!(
        lock.mods
            .iter()
            .any(|m| m.name == "Fabric Only (Forge port)")
    );

    // and it isn't put in twice
    let err = pw
        .migrate(
            &profile,
            &BTreeMap::new(),
            &BTreeMap::from([("both".to_owned(), replacement.action())]),
        )
        .await
        .unwrap_err();
    assert!(err.to_string().contains("already"), "{err}");
}

#[tokio::test]
async fn readiness_goes_by_what_sources_say() {
    let tmp = tempfile::tempdir().unwrap();
    let (pw, profile) = setup(tmp.path()).await;
    pw.set_enabled(&profile, "pinned", false).unwrap();
    let candidates = BTreeMap::from([
        (
            "loader".to_owned(),
            vec!["fabric".to_owned(), "forge".to_owned(), "nope".to_owned()],
        ),
        (
            "version".to_owned(),
            vec!["1.21.1".to_owned(), "0.1".to_owned()],
        ),
    ]);
    let found = pw.env_readiness(&profile, &candidates).await.unwrap();
    let get = |axis: &str, value: &str| found[axis][value].clone();
    // `pinned` is off, so it isn't counted; `app` can't be told about
    let ready = |ready, unfit: &[&str]| Readiness {
        ready,
        unfit: unfit.iter().map(|s| s.to_string()).collect(),
        unknown: 1,
    };
    assert_eq!(get("loader", "fabric"), ready(2, &[]));
    assert_eq!(get("loader", "forge"), ready(1, &["fabric-only"]));
    assert_eq!(get("version", "1.21.1"), ready(2, &[]));
    assert_eq!(get("version", "0.1"), ready(0, &["both", "fabric-only"]));
    assert_eq!(get("version", "0.1").known(), 2);
    // a value that can't be picked is left out
    assert!(!found["loader"].contains_key("nope"));
    // and nothing's changed
    assert_eq!(
        pw.load_profile(&profile).unwrap().env.get("loader"),
        None::<&String>
    );
}
