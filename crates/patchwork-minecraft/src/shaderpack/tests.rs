use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;

use patchwork_core::config::{Beside, ConfigContext, ConfigFormat, Contents};
use patchwork_core::deploy::Dest;
use patchwork_core::options::{Answer, FieldKind, Value};
use patchwork_core::relpath::RelPath;

use super::*;

const SETTINGS: &str = "\
#ifndef SETTINGS_GLSL
#define SETTINGS_GLSL

#define SHADOWS // Draws shadows
//#define BLOOM
// #define FOG // Thick fog
#define QUALITY 2 // [1 2 4] How good it looks
#define TONEMAP tonemap_aces // [tonemap_aces tonemap_lottes]
#define UNCHECKED
#define NOT_AN_OPTION 3.0 // just a number
/*
#define IN_A_COMMENT 1 // [1 2]
*/
const int shadowMapResolution = 2048; // [1024 2048 4096]
const float sunPathRotation = -40.0; // [-40.0 0.0 40.0]
const bool shadowHardwareFiltering = true;
const bool colortex0Clear = false;
#if defined BLOOM || defined FOG
    #define ANY_EFFECTS
#endif
#endif
";

const USES: &str = "\
#if !defined(USES_GLSL)
#define USES_GLSL
#include \"/settings.glsl\"
#ifdef ANY_EFFECTS
#endif
#ifdef SHADOWS
#endif
#if defined BLOOM || defined(FOG)
#endif
#define SHADOWS // [declared again]
#endif
";

const PROPERTIES: &str = "\
screen = QUALITY <profile> <empty> [look] \\
    [extras]
screen.columns = 2
screen.look = TONEMAP [effects] SHADOWS
screen.effects = BLOOM FOG NOT_THERE
screen.extras = shadowHardwareFiltering
screen.unlinked = sunPathRotation
sliders = QUALITY sunPathRotation
";

const LANG: &str = "\
option.QUALITY = §eQuality
option.QUALITY.comment = How many samples.\\nMore is slower.
value.QUALITY.4 = Ultra
suffix.QUALITY = x
option.TONEMAP = Tonemap
value.TONEMAP.tonemap_aces = ACES
screen.look = Looks >
screen.effects = \\u00c9ffects
";

/// A folder pack in `dir` with `files`, by their paths inside it, and
/// what's beside its settings file.
fn folder(dir: &Path, files: &[(&str, &str)]) -> Beside {
    let mut srcs = BTreeMap::new();
    for (path, text) in files {
        let src = dir.join(path);
        fs_write(&src, text.as_bytes());
        srcs.insert((*path).to_owned(), src);
    }
    Beside::new(dest("shaderpacks/Pack"), "Pack", srcs)
}

