//! SMF 3 mods: their manifests, options and conditions.

use patchwork_core::options::{
    Answer, FieldKind, GroupKind, ItemState, ModContext, ModOptions, ModPeek, Pick, Section, Value,
};
use serde_json::json;

use std::collections::BTreeMap;
use std::fs;
use std::str::FromStr;

use patchwork_core::deploy::{DesiredState, InstalledMod};
use rpkg_rs::resource::package_builder::PackageBuilder;
use rpkg_rs::resource::pdefs::PartitionId;
use rpkg_rs::resource::resource_package::PackageVersion;
use rpkg_rs::resource::resource_partition::PatchId;
use rpkg_rs::resource::runtime_resource_id::RuntimeResourceID;
use serde_json::Value as Json;

use super::{Env, IN_CHUNK0, contents, hitman_def, placed, resource};
use crate::env::{Env as ModEnv, ModState, Platform};
use crate::manifest::{Manifest, Options};
use crate::manifest3::Settings;
use crate::options;
use crate::{PACKAGE_DEFINITION, meta, text};

/// A mod with one of each kind of option, shaped like real SMF 3 mods'.
const MANIFEST: &str = r##"{
    "$schema": "https://example.com/manifest-schema.json",
    "id": "Me.Mod",
    "name": { "english": "My Mod", "french": "Mon mod" },
    "description": "A mod",
    "authors": ["Me"],
    "version": "1.2.0",
    "frameworkVersion": "3.0.5",
    "url": null,
    "conditions": { "supportedGames": ["h3"], "requiredMods": ["Someone.Base@^2.0.0"] },
    "data": {
        "contentFolders": ["base"],
        "localisation": {
            "UI_GREETING": { "english": "Hello", "french": null, "korean": "Annyeong" }
        }
    },
    "presets": [
        { "id": "loud", "name": "Loud", "values": { "volume": 10, "shout": true, "colour": "red" } }
    ],
    "options": [
        {
            "id": "shout", "type": "boolean", "name": "Shout",
            "description": { "english": "Loudly", "french": "Fort" },
            "defaultValue": true, "data": { "contentFolders": ["shout"] }
        },
        {
            "id": "volume", "type": "number", "name": "Volume", "defaultValue": 3,
            "validation": { "minimum": 0, "maximum": 10, "integer": true },
            "data": { "contentFolders": ["volume"] }
        },
        { "id": "tint", "type": "color", "name": "Tint", "defaultValue": "#FF8800" },
        {
            "id": "greeting", "type": "string", "name": "Greeting", "defaultValue": "hi",
            "validation": { "pattern": "^[a-z]+$", "maxLength": 8 }
        },
        {
            "id": "colour", "type": "selection", "name": "Colour", "defaultValue": "blue",
            "data": { "contentFolders": ["colour"] },
            "options": [
                { "id": "blue", "name": "Blue", "image": "blue.jpg", "data": { "contentFolders": ["blue"] } },
                {
                    "id": "red", "name": "Red", "value": { "r": 255 },
                    "data": { "contentFolders": ["red"] },
                    "conditions": {
                        "incompatibleConditions": [{
                            "condition": "mod_option(\"Me.Mod@1.0.0\", \"shout\") == Some(false)",
                            "explanation": "Red needs shouting"
                        }]
                    }
                }
            ]
        },
        {
            "id": "with-other", "type": "conditional",
            "condition": "mod_enabled(`Someone.Other@1.0.0`)",
            "data": { "contentFolders": ["with-other"] }
        },
        {
            "id": "needs-missing", "type": "boolean", "name": "Needs missing", "defaultValue": false,
            "conditions": { "requiredMods": ["Someone.Missing@1.0.0"] },
            "data": { "contentFolders": ["needs-missing"] }
        },
        {
            "id": "fancy-group", "type": "optionGroup", "name": "Fancy",
            "displayCondition": "mod_option(\"Me.Mod@1.0.0\", \"greeting\") == Some(\"fancy\")",
            "hiddenDescription": "Say fancy to see these",
            "data": { "contentFolders": ["fancy"] },
            "options": [
                { "id": "sparkles", "type": "boolean", "name": "Sparkles", "defaultValue": true, "data": { "contentFolders": ["sparkles"] } },
                { "id": "glitter", "type": "number", "name": "Glitter", "defaultValue": 0.5, "data": { "contentFolders": ["glitter"] } },
                {
                    "id": "inner", "type": "optionGroup", "name": "Inner",
                    "options": [{ "id": "deep", "type": "boolean", "name": "Deep", "defaultValue": false }]
                }
            ]
        },
        { "id": "future", "type": "slider", "name": "From a newer SMF" }
    ]
}"##;

