use std::cmp::Ordering;

use std::collections::BTreeMap;

use patchwork_core::environment::GameEnv;

use super::*;

fn minecraft() -> GameDef {
    toml::from_str(
        r#"
        schema = 1
        id = "minecraft"
        name = "Minecraft"

        [sources.modrinth]
        project_types = ["mod", "resourcepack"]
        loaders.quilt = ["quilt", "fabric"]

        [env.version]
        name = "Minecraft version"

        [env.loader]
        name = "Mod loader"
        choices = ["fabric", "quilt", "forge", "neoforge"]
        default = "fabric"

        [deployer]
        kind = "rules"
        "#,
    )
    .unwrap()
}

fn env(version: Option<&str>, loader: &str) -> GameEnv {
    GameEnv {
        version: version.map(str::to_owned),
        axes: BTreeMap::from([(LOADER.to_owned(), loader.to_owned())]),
        ..Default::default()
    }
}

fn ctx<'a>(game: &'a GameDef, env: Option<&'a GameEnv>) -> SourceContext<'a> {
    SourceContext {
        game,
        config: game.sources.get(ID),
        settings: None,
        env,
        links: patchwork_core::links::Links::none(),
    }
}

// trimmed from what /v2/project/sodium returns
const PROJECT: &str = r#"{
    "id": "AANobbMI",
    "slug": "sodium",
    "title": "Sodium",
    "description": "A high-performance rendering engine replacement for Minecraft.",
    "project_type": "mod",
    "icon_url": "https://cdn.modrinth.com/data/AANobbMI/icon.webp",
    "downloads": 256684799,
    "followers": 42251,
    "updated": "2026-10-15T17:51:44.107526Z",
    "categories": ["optimization"],
    "loaders": ["fabric", "neoforge", "quilt"]
}"#;

const VERSION: &str = r#"{
    "id": "SMxNOGZ6",
    "project_id": "AANobbMI",
    "name": "Sodium 0.8.13 for Fabric 1.21.1",
    "version_number": "mc1.21.1-0.8.13-fabric",
    "changelog": "Fixes things.",
    "date_published": "2026-08-28T20:55:02.424329Z",
    "version_type": "release",
    "game_versions": ["1.21", "1.21.1"],
    "loaders": ["fabric", "quilt"],
    "files": [
        {
            "url": "https://cdn.modrinth.com/data/AANobbMI/versions/SMxNOGZ6/sources.jar",
            "filename": "sodium-sources.jar",
            "primary": false
        },
        {
            "url": "https://cdn.modrinth.com/data/AANobbMI/versions/SMxNOGZ6/sodium-fabric-0.8.13%2Bmc1.21.1.jar",
            "filename": "sodium-fabric-0.8.13+mc1.21.1.jar",
            "primary": true
        }
    ],
    "dependencies": [
        {"version_id": null, "project_id": "P7dR8mSH", "file_name": null, "dependency_type": "required"},
        {"version_id": "abcd1234", "project_id": "eXts2L7r", "file_name": null, "dependency_type": "required"},
        {"version_id": "efgh5678", "project_id": null, "file_name": null, "dependency_type": "required"},
        {"version_id": null, "project_id": "optional1", "file_name": null, "dependency_type": "optional"},
        {"version_id": null, "project_id": "embedded1", "file_name": null, "dependency_type": "embedded"},
        {"version_id": null, "project_id": "clash1", "file_name": null, "dependency_type": "incompatible"},
        {"version_id": "ijkl9012", "project_id": "clash2", "file_name": null, "dependency_type": "incompatible"},
        {"version_id": null, "project_id": null, "file_name": "lib.jar", "dependency_type": "required"}
    ]
}"#;

fn version(number: &str, kind: &str) -> Version {
    let mut v: Version = serde_json::from_str(VERSION).unwrap();
    v.id = format!("id-{number}");
    v.version_number = number.to_owned();
    v.version_type = kind.to_owned();
    v
}