/// A zip pack at `dir/pack.zip` with `files`, and what's beside its
/// settings file.
fn zipped(dir: &Path, files: &[(&str, &str)]) -> Beside {
    let path = dir.join("pack.zip");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    for (name, text) in files {
        zip.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    Beside::new(
        dest("shaderpacks/pack.zip"),
        "Pack",
        BTreeMap::from([(String::new(), path)]),
    )
}

fn fs_write(path: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn dest(path: &str) -> Dest {
    Dest::game(RelPath::new(path).unwrap())
}

fn standard(dir: &Path) -> Beside {
    folder(
        dir,
        &[
            ("shaders/settings.glsl", SETTINGS),
            ("shaders/world0/composite.fsh", USES),
            ("shaders/shaders.properties", PROPERTIES),
            ("shaders/lang/en_US.lang", LANG),
            ("shaders/textures/noise.png", "not text"),
        ],
    )
}

fn read(beside: &Beside, file: &str) -> Contents {
    let path = dest("shaderpacks/Pack.txt");
    let config = toml::Table::new();
    let ctx = ConfigContext::new(&path, &config).with_beside(Some(beside));
    ShaderPackConfig::default()
        .read(&ctx, file.as_bytes())
        .unwrap()
}

fn write(beside: &Beside, file: &str, values: &[(&str, Value)]) -> String {
    let path = dest("shaderpacks/Pack.txt");
    let config = toml::Table::new();
    let ctx = ConfigContext::new(&path, &config).with_beside(Some(beside));
    let values = values
        .iter()
        .map(|(k, v)| ((*k).to_owned(), v.clone()))
        .collect();
    let bytes = ShaderPackConfig::default()
        .write(&ctx, file.as_bytes(), &[Answer::values("", values)])
        .unwrap();
    String::from_utf8(bytes).unwrap()
}

/// Each group's title and its fields' ids.
fn layout(contents: &Contents) -> Vec<(String, Vec<String>)> {
    contents
        .groups
        .iter()
        .map(|g| {
            assert_eq!(g.id, "");
            let ids = g.fields().iter().map(|f| f.id.clone()).collect();
            (g.full_title(), ids)
        })
        .collect()
}

fn ids(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| (*n).to_owned()).collect()
}

#[test]
fn options_are_found_in_the_shaders_and_laid_out_on_the_pages() {
    let tmp = tempfile::tempdir().unwrap();
    let contents = read(&standard(tmp.path()), "");
    assert_eq!(
        layout(&contents),
        vec![
            ("Main".to_owned(), ids(&["QUALITY"])),
            ("Looks".to_owned(), ids(&["TONEMAP", "SHADOWS"])),
            ("Looks › Éffects".to_owned(), ids(&["BLOOM", "FOG"])),
            ("extras".to_owned(), ids(&["shadowHardwareFiltering"])),
        ]
    );
    let effects = &contents.groups[2];
    assert_eq!(
        (effects.title.as_str(), &effects.within, &effects.section),
        (
            "Éffects",
            &vec![Section::new("look", "Looks")],
            &Some("effects".to_owned())
        )
    );
    assert!(contents.groups[1].within.is_empty());
    // Not on any page, or on one nothing links to
    for id in ["shadowMapResolution", "sunPathRotation"] {
        assert!(contents.field("", id).is_none(), "{id}");
    }
    assert!(contents.warnings.is_empty(), "{:?}", contents.warnings);
}

#[test]
fn options_have_their_values_names_and_defaults() {
    let tmp = tempfile::tempdir().unwrap();
    let contents = read(&standard(tmp.path()), "");
    let field = |id: &str| contents.field("", id).unwrap();

    let quality = field("QUALITY");
    assert_eq!(quality.title, "Quality");
    assert_eq!(
        quality.description.as_deref(),
        Some("How many samples.\nMore is slower.")
    );
    assert_eq!(quality.value, Value::Text("2".to_owned()));
    assert_eq!(quality.default, Some(Value::Text("2".to_owned())));
    let FieldKind::Choice { choices, slider } = &quality.kind else {
        panic!("{:?}", quality.kind)
    };
    assert!(slider, "sliders= lists it");
    let choices: Vec<(&str, &str)> = choices
        .iter()
        .map(|c| (c.id.as_str(), c.title.as_str()))
        .collect();
    assert_eq!(choices, [("1", "1x"), ("2", "2x"), ("4", "Ultra")]);

    let tonemap = field("TONEMAP");
    let FieldKind::Choice { choices, slider } = &tonemap.kind else {
        panic!("{:?}", tonemap.kind)
    };
    assert!(!slider);
    assert_eq!(choices[0].title, "ACES");
    assert_eq!(choices[1].title, "tonemap_lottes");

    // From the declaration's comment, without a lang file's
    let shadows = field("SHADOWS");
    assert!(matches!(shadows.kind, FieldKind::Toggle));
    assert_eq!(shadows.title, "SHADOWS");
    assert_eq!(shadows.description.as_deref(), Some("Draws shadows"));
    assert_eq!(shadows.value, Value::Bool(true));
    assert_eq!(field("BLOOM").value, Value::Bool(false));
    assert_eq!(field("FOG").value, Value::Bool(false));
    assert_eq!(field("FOG").description.as_deref(), Some("Thick fog"));

    assert_eq!(field("shadowHardwareFiltering").value, Value::Bool(true));

    // Include guards, defines nothing checks or that are worked out from
    // other options, values with no list to pick from, commented-out code
    // and `const bool`s the menus don't name aren't options.
    for id in [
        "SETTINGS_GLSL",
        "USES_GLSL",
        "ANY_EFFECTS",
        "UNCHECKED",
        "NOT_AN_OPTION",
        "IN_A_COMMENT",
        "colortex0Clear",
    ] {
        assert!(contents.field("", id).is_none(), "{id}");
    }
    assert!(contents.groups.iter().all(|g| g.defaulted));
}

#[test]
fn the_settings_file_says_what_options_are_set_to() {
    let tmp = tempfile::tempdir().unwrap();
    // shadowMapResolution isn't shown, but is one of the pack's options
    let file = "#Tue Sep 15 00:29:28 EDT 2026\n\
                BLOOM=true\nSHADOWS=false\nQUALITY=4\nshadowMapResolution=4096\n\
                TONEMAP=sepia\nGONE=1\n";
    let contents = read(&standard(tmp.path()), file);
    let value = |id: &str| contents.field("", id).unwrap().value.clone();
    assert_eq!(value("BLOOM"), Value::Bool(true));
    assert_eq!(value("SHADOWS"), Value::Bool(false));
    assert_eq!(value("QUALITY"), Value::Text("4".to_owned()));
    assert_eq!(value("TONEMAP"), Value::Text("tonemap_aces".to_owned()));
    assert_eq!(contents.warnings.len(), 2, "{:?}", contents.warnings);
    assert!(contents.warnings[0].contains("`TONEMAP` as `sepia`"));
    assert!(contents.warnings[1].contains("`GONE`"));
    let main = &contents.groups[0];
    assert!(!main.defaulted);
    let other = contents
        .groups
        .iter()
        .find(|g| g.title == "extras")
        .unwrap();
    assert!(other.defaulted);
}

#[test]
fn zipped_packs_are_read_too_even_with_their_shaders_in_a_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let files = [
        ("Pack v1/shaders/settings.glsl", SETTINGS),
        ("Pack v1/shaders/composite.fsh", USES),
        ("Pack v1/shaders/shaders.properties", PROPERTIES),
        ("Pack v1/shaders/lang/en_us.lang", LANG),
        ("Pack v1/README.md", "#define README 1 // [1 2]"),
    ];
    let contents = read(&zipped(tmp.path(), &files), "QUALITY=1\n");
    assert_eq!(contents.groups[0].title, "Main");
    let quality = contents.field("", "QUALITY").unwrap();
    assert_eq!(
        quality.title, "Quality",
        "the lang file's found ignoring case"
    );
    assert_eq!(quality.value, Value::Text("1".to_owned()));
    assert!(contents.field("", "README").is_none());
}

