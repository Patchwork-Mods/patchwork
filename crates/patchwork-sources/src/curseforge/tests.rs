use std::collections::BTreeMap;

use patchwork_core::environment::GameEnv;

use super::*;

fn minecraft() -> GameDef {
    toml::from_str(
        r#"
        schema = 1
        id = "minecraft"
        name = "Minecraft"

        [sources.curseforge]
        game = 432
        site = "minecraft"
        classes = { mod = 6, resourcepack = 12, shader = 6552 }
        loaders.quilt = ["quilt", "fabric"]

        [env.version]
        name = "Minecraft version"

        [env.loader]
        name = "Mod loader"
        choices = ["fabric", "quilt", "forge", "neoforge", "vanilla"]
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

fn ctx<'a>(
    game: &'a GameDef,
    env: Option<&'a GameEnv>,
    settings: Option<&'a toml::Table>,
) -> SourceContext<'a> {
    SourceContext {
        game,
        config: game.sources.get(ID),
        settings,
        env,
        links: patchwork_core::links::Links::none(),
    }
}

fn game_config(game: &GameDef) -> Config {
    config(&ctx(game, None, None)).unwrap()
}

// trimmed from what /v1/mods/238222 returns
const MOD: &str = r#"{
    "id": 238222,
    "gameId": 432,
    "name": "Just Enough Items (JEI)",
    "slug": "jei",
    "links": { "websiteUrl": "https://www.curseforge.com/minecraft/mc-mods/jei" },
    "summary": "View Items and Recipes",
    "downloadCount": 412345678,
    "thumbsUpCount": 3021,
    "classId": 6,
    "categories": [
        { "id": 421, "name": "API and Library", "isClass": false },
        { "id": 6, "name": "Mods", "isClass": true }
    ],
    "authors": [{ "name": "mezz", "url": "https://www.curseforge.com/members/mezz" }],
    "logo": { "thumbnailUrl": "https://media.forgecdn.net/avatars/thumbnails/29/69/64/64/jei.png" },
    "dateModified": "2026-11-02T10:11:12.13Z",
    "latestFilesIndexes": [
        { "gameVersion": "1.21.1", "fileId": 3, "modLoader": 6 },
        { "gameVersion": "1.21.1", "fileId": 2, "modLoader": 4 },
        { "gameVersion": "1.20.1", "fileId": 1, "modLoader": 1 }
    ]
}"#;

fn jei() -> Mod {
    serde_json::from_str(MOD).unwrap()
}

/// A file of JEI's, for `versions` (game versions and loaders, as
/// CurseForge lists them together).
fn file(id: u64, name: &str, date: &str, release_type: u8, versions: &[&str]) -> File {
    serde_json::from_value(serde_json::json!({
        "id": id,
        "modId": 238222,
        "isAvailable": true,
        "displayName": name,
        "fileName": format!("{}.jar", name.replace(' ', "-")),
        "releaseType": release_type,
        "fileDate": date,
        "downloadUrl": format!("https://edge.forgecdn.net/files/{id}/x.jar"),
        "gameVersions": versions,
        "dependencies": [],
    }))
    .unwrap()
}

#[test]
fn reads_the_game_definition() {
    let game: GameDef = toml::from_str(
        &std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../registry/games/minecraft.toml"
        ))
        .unwrap(),
    )
    .unwrap();
    let config = game_config(&game);
    assert_eq!(config.game, 432);
    assert_eq!(config.search_class(&[]), Some(6));
    assert_eq!(config.search_class(&["shader".to_owned()]), Some(6552));
    assert_eq!(config.search_class(&["datapack".to_owned()]), None);
    assert_eq!(config.kind_of(Some(12)).as_deref(), Some("resourcepack"));
    assert_eq!(config.accepts("quilt"), ["quilt", "fabric"]);
}

