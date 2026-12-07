use super::*;
use crate::options::{Field, FieldKind, GroupKind};

fn def(files: &[&str]) -> ConfigDef {
    ConfigDef {
        files: files
            .iter()
            .map(|f| (*f).to_owned().try_into().unwrap())
            .collect(),
        format: "test.kv".to_owned(),
        root: RootId::game(),
        set: Edits::new(),
        beside: Vec::new(),
    }
}

fn dest(s: &str) -> Dest {
    s.parse().unwrap()
}

impl ConfigDef {
    fn with_format(mut self, format: &str) -> Self {
        self.format = format.to_owned();
        self
    }
}

#[test]
fn defs_take_one_pattern_or_many() {
    let one: ConfigDef = toml::from_str("files = \"a/*.cfg\"\nformat = \"x.y\"").unwrap();
    assert_eq!(one, def(&["a/*.cfg"]).with_format("x.y"));
    let many: ConfigDef =
        toml::from_str("files = [\"a/*.cfg\", \"b.ini\"]\nformat = \"x.y\"\nroot = \"appdata\"")
            .unwrap();
    assert_eq!(many.files.len(), 2);
    assert_eq!(many.root.as_str(), "appdata");
    assert!(toml::from_str::<ConfigDef>("files = \"a\"\nformat = \"x\"\nnope = 1").is_err());
}

#[test]
fn files_are_matched_ignoring_case_and_in_their_root() {
    let defs = ConfigDefs::new(vec![
        def(&["BepInEx/config/**/*.cfg"]),
        def(&["**/*.cfg"]).with_format("other.kv"),
    ])
    .unwrap();
    let format = |path: &str| defs.find(&dest(path)).map(|d| d.format.as_str());
    assert_eq!(format("bepinex/CONFIG/a.cfg"), Some("test.kv"));
    assert_eq!(format("BepInEx/config/sub/a.cfg"), Some("test.kv"));
    // the first that matches says what reads it
    assert_eq!(format("elsewhere/a.cfg"), Some("other.kv"));
    assert_eq!(format("a.ini"), None);
    assert_eq!(format("appdata:a.cfg"), None);
}

#[test]
fn only_the_folders_patterns_could_match_in_are_looked_in() {
    let folders = |files: &[&str]| -> Vec<String> {
        ConfigDefs::new(vec![def(files)])
            .unwrap()
            .folders()
            .into_iter()
            .map(|(_, f)| f)
            .collect()
    };
    assert_eq!(folders(&["BepInEx/config/**/*.cfg"]), ["BepInEx/config"]);
    assert_eq!(folders(&["UserData/MelonPreferences.cfg"]), ["UserData"]);
    assert_eq!(folders(&["a/b/*.ini", "a/*.cfg"]), ["a"]);
    assert_eq!(folders(&["a/*.cfg", "a/b/*.ini"]), ["a"]);
    assert_eq!(folders(&["**/*.cfg", "a/*.ini"]), [""]);
}

fn contents() -> Contents {
    let field = |id: &str, kind: FieldKind, value: Value| Field {
        id: id.to_owned(),
        title: id.to_owned(),
        description: None,
        kind,
        value,
        default: None,
    };
    Contents {
        title: None,
        groups: vec![Group {
            id: "g".to_owned(),
            title: "G".to_owned(),
            kind: GroupKind::Fields {
                fields: vec![
                    field("on", FieldKind::Toggle, Value::Bool(false)),
                    field(
                        "speed",
                        FieldKind::Float {
                            min: Some(0.0),
                            max: None,
                            step: None,
                        },
                        Value::Float(1.5),
                    ),
                ],
            },
            defaulted: true,
            within: Vec::new(),
            section: None,
        }],
        warnings: Vec::new(),
    }
}

#[test]
fn edits_are_checked_against_the_file() {
    let edits = Edits::from([
        (
            "g".to_owned(),
            BTreeMap::from([
                ("on".to_owned(), Value::Bool(true)),
                ("speed".to_owned(), Value::Int(2)),
                ("gone".to_owned(), Value::Int(2)),
            ]),
        ),
        (
            "h".to_owned(),
            BTreeMap::from([("x".to_owned(), Value::Int(1))]),
        ),
    ]);
    let (kept, problems) = checked_edits(&contents(), &edits);
    assert_eq!(
        kept["g"],
        BTreeMap::from([
            ("on".to_owned(), Value::Bool(true)),
            ("speed".to_owned(), Value::Float(2.0)),
        ])
    );
    assert_eq!(kept.len(), 1);
    assert_eq!(problems.len(), 2, "{problems:?}");

    let bad = Edits::from([(
        "g".to_owned(),
        BTreeMap::from([("speed".to_owned(), Value::Int(-1))]),
    )]);
    let (kept, problems) = checked_edits(&contents(), &bad);
    assert!(kept.is_empty());
    assert!(problems[0].contains("less than 0"), "{problems:?}");
}