#[test]
fn packs_without_menus_have_every_option_on_one_page() {
    let tmp = tempfile::tempdir().unwrap();
    let pack = folder(
        tmp.path(),
        &[("shaders/a.glsl", SETTINGS), ("shaders/b.fsh", USES)],
    );
    let contents = read(&pack, "");
    assert_eq!(
        layout(&contents),
        vec![(
            "Options".to_owned(),
            ids(&[
                "SHADOWS",
                "BLOOM",
                "FOG",
                "QUALITY",
                "TONEMAP",
                "shadowMapResolution",
                "sunPathRotation"
            ])
        )]
    );
}

#[test]
fn consts_with_values_are_options() {
    let tmp = tempfile::tempdir().unwrap();
    let pack = folder(tmp.path(), &[("shaders/a.glsl", SETTINGS)]);
    let contents = read(&pack, "");
    let resolution = contents.field("", "shadowMapResolution").unwrap();
    assert_eq!(resolution.default, Some(Value::Text("2048".to_owned())));
    let rotation = contents.field("", "sunPathRotation").unwrap();
    let FieldKind::Choice { choices, .. } = &rotation.kind else {
        panic!("{:?}", rotation.kind)
    };
    assert_eq!(choices.len(), 3);
    assert_eq!(
        rotation.description, None,
        "nothing's left of the comment once its values are taken out"
    );
}

