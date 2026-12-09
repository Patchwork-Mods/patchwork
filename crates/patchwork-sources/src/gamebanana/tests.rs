use patchwork_core::game::GameDef;

use super::*;

fn game() -> GameDef {
    toml::from_str(
        r#"
        schema = 1
        id = "celeste"
        name = "Celeste"

        [sources.gamebanana]
        game = 6460
        catalog = "everest"
        unpack = false

        [deployer]
        kind = "rules"
        "#,
    )
    .unwrap()
}

fn ctx(game: &GameDef) -> SourceContext<'_> {
    SourceContext {
        game,
        config: game.sources.get(ID),
        settings: None,
        env: None,
        links: patchwork_core::links::Links::none(),
    }
}

// trimmed from GameBanana's answer for /Mod/424541/ProfilePage, with an
// empty `_aPreviewMedia` and `_aSuperCategory` the way PHP sends them
const PROFILE: &str = r#"{
    "_idRow": 424541,
    "_nStatus": "0",
    "_bIsPrivate": false,
    "_bIsTrashed": false,
    "_bIsWithheld": false,
    "_sName": "Strawberry Jam Collab",
    "_sVersion": "1.0",
    "_sDescription": "A huge collab",
    "_sProfileUrl": "https://gamebanana.com/mods/424541",
    "_aPreviewMedia": [],
    "_aSuperCategory": [],
    "_aCategory": {"_idRow": 6803, "_sName": "Collab/Contest", "_sProfileUrl": "https://gamebanana.com/mods/cats/6803"},
    "_aGame": {"_idRow": 6460, "_sName": "Celeste"},
    "_aSubmitter": {"_idRow": 2159992, "_sName": "Strawberry Jam Collab Team", "_sProfileUrl": "https://gamebanana.com/members/2159992"},
    "_nDownloadCount": 100000,
    "_nLikeCount": 300,
    "_tsDateUpdated": 1790101745,
    "_aRequirements": [["Everest", "https://everestapi.github.io"], ["Collab Utils 2", "https://gamebanana.com/gamefiles/12784"]],
    "_aFiles": [
        {"_idRow": 941090, "_sFile": "strawberryjamassets_v101.zip", "_nFilesize": 10, "_tsDateAdded": 1677301990, "_sDescription": "Hi-res assets", "_sAvState": "done", "_sAvResult": "clean"},
        {"_idRow": 1823799, "_sFile": "strawberryjammappack_v1013.zip", "_nFilesize": 20, "_tsDateAdded": 1790101711, "_sDescription": "Map Pack", "_sAvState": "done", "_sAvResult": "clean"},
        {"_idRow": 1060720, "_sFile": "strawberryjamaudioa_v104_66276.zip", "_tsDateAdded": 1695524389, "_sDescription": "Audio A"},
        {"_idRow": 1414214, "_sFile": "strawberryjammappack_v1012.zip", "_tsDateAdded": 1743704036, "_sDescription": "Old Pack"}
    ]
}"#;

#[test]
fn reads_profiles_with_empty_objects_as_arrays() {
    let p: Profile = serde_json::from_str(PROFILE).unwrap();
    assert_eq!(p.id, 424541);
    assert!(p.preview.is_none() || p.preview.as_ref().unwrap().images.is_empty());
    assert!(p.super_category.is_none() || p.super_category.as_ref().unwrap().name.is_empty());
    assert_eq!(p.category.as_ref().and_then(CategoryRef::id), Some(6803));
    assert_eq!(p.game.as_ref().unwrap().id, 6460);
    assert_eq!(p.files.len(), 4);
    assert_eq!(
        p.requirements[1][1],
        "https://gamebanana.com/gamefiles/12784"
    );
}

#[test]
fn trashed_mods_have_little_else() {
    let p: Profile = serde_json::from_str(
        r#"{"_idRow": 9807, "_nStatus": "3", "_bIsTrashed": true,
            "_aTrashInfo": {"_sReason": "Spam"}, "_bIsWithheld": false,
            "_sName": "Does this need improving"}"#,
    )
    .unwrap();
    assert!(p.trashed);
    assert!(p.files.is_empty());
}