#[test]
fn files_suit_the_profiles_version_and_loader() {
    let game = minecraft();
    let config = game_config(&game);
    let fabric = file(
        1,
        "JEI 1",
        "2026-01-01T00:00:00Z",
        1,
        &["1.21.1", "Fabric", "Client"],
    );
    let forge = file(2, "JEI 2", "2026-01-01T00:00:00Z", 1, &["1.21.1", "Forge"]);
    let pack = file(3, "Faithful", "2026-01-01T00:00:00Z", 1, &["1.21.1"]);
    let old = file(4, "JEI 0", "2020-01-01T00:00:00Z", 1, &["1.16.5", "Fabric"]);
    let on = |version, loader| {
        let env = env(version, loader);
        let filter = Filter::for_env(&config, Some(&env));
        [&fabric, &forge, &pack, &old]
            .iter()
            .filter(|f| filter.suits(&game, f))
            .map(|f| f.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(on(Some("1.21.1"), "fabric"), [1, 3]);
    // Quilt runs Fabric's files
    assert_eq!(on(Some("1.21.1"), "quilt"), [1, 3]);
    assert_eq!(on(Some("1.21.1"), "forge"), [2, 3]);
    // without a loader, only what names none
    assert_eq!(on(Some("1.21.1"), "vanilla"), [3]);
    assert_eq!(on(None, "fabric"), [1, 3, 4]);
}

#[test]
fn fits_go_by_the_newest_files() {
    let game = minecraft();
    let config = game_config(&game);
    let indexes = jei().latest_files_indexes;
    let admits =
        |version, loader| Filter::for_env(&config, Some(&env(version, loader))).admits(&indexes);
    assert!(admits(Some("1.21.1"), "fabric"));
    assert!(admits(Some("1.21.1"), "quilt"));
    assert!(admits(Some("1.21.1"), "neoforge"));
    assert!(!admits(Some("1.21.1"), "forge"));
    assert!(admits(Some("1.20.1"), "forge"));
    assert!(!admits(Some("1.19.2"), "fabric"));
    assert!(!admits(Some("1.21.1"), "vanilla"));
    // a file that names no loader suits any
    let pack = [FileIndex {
        game_version: "1.21.1".to_owned(),
        mod_loader: None,
    }];
    assert!(Filter::for_env(&config, Some(&env(Some("1.21.1"), "vanilla"))).admits(&pack));
}

#[test]
fn picks_the_newest_release_or_the_named_file() {
    let mut files = vec![
        file(10, "JEI 1.0", "2026-01-01T00:00:00Z", 1, &["1.21.1"]),
        file(12, "JEI 1.2 beta", "2026-03-01T00:00:00.5Z", 2, &["1.21.1"]),
        file(11, "JEI 1.1", "2026-02-01T00:00:00Z", 1, &["1.21.1"]),
    ];
    newest_first(&mut files);
    let ids: Vec<u64> = files.iter().map(|f| f.id).collect();
    assert_eq!(ids, [12, 11, 10]);
    assert_eq!(pick(files.clone(), None).unwrap().id, 11);
    assert_eq!(pick(files.clone(), Some("JEI 1.0")).unwrap().id, 10);
    assert_eq!(pick(files.clone(), Some("JEI-1.0.jar")).unwrap().id, 10);
    assert_eq!(pick(files.clone(), Some("12")).unwrap().id, 12);
    assert!(pick(files.clone(), Some("JEI 9")).is_none());
    let versions = to_versions(files);
    assert_eq!(versions.default.as_deref(), Some("JEI 1.1"));
}

#[test]
fn resolves_a_file_with_its_dependencies() {
    let game = minecraft();
    let config = game_config(&game);
    let mut chosen = file(
        5,
        "JEI 19.21",
        "2026-01-01T00:00:00Z",
        1,
        &["1.21.1", "Fabric", "Quilt"],
    );
    chosen.dependencies = serde_json::from_str(
        r#"[
            { "modId": 306612, "relationType": 3 },
            { "modId": 1, "relationType": 2 },
            { "modId": 2, "relationType": 5 },
            { "modId": 3, "relationType": 1 }
        ]"#,
    )
    .unwrap();
    let resolved = to_resolved(&game, &config, &jei(), chosen.clone());
    assert_eq!(resolved.id, "238222");
    assert_eq!(resolved.name, "jei");
    assert_eq!(resolved.version.as_deref(), Some("JEI 19.21"));
    assert_eq!(resolved.kind.as_deref(), Some("mod"));
    assert_eq!(resolved.format, ArtifactFormat::File);
    assert_eq!(
        resolved.artifact,
        ArtifactLocation::Url {
            url: "https://edge.forgecdn.net/files/5/x.jar".to_owned()
        }
    );
    let ids = |deps: &[Dependency]| deps.iter().map(|d| d.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&resolved.dependencies), ["306612"]);
    assert_eq!(ids(&resolved.incompatible), ["2"]);
    assert_eq!(resolved.soft_dependencies.len(), 1);
    assert_eq!(
        resolved.soft_dependencies[0].key.as_deref(),
        Some("curseforge:1")
    );
    assert_eq!(
        resolved.env,
        EnvSupport::default().with(LOADER, ["fabric", "quilt"])
    );
    assert_eq!(
        resolved.game_versions.unwrap().matches("1.21.1"),
        Some(true)
    );

    // a file its author won't let apps download comes from its page
    chosen.download_url = None;
    let resolved = to_resolved(&game, &config, &jei(), chosen);
    assert_eq!(
        resolved.artifact,
        ArtifactLocation::Source {
            file: "5".to_owned(),
            name: "JEI-19.21.jar".to_owned()
        }
    );
}

