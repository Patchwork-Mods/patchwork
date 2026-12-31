use super::*;

use patchwork_core::game::GameDef;

/// Cut down from `getModByIdOrReference(modIdOrReference: "SmartCamera")`,
/// with versions added: a beta newer than the newest release, a release
/// for a newer build than the tests' game, and one with no Windows file.
const SMART_CAMERA: &str = r#"{"data": {"getModByIdOrReference": {
  "name": "Smart! Camera",
  "mod_reference": "SmartCamera",
  "short_description": "Companion mod for Smart! Foundations.",
  "logo": "https://storage.ficsit.app/file/smr-prod-s3/images/mods/AZ2yyTfa4EguF5/logo.webp",
  "downloads": 10356,
  "updated_at": "2026-12-31T14:43:06Z",
  "last_version_date": "2026-10-23T02:33:50Z",
  "tags": [{"id": "D4WDam3yxgxMsr", "name": "vanilla-friendly"}],
  "authors": [
    {"role": "editor", "user": {"username": "Helper"}},
    {"role": "creator", "user": {"username": "Finalomega"}}
  ],
  "versions": [
    {
      "id": "new", "version": "2.1.0", "game_version": ">=600000",
      "stability": "release", "changelog": "Needs the newest build.",
      "created_at": "2026-12-01T00:00:00Z",
      "targets": [{"targetName": "Windows", "link": "/v1/version/new/Windows/download", "size": 1}],
      "dependencies": [{"mod_reference": "SML", "condition": "^3.13.0", "optional": false}]
    },
    {
      "id": "beta", "version": "2.0.1-beta.1", "game_version": ">=491125",
      "stability": "beta", "changelog": "",
      "created_at": "2026-11-01T00:00:00Z",
      "targets": [{"targetName": "Windows", "link": "/v1/version/beta/Windows/download"}],
      "dependencies": [{"mod_reference": "SML", "condition": "^3.12.0", "optional": false}]
    },
    {
      "id": "23cun6qrc2ETqG", "version": "2.0.0", "game_version": ">=491125",
      "stability": "release", "changelog": "Standalone.\n\n## Added\n\n- Edit mode",
      "created_at": "2026-10-23T02:32:15Z",
      "targets": [
        {"targetName": "LinuxServer", "link": "/v1/version/23cun6qrc2ETqG/LinuxServer/download", "size": 3399645, "hash": "7dbb"},
        {"targetName": "Windows", "link": "/v1/version/23cun6qrc2ETqG/Windows/download", "size": 31029895, "hash": "04af"},
        {"targetName": "WindowsServer", "link": "/v1/version/23cun6qrc2ETqG/WindowsServer/download", "size": 16346393, "hash": "a08e"}
      ],
      "dependencies": [
        {"mod_reference": "SML", "condition": "^3.12.0", "optional": false},
        {"mod_reference": "SmartFoundations", "condition": ">=35.0.0", "optional": true}
      ]
    },
    {
      "id": "server", "version": "1.9.0", "game_version": ">=491125",
      "stability": "release", "changelog": "Servers only.",
      "created_at": "2026-09-01T00:00:00Z",
      "targets": [{"targetName": "LinuxServer", "link": "/v1/version/server/LinuxServer/download"}],
      "dependencies": []
    }
  ]
}}}"#;

/// What the API sends for a mod that isn't there.
const NOT_FOUND: &str = r#"{"errors": [{"message": "ent: mod not found",
  "path": ["getModByIdOrReference"]}], "data": {"getModByIdOrReference": null}}"#;

/// Cut down from `getMods(filter: {search: "smart", order_by: search})`.
const SEARCH: &str = r#"{"data": {"getMods": {"count": 337, "mods": [
  {"name": "Smart!", "mod_reference": "SmartFoundations", "downloads": 900000,
   "tags": [{"id": "t1", "name": "building"}], "authors": []},
  {"name": "Smart Trains", "mod_reference": "SmartTrains",
   "tags": [{"id": "t2", "name": "trains"}], "authors": []}
]}}}"#;

fn smart_camera() -> ModPage {
    parse_response::<ModData>(SMART_CAMERA)
        .unwrap()
        .found
        .unwrap()
}

fn game() -> GameDef {
    toml::from_str(
        r#"
        schema = 1
        id = "satisfactory"
        name = "Satisfactory"
        [deployer]
        kind = "rules"
        "#,
    )
    .unwrap()
}