#[test]
fn lines_leave_out_versions_and_suffixes() {
    for (name, want) in [
        ("maddiehelpinghand-b35f42c2.zip", "maddiehelpinghand*.zip"),
        ("maddiehelpinghand-b6c60853.zip", "maddiehelpinghand*.zip"),
        (
            "strawberryjamaudioa_v104_66276.zip",
            "strawberryjamaudioa_v*.zip",
        ),
        (
            "strawberryjamaudioc_v101_3f26b.zip",
            "strawberryjamaudioc_v*.zip",
        ),
        ("strawberryjamaudiob_v100.zip", "strawberryjamaudiob_v*.zip"),
        (
            "strawberryjammappack_v1013.zip",
            "strawberryjammappack_v*.zip",
        ),
        ("SomeMod-1.2.3.zip", "SomeMod-*.zip"),
        ("lunatichelper-111_eeddc.zip", "lunatichelper-*.zip"),
        ("pandorasbox_be3f8.zip", "pandorasbox*.zip"),
        // all letters, so not GameBanana's suffix
        ("skin_faded.zip", "skin_faded.zip"),
        ("plain.zip", "plain.zip"),
    ] {
        assert_eq!(line(name), want, "{name}");
    }
}

#[test]
fn versions_from_descriptions() {
    assert_eq!(described_version("v1.7.10"), Some("1.7.10"));
    assert_eq!(described_version("Version 1.40.12"), Some("1.40.12"));
    assert_eq!(described_version("1.2"), Some("1.2"));
    assert_eq!(described_version("v2"), Some("2"));
    assert_eq!(described_version("Map Pack"), None);
    assert_eq!(described_version("2"), None);
    assert_eq!(described_version("1.0 with extra maps"), None);
    assert_eq!(clean_version(Some("v1.0.3")).as_deref(), Some("1.0.3"));
    assert_eq!(
        clean_version(Some("version 2")).as_deref(),
        Some("version 2")
    );
    assert_eq!(clean_version(Some(" ")), None);
    assert_eq!(described_version(""), None);
}

#[test]
fn files_go_by_line_newest_first() {
    let p: Profile = serde_json::from_str(PROFILE).unwrap();
    let files = Files::new(p.files.clone());
    assert_eq!(
        files.distinct_lines(),
        [
            "strawberryjammappack_v*.zip",
            "strawberryjamaudioa_v*.zip",
            "strawberryjamassets_v*.zip",
        ]
    );
    let packs: Vec<u64> = files
        .in_line(Some("strawberryjammappack_v*.zip"))
        .map(|f| f.id)
        .collect();
    assert_eq!(packs, [1823799, 1414214]);
    // a pattern that matches more than its own line only picks its own
    let spring = Files::new(vec![
        File {
            id: 1,
            name: "springcollab2020.zip".into(),
            added: 1,
            ..File::default()
        },
        File {
            id: 2,
            name: "springcollab2020audio_135a4.zip".into(),
            added: 2,
            ..File::default()
        },
    ]);
    let picked: Vec<u64> = spring
        .in_line(Some("springcollab*.zip"))
        .map(|f| f.id)
        .collect();
    assert_eq!(picked, [1]);
    // without a line, the newest of them all
    assert_eq!(files.in_line(None).next().unwrap().id, 1823799);
    let audio = files
        .in_line(Some("strawberryjamaudioa_v*.zip"))
        .next()
        .unwrap();
    assert_eq!(
        files.canonical_id(p.id, audio),
        "424541/strawberryjamaudioa_v*.zip"
    );
    // one line: just the number
    let one = Files::new(vec![File {
        id: 1,
        name: "helper-b35f42c2.zip".into(),
        ..File::default()
    }]);
    assert_eq!(one.canonical_id(53687, &one.files[0]), "53687");
}

#[test]
fn version_numbers_prefer_the_catalog_then_the_file_then_updates() {
    let p: Profile = serde_json::from_str(PROFILE).unwrap();
    let files = Files::new(p.files.clone());
    let updates = [Update {
        version: Some("1.0.13".into()),
        files: vec![1823799],
        ..Update::default()
    }];
    let catalog = everest::from_yaml(UPDATES, GRAPH, SEARCH);
    let file = |id| files.files.iter().find(|f| f.id == id).unwrap();
    let without = Versioning {
        profile: &p,
        files: &files,
        updates: &updates,
        catalog: None,
    };
    assert_eq!(without.version(file(1823799)), "1.0.13");
    // several lines, so the mod's own version isn't any one file's
    assert_eq!(without.version(file(941090)), "941090");
    assert!(without.needs_updates(file(1823799)));
    let with = Versioning {
        catalog: Some(&catalog),
        ..without
    };
    assert_eq!(with.version(file(1823799)), "1.0.14");
    assert!(!with.needs_updates(file(1823799)));
}

