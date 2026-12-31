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
            size: None,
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
async fn a_mod_picked_by_hand_is_checked_before_it_replaces_one() {
    let tmp = tempfile::tempdir().unwrap();
    let (pw, profile) = setup(tmp.path()).await;
    let picked = |id: &str, name: &str| Replacement {
        source: "by-env".to_owned(),
        id: id.to_owned(),
        name: name.to_owned(),
        version: None,
        url: None,
    };
    let check = |id: &'static str, name: &'static str| {
        let (pw, profile) = (&pw, &profile);
        async move {
            pw.check_replacement(profile, &to_forge(), "app", picked(id, name))
                .await
        }
    };

    // one that fits, with its version, and named by its source if not given
    assert_eq!(
        check("forge-app", "").await.unwrap(),
        ReplacementCheck::Fits(Replacement {
            version: Some("1.21.1+forge".to_owned()),
            ..picked("forge-app", "forge-app")
        })
    );
    // one that doesn't, itself
    let ReplacementCheck::NoFit { problems } = check("fabric-app", "Fabric App").await.unwrap()
    else {
        panic!("fabric-app fits forge");
    };
    assert_eq!(problems, ["fabric-app has no version for forge"]);
    // one already in the profile can't go in twice
    let err = check("both", "both").await.unwrap_err();
    assert!(err.to_string().contains("already"), "{err}");

    let actions = BTreeMap::from([("app".to_owned(), picked("forge-app", "Forge App").action())]);
    pw.migrate(&profile, &to_forge(), &actions)
        .await
        .unwrap_err(); // fabric-only still doesn't fit
    let actions = BTreeMap::from([
        ("app".to_owned(), picked("forge-app", "Forge App").action()),
        ("fabric-only".to_owned(), ModAction::Disable),
        ("pinned".to_owned(), ModAction::Unpin),
    ]);
    pw.migrate(&profile, &to_forge(), &actions).await.unwrap();
    let loaded = pw.load_profile(&profile).unwrap();
    assert_eq!(loaded.find("Forge App").unwrap().id, "forge-app");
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

/// Resolves every mod at the version of the game that's installed, except
/// `old`, which only has a version for 1.0, counting how often it's
/// resolved.
struct ForInstalled {
    dir: PathBuf,
    old_resolved: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

#[async_trait::async_trait]
impl Source for ForInstalled {
    fn id(&self) -> &str {
        "installed"
    }

    async fn resolve(
        &self,
        ctx: &SourceContext<'_>,
        id: &str,
        requested: Option<&str>,
    ) -> Result<crate::source::ResolvedMod> {
        let installed = ctx.env.and_then(|e| e.version.clone()).unwrap();
        if id == "old" {
            self.old_resolved
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if installed != "1.0" {
                return Err(Error::no_fit(
                    "installed",
                    format!("old has nothing for {installed}"),
                ));
            }
        }
        let version = requested.unwrap_or(&installed).to_owned();
        let path = self.dir.join(format!("{id}-{version}.txt"));
        fs::write(&path, format!("{id} {version}")).unwrap();
        Ok(crate::source::ResolvedMod {
            size: None,
            id: id.to_owned(),
            name: id.to_owned(),
            version: Some(version),
            artifact: ArtifactLocation::Path { path },
            format: ArtifactFormat::File,
            dependencies: Vec::new(),
            soft_dependencies: Vec::new(),
            incompatible: Default::default(),
            game_versions: None,
            env: Default::default(),
            kind: None,
        })
    }
}

struct Installed {
    _tmp: tempfile::TempDir,
    pw: Patchwork,
    profile: ProfileRef,
    game: PathBuf,
    old_resolved: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl Installed {
    fn set_version(&self, version: &str) {
        fs::write(
            self.game.join("version.json"),
            format!(r#"{{"version": "{version}"}}"#),
        )
        .unwrap();
    }

    fn locked(&self, id: &str) -> Option<String> {
        let lock = self.pw.load_lock(&self.profile).unwrap().unwrap();
        lock.mods.iter().find(|m| m.id == id)?.version.clone()
    }
}

/// A game whose version is read from its install, at 1.0, with a profile
/// of `mods` deployed to it.
async fn installed(mods: &[&str]) -> Installed {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("mods");
    fs::create_dir_all(&dir).unwrap();
    let old_resolved = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .source(ForInstalled {
            dir,
            old_resolved: old_resolved.clone(),
        })
        .deployer(NoDeployer)
        .open()
        .unwrap();
    let mut def = new_game("my-game", "none");
    def.detect.version = vec![crate::game::VersionProbe::Json {
        file: crate::relpath::RelPath::new("version.json").unwrap(),
        key: "version".to_owned(),
    }];
    pw.add_game(def).unwrap();
    let game = tmp.path().join("game");
    fs::create_dir_all(&game).unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    let it = Installed {
        _tmp: tmp,
        pw,
        profile,
        game,
        old_resolved,
    };
    it.set_version("1.0");
    it.pw.set_game_path("my-game", &it.game).unwrap();
    for id in mods {
        let spec = ModSpec {
            source: "installed".to_owned(),
            id: (*id).to_owned(),
            version: None,
        };
        it.pw.add_mod(&it.profile, spec, None, true).await.unwrap();
    }
    let plan = it.pw.plan_deploy(&it.profile).await.unwrap();
    it.pw.apply(&plan).unwrap();
    it
}

#[tokio::test]
async fn a_game_update_moves_mods_to_versions_for_it() {
    let it = installed(&["new", "old"]).await;
    let (pw, profile) = (&it.pw, &it.profile);
    assert_eq!(pw.game_update(profile).unwrap(), None);
    assert_eq!(it.locked("new").as_deref(), Some("1.0"));

    it.set_version("1.1");
    let update = pw.game_update(profile).unwrap().unwrap();
    assert_eq!((update.from.as_str(), update.to.as_str()), ("1.0", "1.1"));
    // the issue offers moving the mods first, then just deploying
    let issues = pw.issues(profile).unwrap();
    let changed = issues
        .iter()
        .find(|i| matches!(i.kind, crate::issue::IssueKind::GameChanged { .. }))
        .unwrap();
    assert_eq!(changed.fix, Some(crate::fix::Fix::Migrate));
    assert_eq!(changed.other_fixes, [crate::fix::Fix::Deploy]);
    assert!(
        changed.message.contains("(1.0 -> 1.1)"),
        "{}",
        changed.message
    );

    let plan = pw.plan_migration(profile, &BTreeMap::new()).await.unwrap();
    assert!(plan.changes_env());
    assert_eq!(plan.game, Some(update));
    assert_eq!(
        outcome(&plan, "new"),
        &Outcome::Moves {
            to: Some("1.1".to_owned())
        }
    );
    assert!(matches!(outcome(&plan, "old"), Outcome::NoFit { .. }));
    // planning changes nothing
    assert_eq!(it.locked("new").as_deref(), Some("1.0"));

    let actions = plan.default_actions(&ModAction::Disable);
    assert_eq!(
        actions,
        BTreeMap::from([("old".to_owned(), ModAction::Disable)])
    );
    pw.migrate(profile, &BTreeMap::new(), &actions)
        .await
        .unwrap();
    assert_eq!(it.locked("new").as_deref(), Some("1.1"));
    assert_eq!(it.locked("old"), None);
    assert!(
        !pw.load_profile(profile)
            .unwrap()
            .find("old")
            .unwrap()
            .enabled
    );

    // deploying records the new version, so it's dealt with
    pw.apply(&pw.plan_deploy(profile).await.unwrap()).unwrap();
    assert_eq!(pw.game_update(profile).unwrap(), None);
    assert!(
        !pw.issues(profile)
            .unwrap()
            .iter()
            .any(|i| matches!(i.kind, crate::issue::IssueKind::GameChanged { .. }))
    );
}

#[tokio::test]
async fn a_profile_whose_game_picks_its_version_has_no_game_updates() {
    let tmp = tempfile::tempdir().unwrap();
    let (pw, profile) = setup(tmp.path()).await;
    assert_eq!(pw.game_update(&profile).unwrap(), None);
    let plan = pw.plan_migration(&profile, &to_forge()).await.unwrap();
    assert_eq!(plan.game, None);
}

#[tokio::test]
async fn keeping_up_to_date_follows_a_game_update_that_needs_nothing_decided() {
    use crate::keep::{KeepOutcome, KeepUpToDate};
    let it = installed(&["new"]).await;
    let (pw, profile) = (&it.pw, &it.profile);
    pw.set_keep_up_to_date(profile, KeepUpToDate::Update)
        .unwrap();
    it.set_version("1.1");
    let outcome = pw
        .keep_up_to_date_pass(profile, &crate::cancel::Cancel::never())
        .await
        .unwrap();
    let KeepOutcome::Deployed { updated, .. } = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(updated.len(), 1);
    assert_eq!(updated[0].to.as_deref(), Some("1.1"));
    assert_eq!(it.locked("new").as_deref(), Some("1.1"));
    assert_eq!(pw.game_update(profile).unwrap(), None);
}

#[tokio::test]
async fn keeping_up_to_date_leaves_a_game_update_with_unfit_mods_to_the_user() {
    use crate::keep::{KeepOutcome, KeepUpToDate};
    use std::sync::atomic::Ordering;
    let it = installed(&["new", "old"]).await;
    let (pw, profile) = (&it.pw, &it.profile);
    pw.set_keep_up_to_date(profile, KeepUpToDate::Update)
        .unwrap();
    it.set_version("1.1");
    let never = crate::cancel::Cancel::never();
    let pass = || pw.keep_up_to_date_pass(profile, &never);
    let outcome = pass().await.unwrap();
    let KeepOutcome::NeedsYou { blocker } = &outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(blocker.fix(), Some(&crate::fix::Fix::Migrate));
    assert!(blocker.detail.contains("1.0 to 1.1"), "{}", blocker.detail);
    // nothing moved, and nothing's deployed
    assert_eq!(it.locked("new").as_deref(), Some("1.0"));
    assert!(pw.game_update(profile).unwrap().is_some());
    // the game update's issue is the one that says so
    let issues = pw.issues(profile).unwrap();
    assert!(
        !issues
            .iter()
            .any(|i| matches!(i.kind, crate::issue::IssueKind::KeepUpToDate { .. })),
        "{issues:?}"
    );

    // the next pass doesn't look into it again so soon
    let resolved = it.old_resolved.load(Ordering::SeqCst);
    assert_eq!(pass().await.unwrap(), outcome);
    assert_eq!(it.old_resolved.load(Ordering::SeqCst), resolved);
}

/// Says going back to an older version needs `saves` backed up, and
/// anything at all needs `empty` backed up (which is), and has a plain
/// note.
struct Worlds;

impl crate::ext::Extension for Worlds {
    fn id(&self) -> &'static str {
        "worlds"
    }

    fn register(&self, ext: &mut crate::ext::Registrar<'_>) {
        ext.migration_notes("notes", WorldNotes);
    }
}

struct WorldNotes;

impl crate::migration_note::MigrationNotes for WorldNotes {
    fn notes(&self, ctx: &MigrationContext<'_>) -> Vec<MigrationNote> {
        let mut notes = vec![
            MigrationNote::new("empty").back_up("empty"),
            MigrationNote::new(format!("plain {:?}", ctx.changed("version"))),
        ];
        if ctx.older() {
            notes.push(MigrationNote::new("older").back_up("saves"));
        }
        notes
    }
}

#[tokio::test]
async fn extensions_notes_go_in_the_plan_and_their_folders_can_be_backed_up() {
    let tmp = tempfile::tempdir().unwrap();
    let jars = tmp.path().join("jars");
    fs::create_dir_all(&jars).unwrap();
    fs::write(jars.join("fabric.jar"), "fabric").unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .source(ByEnv(jars))
        .deployer(NoDeployer)
        .extension(Worlds)
        .open()
        .unwrap();
    let mut def = new_game("blocks", "none");
    def.env = toml::from_str(
        r#"
        version = { name = "Game version" }
        loader = { name = "Mod loader", choices = ["fabric"], default = "fabric" }
        "#,
    )
    .unwrap();
    def.ext.insert("worlds".to_owned(), toml::Table::new());
    pw.add_game(def).unwrap();
    let game = tmp.path().join("game");
    fs::create_dir_all(game.join("saves/World")).unwrap();
    fs::write(game.join("saves/World/level.dat"), "world").unwrap();
    fs::create_dir_all(game.join("empty")).unwrap();
    pw.set_game_path("blocks", &game).unwrap();
    let profile = pw.create_profile("blocks", "default").unwrap();
    pw.set_env(&profile, "version", Some("1.21.1")).unwrap();

    let version = |v: &str| BTreeMap::from([("version".to_owned(), Some(v.to_owned()))]);
    let messages = |plan: &MigrationPlan| -> Vec<String> {
        plan.notes.iter().map(|n| n.message.clone()).collect()
    };
    let newer = pw
        .plan_migration(&profile, &version("1.21.4"))
        .await
        .unwrap();
    assert_eq!(
        messages(&newer),
        [r#"plain Some((Some("1.21.1"), Some("1.21.4")))"#]
    );
    assert!(newer.backup().is_empty());
    // nothing changes, nothing to say
    let same = pw.plan_migration(&profile, &BTreeMap::new()).await.unwrap();
    assert!(same.notes.is_empty());

    let older = pw
        .plan_migration(&profile, &version("1.20.1"))
        .await
        .unwrap();
    assert_eq!(messages(&older)[1], "older");
    assert_eq!(older.backup(), ["saves"]);

    let backup = pw
        .back_up_for_migration(&profile, &older.backup())
        .unwrap()
        .unwrap();
    assert!(backup.starts_with(tmp.path()));
    assert_eq!(
        fs::read_to_string(backup.join("saves/World/level.dat")).unwrap(),
        "world"
    );
    // the worlds themselves are left where they are
    assert!(game.join("saves/World/level.dat").exists());
    assert_eq!(
        pw.back_up_for_migration(&profile, &["missing".to_owned()])
            .unwrap(),
        None
    );
    assert!(
        pw.back_up_for_migration(&profile, &["../up".to_owned()])
            .is_err()
    );
}