#[test]
fn a_star_puts_the_options_on_no_page_on_that_one() {
    let tmp = tempfile::tempdir().unwrap();
    let pack = folder(
        tmp.path(),
        &[
            ("shaders/a.glsl", SETTINGS),
            ("shaders/b.fsh", USES),
            (
                "shaders/shaders.properties",
                "screen=QUALITY [more]\nscreen.more=*\n",
            ),
        ],
    );
    let contents = read(&pack, "");
    let layout = layout(&contents);
    assert_eq!(layout.len(), 2);
    assert_eq!(layout[1].0, "more");
    assert_eq!(layout[1].1.len(), 6);
}

#[test]
fn a_packs_options_are_found_again_once_it_changes() {
    let tmp = tempfile::tempdir().unwrap();
    let format = ShaderPackConfig::default();
    let path = dest("shaderpacks/Pack.txt");
    let config = toml::Table::new();
    let options = |beside: &Beside| {
        let ctx = ConfigContext::new(&path, &config).with_beside(Some(beside));
        let contents = format.read(&ctx, b"").unwrap();
        layout(&contents)
            .into_iter()
            .flat_map(|(_, ids)| ids)
            .collect::<Vec<_>>()
    };
    let pack = folder(tmp.path(), &[("shaders/a.glsl", "#define A 1 // [1 2]\n")]);
    assert_eq!(options(&pack), ["A"]);
    assert_eq!(options(&pack), ["A"]);
    // A different size, so it's seen even if the time doesn't change
    let pack = folder(tmp.path(), &[("shaders/a.glsl", "#define BB 1 // [1 2]\n")]);
    assert_eq!(options(&pack), ["BB"]);
}

#[test]
fn a_pack_with_no_shaders_folder_cant_be_read() {
    let tmp = tempfile::tempdir().unwrap();
    let pack = folder(tmp.path(), &[("readme.txt", "hi")]);
    let path = dest("shaderpacks/Pack.txt");
    let config = toml::Table::new();
    let ctx = ConfigContext::new(&path, &config).with_beside(Some(&pack));
    let err = ShaderPackConfig::default().read(&ctx, b"").unwrap_err();
    assert!(err.to_string().contains("no shaders folder"), "{err}");
}

#[test]
fn writing_changes_only_the_settings_given_and_keeps_the_rest() {
    let tmp = tempfile::tempdir().unwrap();
    let pack = standard(tmp.path());
    let file = "#Tue Sep 15 00:29:28 EDT 2026\r\nBLOOM=true\r\nQUALITY=4\r\nGONE=1\r\n";
    let written = write(
        &pack,
        file,
        &[
            ("QUALITY", Value::Text("1".to_owned())),
            ("SHADOWS", Value::Bool(false)),
        ],
    );
    assert_eq!(
        written,
        "#Tue Sep 15 00:29:28 EDT 2026\r\nBLOOM=true\r\nQUALITY=1\r\nGONE=1\r\nSHADOWS=false\r\n"
    );
    let contents = read(&pack, &written);
    assert_eq!(
        contents.field("", "SHADOWS").unwrap().value,
        Value::Bool(false)
    );

    let started = ShaderPackConfig::default().new_file().unwrap();
    let written = write(
        &pack,
        std::str::from_utf8(&started).unwrap(),
        &[("FOG", Value::Bool(true))],
    );
    assert_eq!(written, "FOG=true\n");
}