#[test]
fn ids() {
    assert_eq!(
        ModId::parse("53687").unwrap(),
        ModId {
            number: 53687,
            line: None
        }
    );
    assert_eq!(
        ModId::parse("424541/strawberryjamaudioa_v*.zip").unwrap(),
        ModId {
            number: 424541,
            line: Some("strawberryjamaudioa_v*.zip")
        }
    );
    assert!(ModId::parse("helping-hand").is_err());
    assert_eq!(
        GameBanana.mod_id("424541/strawberryjamaudioa_v*.zip"),
        "424541"
    );
    assert_eq!(GameBanana.mod_id("53687"), "53687");
}

#[test]
fn links() {
    let game = game();
    let ctx = ctx(&game);
    let spec = GameBanana
        .parse_url(&ctx, "https://gamebanana.com/mods/53687?tab=files")
        .unwrap()
        .unwrap();
    assert_eq!(spec.id, "53687");
    assert_eq!(
        GameBanana
            .parse_url(&ctx, "https://gamebanana.com/tools/6449")
            .unwrap(),
        None
    );
    assert_eq!(
        GameBanana
            .parse_url(&ctx, "https://mod.io/g/x/m/y")
            .unwrap(),
        None
    );
    assert_eq!(
        GameBanana.mod_url(&ctx, "424541/strawberryjamaudioa_v*.zip", Some("1.0")),
        Some("https://gamebanana.com/mods/424541".to_owned())
    );
}

#[test]
fn virus_scans() {
    let mut file = File {
        av_state: Some("done".into()),
        av_result: Some("clean".into()),
        ..File::default()
    };
    assert_eq!(flagged(&file), None);
    file.av_result = Some("infected".into());
    assert_eq!(flagged(&file), Some("infected"));
    // not scanned yet
    file.av_state = Some("pending".into());
    assert_eq!(flagged(&file), None);
}

#[test]
fn listings_and_searches() {
    let found: Records<Listed> = serde_json::from_str(
        r#"{"_aMetadata": {"_nRecordCount": 151, "_nPerpage": 15, "_bIsComplete": false},
            "_aRecords": [{"_idRow": 53687, "_sModelName": "Mod", "_sName": "Maddie's Helping Hand",
              "_sProfileUrl": "https://gamebanana.com/mods/53687", "_sVersion": "1.40.12",
              "_aPreviewMedia": {"_aImages": [{"_sBaseUrl": "https://images.gamebanana.com/img/ss/mods", "_sFile": "a.jpg", "_sFile220": "220-90_a.jpg"}]},
              "_aRootCategory": {"_sName": "Helpers", "_sProfileUrl": "https://gamebanana.com/mods/cats/5081"},
              "_aSubmitter": {"_sName": "maddie480", "_sProfileUrl": "https://gamebanana.com/members/1"},
              "_nLikeCount": 50, "_tsDateUpdated": 1795184496}]}"#,
    )
    .unwrap();
    assert_eq!(found.metadata.count, Some(151));
    let summary = listed_summary(found.records[0].clone());
    assert_eq!(summary.id, "53687");
    assert_eq!(
        summary.icon_url.as_deref(),
        Some("https://images.gamebanana.com/img/ss/mods/220-90_a.jpg")
    );
    assert_eq!(summary.categories[0].id, "5081");
    assert_eq!(summary.latest_version.as_deref(), Some("1.40.12"));
    assert_eq!(search_order("name"), "best_match");
    assert_eq!(listing_sort("relevance"), "Generic_MostDownloaded");
}

// trimmed from the Everest update checker's files
const UPDATES: &str = r#"
StrawberryJam2021:
  Version: 1.0.14
  LastUpdate: 1790101711
  URL: https://gamebanana.com/mmdl/1823799