fn manifest() -> Manifest {
    Manifest::parse(MANIFEST).unwrap()
}

/// The mods' environment: `Someone.Base` 2.1.0 and whatever `others` are,
/// on Steam.
fn mod_env(others: &[&str]) -> ModEnv {
    let mut env = ModEnv {
        platform: Platform::Steam,
        ..ModEnv::default()
    };
    for (id, version) in [("Someone.Base", "2.1.0")]
        .into_iter()
        .chain(others.iter().map(|id| (*id, "1.0.0")))
    {
        env.mods.insert(
            id.to_owned(),
            ModState {
                version: semver::Version::parse(version).ok(),
                values: Default::default(),
            },
        );
    }
    env
}

/// The content folders deployed with `settings`.
fn folders(
    manifest: &Manifest,
    env: &ModEnv,
    settings: &[(&str, serde_json::Value)],
) -> Vec<String> {
    let Options::V3(options) = &manifest.options else {
        panic!("not SMF 3")
    };
    let mut set = Settings::new();
    for (id, v) in settings {
        set.insert((*id).to_owned(), v.clone());
    }
    let (set, problems) = options.settings(Some(&set));
    assert_eq!(problems, Vec::<String>::new());
    let resolved = crate::options3::resolve(manifest, options, &set, env, &[]);
    resolved
        .data
        .iter()
        .flat_map(|d| d.content_folders.clone())
        .collect()
}