#[test]
fn a_missing_mod_is_none_not_an_error() {
    assert!(
        parse_response::<ModData>(NOT_FOUND)
            .unwrap()
            .found
            .is_none()
    );
    let err = parse_response::<ModData>(r#"{"errors": [{"message": "boom"}], "data": null}"#)
        .unwrap_err()
        .to_string();
    assert!(err.contains("boom"), "{err}");
}

#[test]
fn picks_the_newest_release_for_the_build() {
    let page = smart_camera();
    let pick = |build, target| {
        pick(&page, None, target, build, "Satisfactory")
            .map(|v| v.version.as_str())
            .map_err(|e| e.to_string())
    };
    // 2.1.0 needs a newer build; the beta is newer than 2.0.0, but a
    // release comes first
    assert_eq!(pick(Some("520140"), "Windows"), Ok("2.0.0"));
    assert_eq!(pick(Some("600000"), "Windows"), Ok("2.1.0"));
    // an unknown build rules nothing out
    assert_eq!(pick(None, "Windows"), Ok("2.1.0"));
    // only versions with a file for the target
    assert_eq!(pick(Some("520140"), "LinuxServer"), Ok("2.0.0"));
    let err = pick(Some("400000"), "LinuxServer").unwrap_err();
    assert!(err.contains("build 400000"), "{err}");
    let err = pick(Some("400000"), "Windows").unwrap_err();
    assert!(
        err.contains("Smart! Camera has no version for Satisfactory build 400000"),
        "{err}"
    );
    assert!(err.contains(">=600000"), "{err}");
    let err = pick(None, "Mac").unwrap_err();
    assert!(err.contains("no file for Mac"), "{err}");
}

#[test]
fn falls_back_to_a_beta_when_no_release_fits() {
    let mut page = smart_camera();
    page.versions
        .retain(|v| v.version != "2.0.0" && v.version != "1.9.0");
    let picked = pick(&page, None, "Windows", Some("520140"), "Satisfactory").unwrap();
    assert_eq!(picked.version, "2.0.1-beta.1");
}

#[test]
fn a_pinned_version_needs_a_file_for_the_target() {
    let page = smart_camera();
    let picked = pick(&page, Some("2.1.0"), "Windows", Some("520140"), "S").unwrap();
    assert_eq!(picked.version, "2.1.0");
    let err = pick(&page, Some("1.9.0"), "Windows", None, "S")
        .unwrap_err()
        .to_string();
    assert!(err.contains("1.9.0 has no file for Windows"), "{err}");
    let err = pick(&page, Some("9.9.9"), "Windows", None, "S")
        .unwrap_err()
        .to_string();
    assert!(err.contains("no version 9.9.9"), "{err}");
}

#[test]
fn resolves_to_the_targets_file_with_dependencies() {
    let page = smart_camera();
    let version = page.versions.iter().find(|v| v.version == "2.0.0").unwrap();
    let resolved = to_resolved(&page, version, "Windows").unwrap();
    assert_eq!(resolved.id, "SmartCamera");
    assert_eq!(resolved.name, "Smart! Camera");
    assert_eq!(
        resolved.artifact,
        ArtifactLocation::Url {
            url: "https://api.ficsit.app/v1/version/23cun6qrc2ETqG/Windows/download".to_owned()
        }
    );
    assert_eq!(resolved.size, Some(31029895));
    assert_eq!(
        resolved.dependencies,
        vec![Dependency {
            source: "ficsit".to_owned(),
            id: "SML".to_owned(),
            req: patchwork_core::source::VersionReq::AtLeast("3.12.0".to_owned()),
        }]
    );
    let soft = &resolved.soft_dependencies;
    assert_eq!(soft.len(), 1);
    assert_eq!(soft[0].key.as_deref(), Some("ficsit:SmartFoundations"));
    assert_eq!(soft[0].need, Need::Optional);
    assert_eq!(
        resolved.game_versions.unwrap().matches("520140"),
        Some(true)
    );

    let server = to_resolved(&page, version, "WindowsServer").unwrap();
    assert_eq!(server.size, Some(16346393));
}

#[test]
fn versions_have_channels_and_the_picks_default() {
    let page = smart_camera();
    let versions = to_versions(&page, "Windows", Some("520140"), "Satisfactory");
    let numbers: Vec<&str> = versions.numbers_newest_first().collect();
    // 1.9.0 has no Windows file, and 2.1.0 is for a newer build
    assert_eq!(numbers, ["2.0.1-beta.1", "2.0.0"]);
    assert_eq!(versions.default.as_deref(), Some("2.0.0"));
    assert_eq!(versions.get("2.0.1-beta.1").unwrap().channel, Channel::Beta);
    // a profile on the beta channel gets the beta, which is newer
    assert_eq!(versions.pick(Channel::Beta), Some("2.0.1-beta.1"));
    assert_eq!(versions.pick(Channel::Release), Some("2.0.0"));
    // with the build unknown, there's nothing to leave out
    let all = to_versions(&page, "Windows", None, "Satisfactory");
    assert_eq!(all.numbers_newest_first().count(), 3);
    assert_eq!(all.default.as_deref(), Some("2.1.0"));
}

#[test]
fn summaries_name_the_creator_first() {
    let page = smart_camera();
    let summary = to_summary(&page.info, page.versions.first());
    assert_eq!(summary.author.as_deref(), Some("Finalomega, Helper"));
    assert_eq!(
        summary.url.as_deref(),
        Some("https://ficsit.app/mod/SmartCamera")
    );
    assert_eq!(summary.downloads, Some(10356));
    assert_eq!(summary.categories[0].name, "vanilla-friendly");
    assert_eq!(summary.latest_version.as_deref(), Some("2.1.0"));
}

#[test]
fn search_filters() {
    let query = |text: Option<&str>, sort: Option<&str>| SearchQuery {
        text: text.map(str::to_owned),
        sort: sort.map(str::to_owned),
        categories: vec!["t1".to_owned()],
        excluded_categories: Vec::new(),
        kinds: Vec::new(),
        page: 2,
    };
    let (filter, sort) = search_filter(&query(Some(" smart "), None));
    assert_eq!(sort, "relevance");
    assert_eq!(
        filter,
        json!({"limit": 50, "offset": 100, "order_by": "search", "order": "desc",
               "search": "smart", "tagIDs": ["t1"]})
    );
    // relevance means nothing without text
    let (filter, sort) = search_filter(&query(None, Some("relevance")));
    assert_eq!(
        (sort, &filter["order_by"]),
        ("popular", &json!("popularity"))
    );
    assert!(filter.get("search").is_none());
    let (filter, sort) = search_filter(&query(None, Some("name")));
    assert_eq!((sort, &filter["order"]), ("name", &json!("asc")));
}

#[test]
fn search_pages_leave_out_excluded_tags() {
    let data = parse_response::<ModsData>(SEARCH).unwrap();
    let mut query = SearchQuery {
        text: Some("smart".to_owned()),
        sort: None,
        categories: Vec::new(),
        excluded_categories: vec!["t2".to_owned()],
        kinds: Vec::new(),
        page: 0,
    };
    let page = to_search_page(&data.mods, &query, "relevance");
    let ids: Vec<&str> = page.items.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["SmartFoundations"]);
    assert_eq!(page.total, Some(337));
    assert!(page.has_more);
    query.page = 7;
    assert!(!to_search_page(&data.mods, &query, "relevance").has_more);
}