#[test]
fn only_changed_settings_it_had_count_as_changed() {
    let before = contents().values();
    let mut now = before.clone();
    now.get_mut("g")
        .unwrap()
        .insert("on".to_owned(), Value::Bool(true));
    now.entry("new".to_owned())
        .or_default()
        .insert("x".to_owned(), Value::Int(1));
    let found = changed(&before, &now);
    assert_eq!(
        found["g"],
        BTreeMap::from([("on".to_owned(), Value::Bool(true))])
    );
    assert!(!found.contains_key("new"), "{found:?}");
    assert!(changed(&before, &before).is_empty());
}

fn beside_def() -> ConfigDef {
    toml::from_str(
        r#"beside = "shaderpacks/*"
files = "shaderpacks/{file}.txt"
format = "test.beside""#,
    )
    .unwrap()
}

#[test]
fn files_beside_something_have_to_be_named_after_it() {
    let err = toml::from_str::<ConfigDef>(
        "beside = \"packs/*\"\nfiles = \"packs/options.txt\"\nformat = \"x.y\"",
    )
    .unwrap_err();
    assert!(err.to_string().contains("{file}"), "{err}");
    let err = toml::from_str::<ConfigDef>(
        "beside = \"packs/*\"\nfiles = \"packs/{file}.txt\"\nformat = \"x.y\"\nset.a = { b = 1 }",
    )
    .unwrap_err();
    assert!(err.to_string().contains("beside"), "{err}");
    assert_eq!(
        beside_def().file_beside(&dest("shaderpacks/BSL.zip")),
        Some(dest("shaderpacks/BSL.zip.txt"))
    );
}

#[test]
fn files_beside_something_are_found_from_what_they_are_beside() {
    let defs = ConfigDefs::new(vec![beside_def(), def(&["config/*.cfg"])]).unwrap();
    // matched by any name, but never looked for in the game's folders
    assert_eq!(
        defs.find(&dest("shaderpacks/Old.zip.txt"))
            .map(|d| d.format.as_str()),
        Some("test.beside")
    );
    assert_eq!(
        defs.folders()
            .into_iter()
            .map(|(_, f)| f)
            .collect::<Vec<_>>(),
        ["config"]
    );

    let deployed = [
        ("shaderpacks/BSL.zip", "/s/bsl.zip", "BSL"),
        ("shaderpacks/Cool/shaders/final.fsh", "/s/final.fsh", "Cool"),
        (
            "shaderpacks/Cool/shaders/lang/en_US.lang",
            "/s/en.lang",
            "Cool",
        ),
        // a config file isn't something to be beside
        ("shaderpacks/BSL.zip.txt", "/s/bsl.txt", "BSL"),
        ("mods/fast.jar", "/s/fast.jar", "Fast"),
        ("appdata:shaderpacks/Elsewhere.zip", "/s/e.zip", "Elsewhere"),
    ]
    .map(|(d, s, m)| (dest(d), PathBuf::from(s), m));
    let found = defs.besides(deployed.iter().map(|(d, s, m)| (d, s.as_path(), *m)));
    let summary: Vec<_> = found
        .iter()
        .map(|(file, b)| {
            (
                file.to_string(),
                b.dest().to_string(),
                b.mod_name().to_owned(),
                b.is_folder(),
                b.files().map(str::to_owned).collect::<Vec<_>>(),
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            (
                "shaderpacks/BSL.zip.txt".to_owned(),
                "shaderpacks/BSL.zip".to_owned(),
                "BSL".to_owned(),
                false,
                vec![String::new()],
            ),
            (
                "shaderpacks/Cool.txt".to_owned(),
                "shaderpacks/Cool".to_owned(),
                "Cool".to_owned(),
                true,
                vec![
                    "shaders/final.fsh".to_owned(),
                    "shaders/lang/en_US.lang".to_owned()
                ],
            ),
        ]
    );
    let cool = beside_of(&found, &dest("SHADERPACKS/cool.TXT")).unwrap();
    assert_eq!(cool.dest(), &dest("shaderpacks/Cool"));
}

#[test]
fn groups_can_share_an_id() {
    let field = |id: &str| Field {
        id: id.to_owned(),
        title: id.to_owned(),
        description: None,
        kind: FieldKind::Toggle,
        value: Value::Bool(false),
        default: None,
    };
    let group = |title: &str, fields| Group {
        id: String::new(),
        title: title.to_owned(),
        kind: GroupKind::Fields { fields },
        defaulted: true,
        within: Vec::new(),
        section: None,
    };
    let contents = Contents {
        title: None,
        groups: vec![
            group("Lighting", vec![field("SHADOWS")]),
            group("Water", vec![field("WAVES")]),
        ],
        warnings: Vec::new(),
    };
    let edits = Edits::from([(
        String::new(),
        BTreeMap::from([
            ("SHADOWS".to_owned(), Value::Bool(true)),
            ("WAVES".to_owned(), Value::Bool(true)),
            ("NOPE".to_owned(), Value::Bool(true)),
        ]),
    )]);
    let (kept, problems) = checked_edits(&contents, &edits);
    assert_eq!(kept[""].len(), 2);
    assert_eq!(problems.len(), 1, "{problems:?}");
}