#[test]
fn converts_a_version() {
    let game = minecraft();
    let project: Project = serde_json::from_str(PROJECT).unwrap();
    let version: Version = serde_json::from_str(VERSION).unwrap();
    let numbers = HashMap::from([
        (
            "abcd1234".to_owned(),
            ("eXts2L7r".to_owned(), "11.0.5".to_owned()),
        ),
        (
            "efgh5678".to_owned(),
            ("Ha28R6CL".to_owned(), "2.0".to_owned()),
        ),
        (
            "ijkl9012".to_owned(),
            ("clash2".to_owned(), "0.4".to_owned()),
        ),
    ]);
    let config = config(&ctx(&game, None)).unwrap();
    let resolved = to_resolved(&game, &config, &project, version, &numbers).unwrap();

    assert_eq!(resolved.id, "AANobbMI");
    assert_eq!(resolved.name, "sodium");
    assert_eq!(resolved.version.as_deref(), Some("mc1.21.1-0.8.13-fabric"));
    assert_eq!(resolved.format, ArtifactFormat::File);
    // the primary file, not the first
    assert_eq!(
        resolved.artifact.file_name(),
        "sodium-fabric-0.8.13+mc1.21.1.jar"
    );
    assert_eq!(
        resolved.dependencies,
        vec![
            Dependency {
                source: ID.to_owned(),
                id: "P7dR8mSH".to_owned(),
                req: VersionReq::Any,
            },
            Dependency {
                source: ID.to_owned(),
                id: "eXts2L7r".to_owned(),
                req: VersionReq::Exact("11.0.5".to_owned()),
            },
            // the project comes from the version it asks for
            Dependency {
                source: ID.to_owned(),
                id: "Ha28R6CL".to_owned(),
                req: VersionReq::Exact("2.0".to_owned()),
            },
        ]
    );
    // incompatible ones are kept to check for, not installed
    assert_eq!(
        resolved.incompatible,
        vec![
            Dependency {
                source: ID.to_owned(),
                id: "clash1".to_owned(),
                req: VersionReq::Any,
            },
            Dependency {
                source: ID.to_owned(),
                id: "clash2".to_owned(),
                req: VersionReq::Exact("0.4".to_owned()),
            },
        ]
    );
    let supports = resolved.game_versions.unwrap();
    assert_eq!(supports.matches("1.21.1"), Some(true));
    assert_eq!(supports.matches("1.21.2"), Some(false));
    let loaders: Vec<_> = resolved.env.iter().collect();
    assert_eq!(
        loaders,
        [(LOADER, ["fabric".to_owned(), "quilt".to_owned()].as_slice())]
    );
    assert_eq!(resolved.kind.as_deref(), Some("mod"));
}

#[test]
fn kinds_are_project_types() {
    let game = minecraft();
    let config = config(&ctx(&game, None)).unwrap();
    let kind = |project_type: &str, loaders: &[&str]| {
        let mut project: Project = serde_json::from_str(PROJECT).unwrap();
        project.project_type = project_type.to_owned();
        let mut version = version("1.0", "release");
        version.loaders = loaders.iter().map(|l| l.to_string()).collect();
        to_resolved(&game, &config, &project, version, &HashMap::new())
            .unwrap()
            .kind
            .unwrap()
    };
    assert_eq!(kind("shader", &["iris", "optifine"]), "shader");
    assert_eq!(kind("resourcepack", &["minecraft"]), "resourcepack");
    // Modrinth calls datapacks mods that only load as datapacks
    assert_eq!(kind("mod", &["datapack"]), "datapack");
    assert_eq!(kind("mod", &["datapack", "fabric"]), "mod");
}

#[test]
fn mods_say_which_side_they_run_on() {
    let side = |project_type: &str, client: &str, server: &str| {
        side(project_type, Some(client), Some(server)).map(|c| c.name)
    };
    let client = Some("Client-side".to_owned());
    let server = Some("Server-side".to_owned());
    assert_eq!(side("mod", "required", "unsupported"), client);
    assert_eq!(side("mod", "optional", "unsupported"), client);
    assert_eq!(side("mod", "required", "optional"), client);
    assert_eq!(side("mod", "unsupported", "required"), server);
    assert_eq!(side("mod", "optional", "required"), server);
    assert_eq!(
        side("mod", "required", "required").as_deref(),
        Some("Client and server")
    );
    // works on either alone
    assert_eq!(side("mod", "optional", "optional"), None);
    assert_eq!(side("mod", "unknown", "required"), None);
    // resource packs are always the client's
    assert_eq!(side("resourcepack", "required", "unsupported"), None);
}

#[test]
fn project_summaries_start_with_the_side() {
    let mut project: Project = serde_json::from_str(PROJECT).unwrap();
    project.client_side = Some("required".to_owned());
    project.server_side = Some("unsupported".to_owned());
    let names: Vec<String> = project_to_summary(project)
        .categories
        .into_iter()
        .map(|c| c.name)
        .collect();
    assert_eq!(names, ["Client-side", "Optimization"]);
}