#[test]
fn targets_come_from_the_env_then_the_game() {
    let game = game();
    let table: toml::Table = toml::from_str(r#"target = "WindowsServer""#).unwrap();
    let env = GameEnv {
        axes: [(TARGET_AXIS.to_owned(), "LinuxServer".to_owned())].into(),
        ..Default::default()
    };
    let ctx = |config, env| SourceContext {
        game: &game,
        config,
        settings: None,
        env,
        links: patchwork_core::links::Links::none(),
    };
    assert_eq!(target(&ctx(None, None)), "Windows");
    assert_eq!(target(&ctx(Some(&table), None)), "WindowsServer");
    assert_eq!(target(&ctx(Some(&table), Some(&env))), "LinuxServer");
}

#[test]
fn parses_mod_links() {
    let game = game();
    let ctx = SourceContext {
        game: &game,
        config: None,
        settings: None,
        env: None,
        links: patchwork_core::links::Links::none(),
    };
    for (url, id) in [
        (
            "https://ficsit.app/mod/SmartFoundations",
            "SmartFoundations",
        ),
        (
            "https://www.ficsit.app/mod/5yGWmmB8KL2Zq8",
            "5yGWmmB8KL2Zq8",
        ),
        ("https://ficsit.app/mod/SML/versions?x=1", "SML"),
    ] {
        let spec = Ficsit.parse_url(&ctx, url).unwrap().unwrap();
        assert_eq!((spec.source.as_str(), spec.id.as_str()), (ID, id), "{url}");
    }
    for other in [
        "https://ficsit.app/",
        "https://ficsit.app/mods",
        "https://example.com/mod/SML",
    ] {
        assert_eq!(Ficsit.parse_url(&ctx, other).unwrap(), None, "{other}");
    }
    assert_eq!(
        Ficsit.mod_url(&ctx, "SML", None).as_deref(),
        Some("https://ficsit.app/mod/SML")
    );
}
