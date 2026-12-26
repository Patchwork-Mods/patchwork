//! SMF 3 mods: their manifests, options and conditions.

use patchwork_core::options::{
    Answer, FieldKind, GroupKind, ItemState, ModContext, ModOptions, ModPeek, Pick, Section, Value,
};
use serde_json::json;

use super::{Env, hitman_def};
use crate::env::{Env as ModEnv, ModState, Platform};
use crate::manifest::{Manifest, Options};
use crate::manifest3::Settings;
use crate::options;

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

#[test]
fn smf3_mods_say_they_cant_be_deployed_yet() {
    let env = Env::new();
    let error = env
        .build(&[base_mod(&env), smf3_mod(&env)])
        .unwrap_err()
        .to_string();
    assert!(error.contains("made for SMF 3"), "{error}");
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