#[test]
fn leaves_out_dependencies_for_other_loaders() {
    let game = minecraft();
    let config = game_config(&game);
    let filter = Filter::for_env(&config, Some(&env(Some("1.21.1"), "neoforge")));
    let mut fabric_api = jei();
    fabric_api.id = 306612;
    fabric_api.latest_files_indexes =
        serde_json::from_str(r#"[{ "gameVersion": "1.21.1", "fileId": 9, "modLoader": 4 }]"#)
            .unwrap();
    let both = jei();
    let mut no_loader = jei();
    no_loader.id = 7;
    no_loader.latest_files_indexes.clear();
    let deps = [fabric_api, both, no_loader];
    let neoforge = ["neoforge".to_owned()];
    assert_eq!(for_other_loaders(&filter, &neoforge, &deps), ["306612"]);
    // a file that doesn't run here (pinned) keeps what it says
    assert!(for_other_loaders(&filter, &["fabric".to_owned()], &deps).is_empty());
}

#[test]
fn summaries() {
    let summary = to_summary(jei());
    assert_eq!(summary.id, "238222");
    assert_eq!(summary.name, "Just Enough Items (JEI)");
    assert_eq!(
        summary.url.as_deref(),
        Some("https://www.curseforge.com/minecraft/mc-mods/jei")
    );
    assert_eq!(summary.author.as_deref(), Some("mezz"));
    assert_eq!(summary.downloads, Some(412345678));
    assert_eq!(summary.rating, Some(3021));
    assert!(summary.updated.is_some());
    // classes aren't categories
    let categories: Vec<&str> = summary.categories.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(categories, ["421"]);
}

#[test]
fn search_parameters() {
    let game = minecraft();
    let config = game_config(&game);
    let quilt = env(Some("1.21.1"), "quilt");
    let filter = Filter::for_env(&config, Some(&quilt));
    let query = SearchQuery {
        text: Some(" sodium ".to_owned()),
        categories: vec!["421".to_owned()],
        page: 2,
        ..Default::default()
    };
    let params = search_params(&config, 6, &filter, &query, "relevance");
    let get = |name: &str| {
        params
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v.as_str())
    };
    assert_eq!(get("gameId"), Some("432"));
    assert_eq!(get("classId"), Some("6"));
    assert_eq!(get("sortField"), Some("13"));
    assert_eq!(get("sortOrder"), Some("desc"));
    assert_eq!(get("index"), Some("40"));
    assert_eq!(get("searchFilter"), Some("sodium"));
    assert_eq!(get("gameVersion"), Some("1.21.1"));
    assert_eq!(get("modLoaderTypes"), Some("[5,4]"));
    assert_eq!(get("categoryIds"), Some("[421]"));

    // resource packs don't run on a loader
    let params = search_params(&config, 12, &filter, &query, "name");
    assert!(!params.iter().any(|(n, _)| n.starts_with("modLoader")));
    assert!(params.contains(&("sortOrder", "asc".to_owned())));
    let fabric = Filter::for_env(&config, Some(&env(Some("1.21.1"), "fabric")));
    let params = search_params(&config, 6, &fabric, &query, "popularity");
    assert!(params.contains(&("modLoaderType", "4".to_owned())));
    assert!(params.contains(&("sortField", "2".to_owned())));
}

#[test]
fn every_sort_has_a_field() {
    for sort in sorts() {
        assert!(SORTS.iter().any(|(id, _, _)| *id == sort.id), "{}", sort.id);
    }
}