StrawberryJam2021AudioA:
  Version: 1.0.4
  URL: https://gamebanana.com/mmdl/1060720
MaxHelpingHand:
  Version: 1.40.12
  URL: https://gamebanana.com/mmdl/1897055
CollabUtils2:
  Version: 1.10.0
  URL: https://gamebanana.com/mmdl/1500000
MemorialHelper:
  Version: 1.0.0
  URL: https://gamebanana.com/mmdl/1400000
"#;

const GRAPH: &str = r#"
StrawberryJam2021:
  URL: https://gamebanana.com/mmdl/1823799
  Dependencies:
  - Name: Everest
    Version: 1.4000.0
  - Name: CollabUtils2
    Version: 1.9.0
  - Name: StrawberryJam2021AudioA
    Version: 1.0.0
  - Name: MemorialHelper
    Version: 1.0.0
  - Name: NotInTheCatalog
    Version: 1.0.0
  OptionalDependencies:
  - Name: MaxHelpingHand
    Version: 1.30.0
  - Name: CollabUtils2
    Version: 1.9.0
MaxHelpingHand:
  URL: https://gamebanana.com/mmdl/1897055
  Dependencies: []
"#;

// with the anchors and aliases the real file has
const SEARCH: &str = r#"
- AIWarnings: &id001 []
  Name: Strawberry Jam Collab
  PageURL: https://gamebanana.com/mods/424541
  ContentWarnings: *id001
  Files:
  - URL: https://gamebanana.com/mmdl/1823799
    Name: strawberryjammappack_v1013.zip
  - URL: https://gamebanana.com/mmdl/1060720
    Name: strawberryjamaudioa_v104_66276.zip
- AIWarnings: *id001
  PageURL: https://gamebanana.com/mods/53687
  Files:
  - URL: https://gamebanana.com/mmdl/1897055
    Name: maddiehelpinghand-b35f42c2.zip
  - URL: https://gamebanana.com/mmdl/1862173
    Name: maddiehelpinghand-b6c60853.zip
- PageURL: https://gamebanana.com/mods/53704
  Files:
  - URL: https://gamebanana.com/mmdl/1500000
    Name: collabutils2.zip
  - Description: ARCHIVED - 1.0.0 - v1.0.0
    URL: https://gamebanana.com/mmdl/1100000
    Name: collab-utils-old.zip
- PageURL: https://gamebanana.com/tools/6850
  Files:
  - URL: https://gamebanana.com/mmdl/1400000
    Name: memorialhelper.zip
"#;

#[test]
fn everest_catalog() {
    let catalog = everest::from_yaml(UPDATES, GRAPH, SEARCH);
    assert!(catalog.knows(1823799));
    assert!(!catalog.knows(1414214));
    assert_eq!(catalog.version_of(1897055), Some("1.40.12"));
    let (needed, optional) = catalog.needs(1823799);
    let names: Vec<&str> = needed.iter().map(|n| n.name.as_str()).collect();
    // not Everest itself
    assert_eq!(
        names,
        [
            "CollabUtils2",
            "StrawberryJam2021AudioA",
            "MemorialHelper",
            "NotInTheCatalog"
        ]
    );
    // CollabUtils2 is needed, so it isn't optional as well
    let optional: Vec<&str> = optional.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(optional, ["MaxHelpingHand"]);

    use everest::Located;
    assert_eq!(
        catalog.locate("MaxHelpingHand"),
        Some(Located::Mod { id: "53687".into() })
    );
    // an archived file of another line doesn't count, as GameBanana
    // doesn't list it
    assert_eq!(
        catalog.locate("CollabUtils2"),
        Some(Located::Mod { id: "53704".into() })
    );
    // another of the collab's own files
    assert_eq!(
        catalog.locate("StrawberryJam2021AudioA"),
        Some(Located::Mod {
            id: "424541/strawberryjamaudioa_v*.zip".into()
        })
    );
    assert_eq!(
        catalog.locate("MemorialHelper"),
        Some(Located::Elsewhere {
            url: "https://gamebanana.com/tools/6850".into(),
            kind: "tool".into()
        })
    );
    assert_eq!(catalog.locate("NotInTheCatalog"), None);
}