#[test]
fn properties_files_go_on_past_backslashes_and_unescape() {
    let parsed = properties(
        "# comment\n! also\nscreen = A \\\n  B \\  \n C\nkey:value\nspaced  value here\n\
         escaped\\=key = a\\u00e9\\\\\nempty\n",
    );
    let pairs: Vec<(&str, &str)> = parsed
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    assert_eq!(
        pairs,
        [
            ("screen", "A B C"),
            ("key", "value"),
            ("spaced", "value here"),
            ("escaped=key", "aé\\"),
            ("empty", ""),
        ]
    );
}

#[test]
fn formatting_codes_are_left_out_of_names() {
    assert_eq!(plain("§eby §lSixth§rSurge "), "by SixthSurge");
}

/// The standard pack with presets added to its properties, and their names
/// to its lang file.
fn with_presets(dir: &Path) -> Beside {
    let properties = format!(
        "{PROPERTIES}\
profile.LOW = QUALITY:1 !SHADOWS !program.world0/composite1 NOT_THERE:2 QUALITY_TYPO=4
profile.HIGH = profile.LOW QUALITY=4 SHADOWS BLOOM TONEMAP:nope
profile.LOOP = profile.LOOP profile.HIGH sunPathRotation:40.0
profile.NOTHING = NOT_THERE
"
    );
    let lang = format!("{LANG}profile.LOW = §aLow\nprofile.LOW.comment = For slow computers\n");
    folder(
        dir,
        &[
            ("shaders/settings.glsl", SETTINGS),
            ("shaders/world0/composite.fsh", USES),
            ("shaders/shaders.properties", &properties),
            ("shaders/lang/en_US.lang", &lang),
        ],
    )
}

#[test]
fn presets_are_where_the_profile_is_with_what_they_set() {
    let tmp = tempfile::tempdir().unwrap();
    let contents = read(&with_presets(tmp.path()), "");
    assert_eq!(layout(&contents)[0].1, ids(&["QUALITY", "<profile>"]));
    let field = contents.field("", "<profile>").unwrap();
    assert_eq!(field.default, None);
    let FieldKind::Preset { presets } = &field.kind else {
        panic!("{:?}", field.kind);
    };
    let found: Vec<_> = presets
        .iter()
        .map(|p| (p.id.as_str(), p.title.as_str(), p.values.clone()))
        .collect();
    let values = |vs: &[(&str, Value)]| -> BTreeMap<String, Value> {
        vs.iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect()
    };
    let text = |t: &str| Value::Text(t.to_owned());
    // Options the pack hasn't got, or doesn't show, and values it doesn't
    // allow are left out; a preset that sets nothing it can is too.
    let high = values(&[
        ("QUALITY", text("4")),
        ("SHADOWS", Value::Bool(true)),
        ("BLOOM", Value::Bool(true)),
    ]);
    assert_eq!(
        found,
        vec![
            (
                "LOW",
                "Low",
                values(&[("QUALITY", text("1")), ("SHADOWS", Value::Bool(false))])
            ),
            ("HIGH", "HIGH", high.clone()),
            ("LOOP", "LOOP", high),
        ]
    );
    assert_eq!(
        presets[0].description.as_deref(),
        Some("For slow computers")
    );
}

#[test]
fn the_preset_is_the_one_the_options_all_match() {
    let tmp = tempfile::tempdir().unwrap();
    let pack = with_presets(tmp.path());
    let preset = |file: &str| contents_preset(&read(&pack, file));
    // The defaults (QUALITY 2) aren't any of them.
    assert_eq!(preset(""), "");
    assert_eq!(preset("QUALITY=1\nSHADOWS=false\n"), "LOW");
    // What a preset doesn't set can be anything.
    assert_eq!(preset("QUALITY=1\nSHADOWS=false\nFOG=true\n"), "LOW");
    assert_eq!(preset("QUALITY=4\nBLOOM=true\n"), "HIGH");
}