#[test]
fn sides_are_left_out_of_search_filters() {
    let game = minecraft();
    let config = config(&ctx(&game, None)).unwrap();
    let filter = Filter::new(&ctx(&game, None), &config, None);
    let query = SearchQuery {
        categories: vec!["side:client".to_owned()],
        excluded_categories: vec!["side:server".to_owned(), "magic".to_owned()],
        kinds: Vec::new(),
        ..Default::default()
    };
    let facets = facets(&["mod".to_owned()], &filter, &query);
    assert!(
        !facets.iter().flatten().any(|f| f.contains("side")),
        "{facets:?}"
    );
    assert!(facets.contains(&vec!["categories!=magic".to_owned()]));
}

#[test]
fn only_the_games_mod_loaders_count() {
    let game = minecraft();
    let mut project: Project = serde_json::from_str(PROJECT).unwrap();
    // a datapack that's also packed as a mod
    project.loaders = vec!["datapack".into(), "fabric".into()];
    let e = env(Some("1.21.1"), "fabric");
    let ctx = ctx(&game, Some(&e));
    let config = config(&ctx).unwrap();
    assert_eq!(
        Filter::new(&ctx, &config, Some(&project.loaders))
            .loader
            .as_deref(),
        Some("fabric")
    );
    // a datapack, resource pack or shader runs on no loader at all
    project.loaders = vec!["datapack".into()];
    let filter = Filter::new(&ctx, &config, Some(&project.loaders));
    assert_eq!(
        filter,
        Filter {
            game_version: Some("1.21.1".into()),
            loader: None,
            accepts: Vec::new(),
        }
    );
    let mut version = version("1.0", "release");
    version.loaders = vec!["iris".into(), "optifine".into()];
    let resolved = to_resolved(&game, &config, &project, version, &HashMap::new()).unwrap();
    assert!(resolved.env.is_empty());
}

#[test]
fn dependencies_made_only_for_other_loaders_are_left_out() {
    let game = minecraft();
    let with_loaders = |id: &str, loaders: &[&str]| {
        let mut project: Project = serde_json::from_str(PROJECT).unwrap();
        project.id = id.to_owned();
        project.loaders = loaders.iter().map(|l| (*l).to_owned()).collect();
        project
    };
    let deps = [
        // what a NeoForge build of Dynamic Crosshair lists
        with_loaders("fabric-api", &["fabric"]),
        with_loaders("both", &["fabric", "neoforge"]),
        with_loaders("pack", &["minecraft"]),
        with_loaders("unsaid", &[]),
    ];
    let other = |loader: &str, version_loaders: &[&str]| {
        let e = env(Some("1.21.1"), loader);
        let ctx = ctx(&game, Some(&e));
        let config = config(&ctx).unwrap();
        let filter = Filter::new(&ctx, &config, Some(&["fabric".to_owned()]));
        let version_loaders: Vec<String> =
            version_loaders.iter().map(|l| (*l).to_owned()).collect();
        for_other_loaders(&game, &filter, &version_loaders, &deps)
    };
    assert_eq!(other("neoforge", &["neoforge"]), ["fabric-api"]);
    // Quilt runs Fabric mods, so it may well need Fabric API
    assert!(other("quilt", &["quilt"]).is_empty());
    assert!(other("fabric", &["fabric"]).is_empty());
    // a version that isn't for the profile's loader is another problem
    assert!(other("neoforge", &["fabric"]).is_empty());
}

#[test]
fn quilt_runs_fabric_mods() {
    let game = minecraft();
    let e = env(Some("1.21.1"), "quilt");
    let ctx = ctx(&game, Some(&e));
    let config = config(&ctx).unwrap();
    let project: Project = serde_json::from_str(PROJECT).unwrap();
    let filter = Filter::new(&ctx, &config, Some(&project.loaders));
    assert_eq!(filter.accepts, ["quilt", "fabric"]);
    assert_eq!(filter.describe(&game), "Minecraft 1.21.1 with quilt");
    // so a fabric-only file works for quilt profiles too, but not forge ones
    let mut version = version("1.0", "release");
    version.loaders = vec!["fabric".into()];
    let resolved = to_resolved(&game, &config, &project, version, &HashMap::new()).unwrap();
    let loaders: Vec<_> = resolved.env.iter().collect();
    assert_eq!(
        loaders,
        [(LOADER, ["fabric".to_owned(), "quilt".to_owned()].as_slice())]
    );
    // loaders accept just their own files unless the game says otherwise
    assert_eq!(config.accepts("forge"), ["forge"]);
}