#[test]
fn reads_links() {
    let parse = |url: &str| parse_mod_url(url);
    assert_eq!(
        parse("https://www.curseforge.com/minecraft/mc-mods/jei"),
        Some((Some("minecraft".to_owned()), "jei".to_owned(), None))
    );
    assert_eq!(
        parse("https://www.curseforge.com/minecraft/mc-mods/jei/files/4593548"),
        Some((
            Some("minecraft".to_owned()),
            "jei".to_owned(),
            Some("4593548".to_owned())
        ))
    );
    assert_eq!(
        parse("https://www.curseforge.com/minecraft/texture-packs/faithful-32x/download/123"),
        Some((
            Some("minecraft".to_owned()),
            "faithful-32x".to_owned(),
            Some("123".to_owned())
        ))
    );
    assert_eq!(
        parse("https://www.curseforge.com/minecraft/mc-mods/jei/files/all?page=2"),
        Some((Some("minecraft".to_owned()), "jei".to_owned(), None))
    );
    assert_eq!(
        parse("https://www.curseforge.com/projects/238222"),
        Some((None, "238222".to_owned(), None))
    );
    assert_eq!(
        parse("https://www.curseforge.com/members/mezz/projects"),
        None
    );
    assert_eq!(parse("https://modrinth.com/mod/sodium"), None);

    let game = minecraft();
    let spec = CurseForge
        .parse_url(
            &ctx(&game, None, None),
            "https://www.curseforge.com/minecraft/mc-mods/jei/files/4593548",
        )
        .unwrap()
        .unwrap();
    assert_eq!(spec.id, "jei");
    assert_eq!(spec.version.as_deref(), Some("4593548"));
    assert!(
        CurseForge
            .parse_url(
                &ctx(&game, None, None),
                "https://www.curseforge.com/sims4/create-a-sim/some-hair"
            )
            .is_err()
    );
    assert_eq!(
        CurseForge
            .mod_url(&ctx(&game, None, None), "238222", Some("JEI 1"))
            .as_deref(),
        Some("https://www.curseforge.com/projects/238222")
    );
}

#[test]
fn fingerprints_are_murmur2_without_whitespace() {
    // from a port of MurmurHash2's C, seed 1
    assert_eq!(fingerprint(b""), 1540447798);
    assert_eq!(fingerprint(b"a"), 626045324);
    assert_eq!(fingerprint(b"ab"), 1692487918);
    assert_eq!(fingerprint(b"abc"), 1621425345);
    assert_eq!(fingerprint(b"abcd"), 3376380438);
    assert_eq!(fingerprint(b"The quick brown fox"), 2287222251);
    assert_eq!(fingerprint(b"a b\tc\r\nd"), fingerprint(b"abcd"));
}

#[tokio::test]
async fn asks_for_a_key() {
    let game = minecraft();
    let picked = env(Some("1.21.1"), "fabric");
    let err = CurseForge
        .resolve(&ctx(&game, Some(&picked), None), "jei", None)
        .await
        .unwrap_err();
    let blocker = err.blocker().expect("a blocker");
    assert!(matches!(
        blocker.fixes.first(),
        Some(patchwork_core::fix::Fix::SourceSettings { source, .. }) if source == ID
    ));
    // what only helps along doesn't fail for want of one
    let c = ctx(&game, Some(&picked), None);
    assert_eq!(
        CurseForge
            .fits(&c, "jei", std::slice::from_ref(&picked))
            .await
            .unwrap(),
        None
    );
    assert!(CurseForge.search_categories(&c).await.unwrap().is_empty());
    let blank: toml::Table = toml::from_str("api_key = ' '").unwrap();
    assert!(api_key(Some(&blank)).is_none());
    // so searches leave it out until there's one
    assert!(!CurseForge.ready(None));
    assert!(!CurseForge.ready(Some(&blank)));
    let key: toml::Table = toml::from_str("api_key = 'abc'").unwrap();
    assert!(CurseForge.ready(Some(&key)));
}

#[test]
fn changelogs_become_markdown() {
    let notes = html::to_markdown(
        "<p>Fixes:</p>\n<ul>\n<li>A <strong>crash</strong> &amp; a leak</li>\n\
         <li>See <a href=\"https://github.com/mezz/JustEnoughItems/issues/1\">#1</a></li>\n</ul>\
         <h2>Other</h2><p>Line one<br>Line two</p><a href=\"javascript:x\">bad</a>",
    );
    assert_eq!(
        notes,
        "Fixes:\n\n- A **crash** & a leak\n- See [#1](https://github.com/mezz/JustEnoughItems/issues/1)\n\n\
         ### Other\n\nLine one\nLine two\n\nbad"
    );
    assert_eq!(html::to_markdown("plain text"), "plain text");
    assert_eq!(
        html::to_markdown("<ol><li>one</li><li>two</li></ol>"),
        "1. one\n2. two"
    );
}