#[test]
fn smf3_manifests_are_told_apart_and_read() {
    let manifest = manifest();
    assert!(manifest.is_v3());
    assert_eq!(manifest.id, "Me.Mod");
    assert_eq!(manifest.version.as_deref(), Some("1.2.0"));
    assert_eq!(
        manifest.title(&["fr-FR".into()]).as_deref(),
        Some("Mon mod")
    );
    assert_eq!(manifest.title(&["de".into()]).as_deref(), Some("My Mod"));
    assert_eq!(
        manifest
            .data
            .requirements
            .iter()
            .map(|r| r.id())
            .collect::<Vec<_>>(),
        ["Someone.Base"]
    );

    // Each string's languages become each language's strings: a null one
    // is the first's text, and one the game hasn't is left out.
    let strings: Vec<(String, String, String)> = manifest
        .data
        .localisation()
        .unwrap()
        .into_iter()
        .map(|s| (s.language, s.key, s.text))
        .collect();
    let s = |l: &str| (l.to_owned(), "UI_GREETING".to_owned(), "Hello".to_owned());
    assert_eq!(strings, [s("english"), s("french")]);

    // Options of kinds from newer SMFs are skipped.
    let Options::V3(options) = &manifest.options else {
        unreachable!()
    };
    let all: Vec<_> = crate::manifest3::all(&options.options).collect();
    assert_eq!(all.len(), 13);
    assert!(matches!(all[12], crate::manifest3::Opt::Unknown));
    assert!(manifest.has_choices());

    let parse = |text: &str| Manifest::parse(text).map(|m| m.is_v3());
    assert_eq!(
        parse(r#"{ id: "A.B", frameworkVersion: "2.33.27" }"#),
        Ok(false)
    );
    assert_eq!(parse(r#"{ id: "A.B" }"#), Ok(false));
    assert!(
        parse(r#"{ id: "A.B", frameworkVersion: "4.0.0" }"#)
            .unwrap_err()
            .contains("SMF 4")
    );
    let twice = r#"{ "id": "A.B", "frameworkVersion": "3.0.0", "options": [
        { "id": "x", "type": "boolean", "name": "X", "defaultValue": true },
        { "id": "g", "type": "optionGroup", "name": "G", "options": [
            { "id": "x", "type": "boolean", "name": "X", "defaultValue": true }
        ] }
    ] }"#;
    assert!(
        parse(twice)
            .unwrap_err()
            .contains("more than one option `x`")
    );
}

#[test]
fn smf3_options_deploy_by_their_settings_and_conditions() {
    let manifest = manifest();
    let env = mod_env(&[]);

    // The defaults. The fancy group isn't shown, so its boolean is its
    // default (and deploys, being true), and the group's own data and its
    // number's don't.
    assert_eq!(
        folders(&manifest, &env, &[]),
        ["base", "shout", "volume", "colour", "blue", "sparkles"]
    );

    // Red can't be picked without shouting, so the selection is its
    // default.
    assert_eq!(
        folders(
            &manifest,
            &env,
            &[("shout", json!(false)), ("colour", json!("red"))]
        ),
        ["base", "volume", "colour", "blue", "sparkles"]
    );
    assert_eq!(
        folders(&manifest, &env, &[("colour", json!("red"))]),
        ["base", "shout", "volume", "colour", "red", "sparkles"]
    );

    // An option whose mod isn't there can't be set.
    assert_eq!(
        folders(&manifest, &env, &[("needs-missing", json!(true))]),
        ["base", "shout", "volume", "colour", "blue", "sparkles"]
    );

    // Saying fancy shows the group; the conditional follows the other mod.
    assert_eq!(
        folders(
            &manifest,
            &mod_env(&["Someone.Other"]),
            &[("greeting", json!("fancy"))]
        ),
        [
            "base",
            "shout",
            "volume",
            "colour",
            "blue",
            "with-other",
            "fancy",
            "sparkles",
            "glitter"
        ]
    );
}

#[test]
fn smf3_option_values_and_locks() {
    let manifest = manifest();
    let Options::V3(options) = &manifest.options else {
        unreachable!()
    };
    let env = mod_env(&[]);
    let mut settings = options.settings(None).0;
    settings.insert("colour".into(), json!("red"));
    let resolved = crate::options3::resolve(&manifest, options, &settings, &env, &[]);
    let value = |id: &str| resolved.values.get(id).cloned();
    assert_eq!(value("shout"), Some(json!(true)));
    assert_eq!(value("volume"), Some(json!(3)));
    assert_eq!(value("tint"), Some(json!("#ff8800")));
    assert_eq!(value("colour"), Some(json!({ "r": 255 })));
    assert_eq!(value("red"), Some(json!(true)));
    assert_eq!(value("blue"), Some(json!(false)));
    assert_eq!(value("with-other"), Some(json!(false)));
    assert_eq!(value("fancy-group"), Some(json!(false)));
    assert_eq!(value("glitter"), Some(json!(0.5)));
    assert_eq!(
        resolved.locked.keys().collect::<Vec<_>>(),
        ["needs-missing"]
    );
    assert_eq!(
        resolved.locked["needs-missing"],
        "it needs Someone.Missing@1.0.0"
    );
    assert!(resolved.hidden.contains("fancy-group") && resolved.hidden.contains("inner"));
    assert!(resolved.blockers.is_empty() && resolved.warnings.is_empty());

    // What's saved is checked against the option.
    let saved: Settings = [
        ("volume".to_owned(), json!(11)),
        ("greeting".to_owned(), json!("Hi!")),
        ("tint".to_owned(), json!("#00FF00")),
    ]
    .into();
    let (settings, problems) = options.settings(Some(&saved));
    assert_eq!(settings["volume"], json!(3));
    assert_eq!(settings["greeting"], json!("hi"));
    assert_eq!(settings["tint"], json!("#00ff00"));
    assert_eq!(problems.len(), 2, "{problems:?}");
}

#[test]
fn smf3_mods_own_conditions_can_stop_them() {
    let blockers = |conditions: &str, env: &ModEnv| {
        let text = format!(
            r#"{{ "id": "A.B", "frameworkVersion": "3.0.0", "conditions": {conditions} }}"#
        );
        let manifest = Manifest::parse(&text).unwrap();
        let Options::V3(options) = &manifest.options else {
            unreachable!()
        };
        crate::options3::resolve(&manifest, options, &Settings::new(), env, &[]).blockers
    };
    let steam = mod_env(&[]);
    let unknown = ModEnv::default();
    assert!(blockers(r#"{ "supportedGames": ["h3"] }"#, &steam).is_empty());
    assert!(blockers(r#"{ "supportedGames": ["h3-steam", "h3-epic"] }"#, &steam).is_empty());
    assert_eq!(
        blockers(r#"{ "supportedGames": ["h3-epic"] }"#, &steam),
        ["it's only for h3-epic"]
    );
    assert!(blockers(r#"{ "supportedGames": ["h3-epic"] }"#, &unknown).is_empty());
    assert_eq!(
        blockers(r#"{ "supportedGames": ["h1", "h2"] }"#, &steam),
        ["it's only for h1, h2"]
    );
    assert_eq!(
        blockers(r#"{ "incompatibleMods": ["Someone.Base@2.0.0"] }"#, &steam),
        ["it doesn't work with Someone.Base@2.0.0"]
    );
    assert!(blockers(r#"{ "incompatibleMods": ["Someone.Base@3.0.0"] }"#, &steam).is_empty());
    assert_eq!(
        blockers(
            r#"{ "requiredConditions": [{ "condition": "game.platform == Platform::Epic", "explanation": { "english": "Epic only" } }] }"#,
            &steam
        ),
        ["Epic only"]
    );
}

fn smf3_mod(env: &Env) -> patchwork_core::deploy::InstalledMod {
    env.installed(
        "mine",
        &[
            ("manifest.json", MANIFEST.as_bytes()),
            ("base/thing.TBLU", b"base"),
        ],
    )
}

fn base_mod(env: &Env) -> patchwork_core::deploy::InstalledMod {
    env.installed(
        "base",
        &[(
            "manifest.json",
            br#"{ id: "Someone.Base", version: "2.1.0", frameworkVersion: "2.33.27" }"#,
        )],
    )
}

#[test]
fn smf3_options_form_and_save() {
    let env = Env::new();
    let m = smf3_mod(&env);
    let def = hitman_def();
    let config = toml::Table::new();
    let nothing = toml::Table::new();
    let mods = [base_mod(&env), m.clone()];
    let ctx = ModContext::new(&def, &config, "smf", &nothing, &mods, None)
        .with_locales(vec!["en-US".into()]);
    let hook = options::SmfOptions;
    assert!(hook.applies(&ctx, &ModPeek::of(&m)));

    let form = hook.form(&ctx, &m, None).unwrap();
    assert_eq!(form.title, "My Mod");
    let groups = &form.pages[0].groups;
    let summary: Vec<(&str, &str, Vec<&str>)> = groups
        .iter()
        .map(|g| {
            let ids = match &g.kind {
                GroupKind::Fields { fields } => fields.iter().map(|f| f.id.as_str()).collect(),
                GroupKind::Pick { items, .. } => items.iter().map(|i| i.id.as_str()).collect(),
            };
            (g.id.as_str(), g.title.as_str(), ids)
        })
        .collect();
    assert_eq!(
        summary,
        [
            (
                "",
                "Options",
                vec!["Preset", "shout", "volume", "tint", "greeting"]
            ),
            ("colour", "Colour", vec!["blue", "red"]),
            (
                "Automatic",
                "Conditional options (decided by the other mods enabled)",
                vec!["with-other"]
            ),
        ]
    );
    let fields = groups[0].fields();
    assert!(groups[0].defaulted);
    assert_eq!(fields[1].description.as_deref(), Some("Loudly"));
    assert!(matches!(
        fields[2].kind,
        FieldKind::Int {
            min: Some(0),
            max: Some(10),
            ..
        }
    ));
    assert_eq!(fields[2].value, Value::Int(3));
    assert!(matches!(fields[3].kind, FieldKind::Color { alpha: false }));
    assert_eq!(fields[3].value, Value::Text("#ff8800".into()));
    let FieldKind::Preset { presets } = &fields[0].kind else {
        panic!("not a preset")
    };
    assert_eq!(presets[0].values.len(), 2);
    assert_eq!(
        presets[0].description.as_deref(),
        Some("Also pick: Colour → Red")
    );
    let colour = &groups[1];
    assert_eq!(colour.pick(), Some(Pick::ExactlyOne));
    assert_eq!(colour.items()[0].state, ItemState::Recommended);
    assert!(colour.items()[0].picked);
    assert_eq!(
        colour.items()[0].image.as_ref().map(|i| i.as_str()),
        Some("blue.jpg")
    );
    assert_eq!(groups[2].items()[0].state, ItemState::NotUsable);
    assert_eq!(
        form.warnings,
        [
            "\"Needs missing\" can't be changed, since it needs Someone.Missing@1.0.0",
            "Fancy: Say fancy to see these",
        ]
    );
    assert_eq!(form.answers[0].group, "");
    assert_eq!(form.answers[0].values["sparkles"], Value::Bool(true));

    // Saying fancy shows the group, nested in it the inner one.
    let fancy = [Answer::values(
        "",
        [("greeting".to_owned(), Value::Text("fancy".into()))].into(),
    )];
    let form = hook.form(&ctx, &m, Some(&fancy)).unwrap();
    let groups = &form.pages[0].groups;
    let fancy_groups: Vec<(&str, Vec<Section>, Option<&str>)> = groups
        .iter()
        .filter(|g| g.title == "Fancy" || g.title == "Inner")
        .map(|g| (g.title.as_str(), g.within.clone(), g.section.as_deref()))
        .collect();
    assert_eq!(
        fancy_groups,
        [
            ("Fancy", vec![], Some("fancy-group")),
            (
                "Inner",
                vec![Section::new("fancy-group", "Fancy")],
                Some("inner")
            ),
        ]
    );
    assert!(!groups[0].defaulted);

    // Saving keeps every setting, by id.
    let answers = [
        Answer::values("", [("volume".to_owned(), Value::Int(7))].into()),
        Answer::picks("colour", vec!["red".to_owned()]),
    ];
    let saved = hook.save(&ctx, &m, &answers).unwrap();
    let values = saved["values"].as_table().unwrap();
    assert_eq!(values["volume"].as_integer(), Some(7));
    assert_eq!(values["colour"].as_str(), Some("red"));
    assert_eq!(values["shout"].as_bool(), Some(true));
    assert!(!saved.contains_key("options"));

    // What's saved is what the form and the deployer start from.
    let ctx = ModContext::new(&def, &config, "smf", &saved, &mods, None);
    let form = hook.form(&ctx, &m, None).unwrap();
    assert_eq!(form.pages[0].groups[0].fields()[2].value, Value::Int(7));
    let mut saved_mod = m.clone();
    saved_mod.ext.insert("smf".into(), saved.clone());
    let picked = options::picked(&saved_mod).unwrap().unwrap();
    assert_eq!(picked.values()["colour"], json!("red"));

    let wrong = |answer: Answer| hook.save(&ctx, &m, &[answer]).unwrap_err().to_string();
    let set = |id: &str, v: Value| Answer::values("", [(id.to_owned(), v)].into());
    assert!(wrong(set("volume", Value::Int(11))).contains("more than 10"));
    assert!(wrong(set("greeting", Value::Text("Hi!".into()))).contains("doesn't match"));
    assert!(wrong(set("nope", Value::Bool(true))).contains("no option \"nope\""));
    assert!(
        wrong(Answer::picks("colour", vec!["blue".into(), "red".into()])).contains("pick one of")
    );
    assert!(wrong(Answer::picks("colour", vec!["green".into()])).contains("no option \"green\""));
}

// The fake game for laying out SMF 3 mods: super → base → Paris and
// Miami, and what each has.
const PARIS_PRIM: u64 = 0x00C2_0000_0000_0001;
const PARIS_MATI: u64 = 0x00C2_0000_0000_0002;
const MIAMI_PRIM: u64 = 0x00C3_0000_0000_0001;
/// In Miami, deleted by its patch, with what it references.
const GONE: u64 = 0x00C3_0000_0000_0002;
const GONE_DEPENDENCY: u64 = 0x00C3_0000_0000_0003;
const ALSO_GONE: u64 = 0x00C3_0000_0000_0004;
/// In both Paris and Miami.
const SHARED: u64 = 0x00C0_0000_0000_0005;
const NOWHERE: u64 = 0x00EE_0000_0000_0001;

fn layout_env() -> Env {
    let env = Env::new();
    fs::write(
        env.game.join(PACKAGE_DEFINITION),
        text::encrypt(
            "@partition name=super parent=none type=standard patchlevel=3\r\n\
             @partition name=base parent=super type=standard patchlevel=3\r\n\
             @partition name=paris parent=base type=standard patchlevel=3\r\n\
             @partition name=miami parent=base type=standard patchlevel=3\r\n"
                .to_owned(),
        )
        .unwrap(),
    )
    .unwrap();
    env.archive(
        "chunk2",
        PatchId::Patch(2),
        &[
            (PARIS_PRIM, "PRIM", b"paris prim".to_vec(), &[PARIS_MATI]),
            (PARIS_MATI, "MATI", b"paris mati".to_vec(), &[]),
            (SHARED, "TEMP", b"shared".to_vec(), &[]),
        ],
    );
    env.archive(
        "chunk3",
        PatchId::Base,
        &[
            (MIAMI_PRIM, "PRIM", b"miami prim".to_vec(), &[]),
            (GONE, "PRIM", b"gone".to_vec(), &[GONE_DEPENDENCY]),
            (GONE_DEPENDENCY, "MATI", b"gone too".to_vec(), &[]),
            (ALSO_GONE, "MATI", b"also gone".to_vec(), &[]),
            (SHARED, "TEMP", b"shared".to_vec(), &[]),
        ],
    );
    let id = PartitionId::from_str("chunk3").unwrap();
    let mut builder = PackageBuilder::new_with_patch_id(id.clone(), PatchId::Patch(1));
    for gone in [GONE, GONE_DEPENDENCY, ALSO_GONE] {
        builder.with_unneeded_resource(RuntimeResourceID::from(gone));
    }
    builder
        .build_to_file(
            PackageVersion::RPKGv2,
            env.game
                .join("Runtime")
                .join(id.to_filename(PatchId::Patch(1))),
        )
        .unwrap();
    env
}

/// An SMF 3 mod whose `content` folder holds `files`.
fn layout_mod(env: &Env, restore: &[&str], files: &[(&str, &str)]) -> InstalledMod {
    let manifest = json!({
        "id": "Me.Layout",
        "name": "Layout",
        "description": "",
        "authors": ["Me"],
        "version": "1.0.0",
        "frameworkVersion": "3.0.5",
        "data": { "contentFolders": ["content"], "restoreResources": restore },
    })
    .to_string();
    let mut all = vec![("manifest.json".to_owned(), manifest.into_bytes())];
    all.extend(
        files
            .iter()
            .map(|(rel, text)| (format!("content/{rel}"), text.as_bytes().to_vec())),
    );
    let all: Vec<(&str, &[u8])> = all
        .iter()
        .map(|(r, t)| (r.as_str(), t.as_slice()))
        .collect();
    env.installed("layout", &all)
}

fn metadata(id: &str, references: Json) -> String {
    json!({ "id": id, "type": "PRIM", "references": references }).to_string()
}

/// An archive's resources, with their data and references.
type Contents = BTreeMap<u64, (Vec<u8>, Vec<u64>)>;

/// What's in each patch archive the build made, by partition.
fn archives(env: &Env, desired: &DesiredState) -> BTreeMap<String, Contents> {
    desired
        .placements
        .iter()
        .filter_map(|p| {
            let name = p.dst.to_string();
            let partition = name
                .strip_prefix("Runtime/")?
                .strip_suffix("patch300.rpkg")?
                .to_owned();
            Some((partition, contents(&placed(env, desired, &name))))
        })
        .collect()
}

#[test]
fn smf3_resources_are_laid_out_by_what_they_reference() {
    let env = layout_env();
    let both = "[assembly:/mine/both.prim].pc_prim";
    let both_hash = u64::from(meta::parse_hash(both));
    let m = layout_mod(
        &env,
        &[],
        &[
            // Named anything, at any depth: what it uses is all in Paris
            // or above it, so it goes in Paris.
            ("deep/down/thing.PRIM", "thing"),
            (
                "deep/down/thing.PRIM.metadata.json",
                &metadata(
                    "00D0000000000001",
                    json!([
                        format!("{PARIS_PRIM:016X}"),
                        { "id": format!("{IN_CHUNK0:016X}"), "type": "normal" },
                    ]),
                ),
            ),
            // What it uses is in Paris and Miami, so it goes in base, and
            // what it uses is copied in with it, with what that uses.
            ("both.PRIM", "both"),
            (
                "both.PRIM.metadata.json",
                &metadata(
                    both,
                    json!([format!("{MIAMI_PRIM:016X}"), format!("{PARIS_PRIM:016X}")]),
                ),
            ),
            // Replacing the game's goes wherever the game has it.
            ("00C0000000000005.TEMP", "mine"),
        ],
    );
    let desired = env.build(&[m]).unwrap();
    let archives = archives(&env, &desired);
    assert_eq!(
        archives.keys().collect::<Vec<_>>(),
        ["chunk1", "chunk2", "chunk3"]
    );
    let paris = &archives["chunk2"];
    assert_eq!(paris[&0x00D0_0000_0000_0001].0, b"thing");
    assert_eq!(paris[&0x00D0_0000_0000_0001].1, [PARIS_PRIM, IN_CHUNK0]);
    assert_eq!(paris[&SHARED].0, b"mine");
    assert_eq!(archives["chunk3"][&SHARED].0, b"mine");
    let base = &archives["chunk1"];
    assert_eq!(base.keys().copied().collect::<Vec<_>>(), {
        let mut v = vec![both_hash, PARIS_PRIM, PARIS_MATI, MIAMI_PRIM];
        v.sort_unstable();
        v
    });
    assert_eq!(base[&PARIS_PRIM].0, b"paris prim");
    assert!(desired.warnings.is_empty(), "{:?}", desired.warnings);

    // The flags references are given with.
    let both_resource = resource(
        &placed(&env, &desired, "Runtime/chunk1patch300.rpkg"),
        both_hash,
    );
    assert_eq!(both_resource.resource_type, "PRIM");
    let thing = resource(
        &placed(&env, &desired, "Runtime/chunk2patch300.rpkg"),
        0x00D0_0000_0000_0001,
    );
    assert_eq!(
        super::references(&thing),
        [(PARIS_PRIM, 0x1F), (IN_CHUNK0, 0x5F)]
    );
}

#[test]
fn smf3_mods_restore_deleted_resources_they_ask_for() {
    let env = layout_env();
    let refs = |hashes: &[u64]| {
        json!(
            hashes
                .iter()
                .map(|h| format!("{h:016X}"))
                .collect::<Vec<_>>()
        )
    };
    let m = layout_mod(
        &env,
        &[&format!("{GONE:016X}")],
        &[
            ("uses.PRIM", "uses"),
            (
                "uses.PRIM.metadata.json",
                &metadata("00D0000000000002", refs(&[GONE])),
            ),
            ("broken.PRIM", "broken"),
            (
                "broken.PRIM.metadata.json",
                &metadata("00D0000000000003", refs(&[ALSO_GONE, NOWHERE])),
            ),
        ],
    );
    let desired = env.build(&[m]).unwrap();
    let archives = archives(&env, &desired);
    let root = &archives["chunk0"];
    // What it asked for, with what that references, though that's deleted
    // too.
    assert_eq!(root[&GONE].0, b"gone");
    assert_eq!(root[&GONE_DEPENDENCY].0, b"gone too");
    // Not what it didn't.
    assert!(!root.contains_key(&ALSO_GONE));
    let warnings = desired.warnings.join("\n");
    assert!(
        warnings.contains("a game update deleted (00C3000000000004)"),
        "{warnings}"
    );
    assert!(
        warnings.contains("neither the game nor any mod has (00EE000000000001)"),
        "{warnings}"
    );
}

#[test]
fn smf3_entities_and_patches_are_laid_out() {
    let env = layout_env();
    let entity = super::entity_json_32().to_string();
    let m = layout_mod(&env, &[], &[("thing.entity.json", &entity)]);
    let desired = env.build(&[m]).unwrap();
    let archive = placed(&env, &desired, "Runtime/chunk0patch300.rpkg");
    let built = super::built_entity_in(&archive, crate::entity::Version::V32);
    assert_eq!(
        built["entities"],
        json!(super::entity_json_32()["entities"])
    );
}

#[test]
fn smf3_files_patchwork_cant_deploy_yet_fail() {
    let env = layout_env();
    let m = layout_mod(
        &env,
        &[],
        &[
            ("a.JSON.patch.json", "{}"),
            ("thing.aspect.entity.json", "{}"),
            (
                "tint.entity.patch.json",
                r##"{ "colour": "#{option:tint}" }"##,
            ),
            ("misnamed.PRIM", "?"),
        ],
    );
    let error = env.build(&[m]).unwrap_err().to_string();
    assert!(error.contains(".json.patch.json files"), "{error}");
    assert!(error.contains(".aspect.entity.json files"), "{error}");
    assert!(error.contains("`#{option…}` substitutions"), "{error}");
    assert!(
        error.contains("misnamed.PRIM: isn't named after a runtime ID"),
        "{error}"
    );
}

#[test]
fn smf2_conditions_see_smf3_mods() {
    let env = Env::new();
    let v2 = env.installed(
        "v2",
        &[(
            "manifest.json",
            br#"{ id: "Someone.Two", options: [
                { name: "With", type: "conditional", condition: '"Me.Mod" in config.loadOrder' }
            ] }"#,
        )],
    );
    let mods = [smf3_mod(&env), v2];
    let env = ModEnv::of(&mods, None);
    assert!(env.load_order.contains("Me.Mod"));
    // As SMF 3 keeps them: numbers as floats, selections by sub-option.
    assert_eq!(env.mods["Me.Mod"].values["volume"], json!(3.0));
    assert_eq!(env.mods["Me.Mod"].values["colour"], json!("blue"));
    assert!(!env.mods["Me.Mod"].values.contains_key("blue"));
}