#[test]
fn picks_the_newest_release_unless_asked_for_another() {
    let versions = || {
        vec![
            version("3.0-beta", "beta"),
            version("2.0", "release"),
            version("1.0", "release"),
        ]
    };
    let number = |v: Option<Version>| v.map(|v| v.version_number);
    assert_eq!(number(pick(versions(), None)).as_deref(), Some("2.0"));
    assert_eq!(
        number(pick(versions(), Some("3.0-beta"))).as_deref(),
        Some("3.0-beta")
    );
    // by id too
    assert_eq!(
        number(pick(versions(), Some("id-1.0"))).as_deref(),
        Some("1.0")
    );
    assert_eq!(number(pick(versions(), Some("4.0"))), None);
    // betas are better than nothing
    let betas = vec![version("2.0-beta", "beta"), version("1.0-alpha", "alpha")];
    assert_eq!(number(pick(betas, None)).as_deref(), Some("2.0-beta"));
}

#[test]
fn versions_say_their_channel_and_the_default() {
    // like ScalableLux: alphas newer than the newest release, which is the
    // default
    let versions = to_versions(vec![
        version("0.3.0-alpha.7", "alpha"),
        version("0.2.0-beta", "beta"),
        version("0.1.0.1", "release"),
        version("0.1.0", "release"),
    ]);
    assert_eq!(versions.default.as_deref(), Some("0.1.0.1"));
    assert_eq!(
        versions.get("0.3.0-alpha.7").map(|v| v.channel),
        Some(Channel::Alpha)
    );
    assert_eq!(
        versions.get("0.2.0-beta").map(|v| v.channel),
        Some(Channel::Beta)
    );
    assert_eq!(versions.pick(Channel::Release), Some("0.1.0.1"));
    assert_eq!(versions.pick(Channel::Beta), Some("0.2.0-beta"));
    // betas are better than nothing
    let betas = to_versions(vec![version("2.0-beta", "beta")]);
    assert_eq!(betas.default.as_deref(), Some("2.0-beta"));
}

#[test]
fn the_game_version_has_to_be_picked_first() {
    let game = minecraft();
    let unpicked = env(None, "fabric");
    let err = check_version_picked(&ctx(&game, Some(&unpicked))).unwrap_err();
    assert!(err.to_string().contains("Minecraft version"), "{err}");
    assert!(check_version_picked(&ctx(&game, None)).is_err());
    let picked = env(Some("1.21.1"), "fabric");
    assert!(check_version_picked(&ctx(&game, Some(&picked))).is_ok());
}

#[test]
fn searches_only_need_mods_to_run_on_the_loader() {
    let types = vec!["mod".to_owned(), "resourcepack".to_owned()];
    let filter = Filter {
        game_version: Some("1.21.1".into()),
        loader: Some("quilt".into()),
        accepts: vec!["quilt".into(), "fabric".into()],
    };
    let query = SearchQuery {
        categories: vec!["optimization".into(), "utility".into()],
        excluded_categories: vec!["cursed".into()],
        kinds: Vec::new(),
        ..Default::default()
    };
    assert_eq!(
        facets(&types, &filter, &query),
        vec![
            vec!["project_type:mod", "project_type:resourcepack"],
            vec!["versions:1.21.1"],
            vec![
                "categories:quilt",
                "categories:fabric",
                "project_type:resourcepack"
            ],
            vec!["categories:optimization", "categories:utility"],
            vec!["categories!=cursed"],
        ]
    );
    // without mods, the loader doesn't matter
    let packs = vec!["resourcepack".to_owned()];
    assert_eq!(facets(&packs, &filter, &SearchQuery::default()).len(), 2);
}

#[test]
fn recognizes_project_urls() {
    let parse = |url| parse_project_url(url);
    assert_eq!(
        parse("https://modrinth.com/mod/sodium"),
        Some(("sodium".into(), None))
    );
    assert_eq!(
        parse("https://modrinth.com/shader/complementary-reimagined/version/r5.5.1"),
        Some(("complementary-reimagined".into(), Some("r5.5.1".into())))
    );
    assert_eq!(
        parse("https://modrinth.com/mod/sodium/versions?l=fabric"),
        Some(("sodium".into(), None))
    );
    assert_eq!(
        parse(
            "https://cdn.modrinth.com/data/AANobbMI/versions/u1OEbNKx/sodium-fabric-0.6.13%2Bmc1.21.1.jar"
        ),
        Some(("AANobbMI".into(), Some("u1OEbNKx".into())))
    );
    assert_eq!(
        parse("https://cdn.modrinth.com/data/AANobbMI/images/icon.png"),
        None
    );
    assert_eq!(parse("https://modrinth.com/user/jellysquid3"), None);
    assert_eq!(parse("https://example.com/mod/sodium"), None);
}