fn contents_preset(contents: &Contents) -> String {
    match &contents.field("", "<profile>").unwrap().value {
        Value::Text(id) => id.clone(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn packs_with_presets_but_no_profile_on_a_page_have_them_first() {
    let tmp = tempfile::tempdir().unwrap();
    let pack = folder(
        tmp.path(),
        &[
            ("shaders/a.glsl", SETTINGS),
            ("shaders/b.fsh", USES),
            (
                "shaders/shaders.properties",
                "screen=QUALITY SHADOWS\nprofile.A=QUALITY:4\n",
            ),
        ],
    );
    let contents = read(&pack, "");
    assert_eq!(
        layout(&contents)[0].1,
        ids(&["<profile>", "QUALITY", "SHADOWS"])
    );
    // Presets aren't settings, so they aren't among the file's values.
    assert!(!contents.values()[""].contains_key("<profile>"));
}

#[test]
fn options_are_named_in_the_users_languages_falling_back_to_english() {
    let tmp = tempfile::tempdir().unwrap();
    let pack = folder(
        tmp.path(),
        &[
            ("shaders/settings.glsl", SETTINGS),
            ("shaders/world0/composite.fsh", USES),
            ("shaders/shaders.properties", PROPERTIES),
            ("shaders/lang/en_US.lang", LANG),
            ("shaders/lang/de_de.lang", "option.QUALITY = Qualität\n"),
            ("shaders/lang/fr_FR.lang", "option.TONEMAP = Tonalité\n"),
        ],
    );
    let path = dest("shaderpacks/Pack.txt");
    let config = toml::Table::new();
    let format = ShaderPackConfig::default();
    let title = |locales: &[&str], id: &str| {
        let locales = locales.iter().map(|l| (*l).to_owned()).collect();
        let ctx = ConfigContext::new(&path, &config)
            .with_beside(Some(&pack))
            .with_locales(locales);
        let contents = format.read(&ctx, b"").unwrap();
        contents.field("", id).unwrap().title.clone()
    };
    let german = ["de-AT", "de", "en-US"];
    assert_eq!(title(&german, "QUALITY"), "Qualität");
    // not in German, so in English
    assert_eq!(title(&german, "TONEMAP"), "Tonemap");
    assert_eq!(
        title(&["fr-CA", "fr", "de", "en-US"], "TONEMAP"),
        "Tonalité"
    );
    assert_eq!(
        title(&["fr-CA", "fr", "de", "en-US"], "QUALITY"),
        "Qualität"
    );
    // what was found for one language isn't kept for another
    assert_eq!(title(&["en-US"], "QUALITY"), "Quality");
}

#[test]
fn a_language_on_its_own_is_its_main_region() {
    let paths = [
        "lang/en_US.lang",
        "lang/pt_BR.lang",
        "lang/pt_pt.lang",
        "lang/zh_cn.lang",
        "lang/zh_TW.lang",
        "lang/sub/de_de.lang",
        "settings.glsl",
    ];
    let files = |locales: &[&str]| {
        let locales: Vec<String> = locales.iter().map(|l| (*l).to_owned()).collect();
        lang_files(paths.into_iter(), &locales)
    };
    assert_eq!(
        files(&["pt", "en-US"]),
        ["lang/pt_pt.lang", "lang/en_US.lang"]
    );
    assert_eq!(
        files(&["pt-BR", "pt", "en-US"]),
        ["lang/pt_BR.lang", "lang/pt_pt.lang", "lang/en_US.lang"]
    );
    assert_eq!(
        files(&["zh-TW", "zh"]),
        ["lang/zh_TW.lang", "lang/zh_cn.lang"]
    );
    assert_eq!(files(&["zh"]), ["lang/zh_cn.lang"]);
    assert_eq!(files(&["de", "en-US"]), ["lang/en_US.lang"]);
    assert!(files(&["ja"]).is_empty());
}