#[test]
fn compares_versions_with_game_versions_in() {
    let m = Modrinth;
    assert_eq!(m.compare_versions("v1.2", "1.10"), Some(Ordering::Less));
    assert_eq!(
        m.compare_versions("mc1.21-0.8", "mc1.21-0.8"),
        Some(Ordering::Equal)
    );
    assert_eq!(
        m.compare_versions("mc1.21-0.8", "mc1.21-0.9"),
        Some(Ordering::Less)
    );
    assert_eq!(m.compare_versions("5.2SE", "5.3SE"), None);
}

#[test]
fn search_hits_leave_loaders_out_of_categories() {
    let hit: Hit = serde_json::from_str(
        r#"{
            "project_id": "AANobbMI",
            "slug": "sodium",
            "title": "Sodium",
            "description": "Fast.",
            "project_type": "mod",
            "author": "jellysquid3",
            "categories": ["fabric", "game-mechanics", "quilt"],
            "client_side": "required",
            "server_side": "required",
            "downloads": 10,
            "follows": 2,
            "icon_url": null,
            "date_modified": "2026-10-15T17:51:36.063140+00:00"
        }"#,
    )
    .unwrap();
    let summary = hit_to_summary(&minecraft(), hit);
    assert_eq!(
        summary.url.as_deref(),
        Some("https://modrinth.com/mod/sodium")
    );
    assert_eq!(
        summary.categories,
        vec![
            Category {
                id: "side:both".into(),
                name: "Client and server".into(),
            },
            Category {
                id: "game-mechanics".into(),
                name: "Game mechanics".into(),
            }
        ]
    );
}

#[tokio::test]
#[ignore = "talks to modrinth.com"]
async fn resolves_sodium_for_fabric() {
    let game = minecraft();
    let e = env(Some("1.21.1"), "fabric");
    let resolved = Modrinth
        .resolve(&ctx(&game, Some(&e)), "sodium", None)
        .await
        .unwrap();
    assert_eq!(resolved.id, "AANobbMI");
    assert!(resolved.version.unwrap().contains("fabric"));
    let e = env(Some("1.21.1"), "forge");
    let err = Modrinth
        .resolve(&ctx(&game, Some(&e)), "sodium", None)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("with forge"), "{err}");
    let summary = Modrinth
        .summary(&ctx(&game, None), "sodium")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(summary.categories[0].name, "Client-side");
}

#[tokio::test]
#[ignore = "talks to modrinth.com"]
async fn leaves_out_fabric_api_a_neoforge_build_lists_by_mistake() {
    let game = minecraft();
    let e = env(Some("1.21.1"), "neoforge");
    // Dynamic Crosshair's NeoForge builds list Fabric API as required
    let resolved = Modrinth
        .resolve(
            &ctx(&game, Some(&e)),
            "ZcR9weSm",
            Some("9.11+1.21.1-neoforge"),
        )
        .await
        .unwrap();
    assert!(resolved.dependencies.iter().all(|d| d.id != "P7dR8mSH"));
    let fabric_api = resolved
        .soft_dependencies
        .iter()
        .find(|d| d.key.as_deref() == Some("modrinth:P7dR8mSH"))
        .expect("listed with its soft dependencies");
    assert_eq!(fabric_api.note.as_ref().unwrap().id, OTHER_LOADER);
    // and Fabric builds keep it
    let e = env(Some("1.21.1"), "fabric");
    let resolved = Modrinth
        .resolve(
            &ctx(&game, Some(&e)),
            "ZcR9weSm",
            Some("9.11+1.21.1-fabric"),
        )
        .await
        .unwrap();
    assert!(resolved.dependencies.iter().any(|d| d.id == "P7dR8mSH"));
}

#[test]
fn searches_only_the_project_types_of_the_kinds_asked_for() {
    let types = || {
        vec![
            "mod".to_owned(),
            "resourcepack".to_owned(),
            "shader".to_owned(),
        ]
    };
    let query = |kinds: &[&str]| SearchQuery {
        kinds: kinds.iter().map(|k| k.to_string()).collect(),
        ..Default::default()
    };
    assert_eq!(search_types(types(), &query(&[])), types());
    assert_eq!(search_types(types(), &query(&["shader"])), ["shader"]);
    // kinds Modrinth doesn't have leave nothing to search
    assert!(search_types(types(), &query(&["instance"])).is_empty());
}

#[test]
fn modpack_versions_say_what_they_are_for() {
    let mut beta = version("6.0.0-beta.1", "beta");
    beta.game_versions = vec!["1.21.2".to_owned()];
    beta.loaders = vec!["neoforge".to_owned()];
    let mut release = version("5.9.0", "release");
    release.game_versions = vec!["1.21.1".to_owned()];
    release.loaders = vec!["fabric".to_owned()];
    let mut empty = version("5.8.0", "release");
    empty.files.clear();
    let pack = to_pack("Pack".to_owned(), vec![beta, release, empty]);
    assert_eq!(pack.default.as_deref(), Some("5.9.0"));
    let numbers: Vec<&str> = pack.versions.iter().map(|v| v.number.as_str()).collect();
    // ones with no file can't be imported
    assert_eq!(numbers, ["6.0.0-beta.1", "5.9.0"]);
    assert_eq!(pack.versions[0].channel, Channel::Beta);
    assert_eq!(pack.versions[0].game_versions, ["1.21.2"]);
    assert_eq!(pack.versions[0].loaders, ["NeoForge"]);
    assert_eq!(pack.versions[1].loaders, ["Fabric"]);
    assert_eq!(
        pack.versions[1].published.as_deref(),
        Some("2026-08-28T20:55:02.424329Z")
    );
    assert!(matches!(
        &pack.versions[1].artifact,
        ArtifactLocation::Url { url } if url.starts_with("https://")
    ));
}

#[test]
fn files_are_identified_only_as_a_versions_main_file() {
    let mut version: Version = serde_json::from_str(VERSION).unwrap();
    version.files[0].hashes.sha1 = Some("aaa".to_owned());
    version.files[1].hashes.sha1 = Some("bbb".to_owned());
    let found = identified(version.clone(), "bbb").unwrap();
    assert_eq!(
        found.spec,
        ModSpec {
            source: ID.to_owned(),
            id: "AANobbMI".to_owned(),
            version: Some("mc1.21.1-0.8.13-fabric".to_owned()),
        }
    );
    assert_eq!(
        found.artifact,
        ArtifactLocation::Url {
            url: version.files[1].url.clone()
        }
    );
    // its sources jar isn't what resolving it downloads
    assert_eq!(identified(version, "aaa"), None);
}

#[test]
fn tells_which_envs_a_project_fits_without_asking_for_each() {
    let game = minecraft();
    let config = config(&ctx(&game, None)).unwrap();
    let project: Project = serde_json::from_str(PROJECT).unwrap();
    let mut old = version("0.5", "release");
    old.game_versions = vec!["1.20.1".into()];
    old.loaders = vec!["Fabric".into()];
    let mut new = version("0.6", "release");
    new.game_versions = vec!["1.21.1".into()];
    new.loaders = vec!["neoforge".into()];
    let support = Support::of(&[old, new]);
    let fits = |version: Option<&str>, loader: &str| {
        let e = env(version, loader);
        Filter::for_env(&game, &config, Some(&project.loaders), Some(&e)).admits(&support)
    };
    assert!(fits(Some("1.20.1"), "fabric"));
    // quilt runs fabric's files
    assert!(fits(Some("1.20.1"), "quilt"));
    assert!(!fits(Some("1.20.1"), "neoforge"));
    assert!(fits(Some("1.21.1"), "neoforge"));
    assert!(!fits(Some("1.21.1"), "fabric"));
    assert!(!fits(Some("1.19"), "fabric"));
    // with no version known, any version will do
    assert!(fits(None, "fabric"));
    assert!(!fits(None, "forge"));
    // a resource pack runs on no loader, so any loader's fine
    let mut pack = project.clone();
    pack.loaders = vec!["minecraft".into()];
    let e = env(Some("1.20.1"), "forge");
    assert!(Filter::for_env(&game, &config, Some(&pack.loaders), Some(&e)).admits(&support));
    // nothing fits a project with no versions
    assert!(!Filter::default().admits(&Support::of(&[])));
}
