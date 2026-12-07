use std::path::Path;

use super::*;

static TEST: Catalog = &[
    (
        DEFAULT,
        "hello = Hello, { $name }!\nlower = Open { LOWER($name) }\nmods = { $count ->\n    [one] One mod\n   *[other] { $count } mods\n}\nonly-english = Only in English\n",
    ),
    (
        "de",
        "hello = Hallo, { $name }!\nmods = { $count ->\n    [one] Ein Mod\n   *[other] { $count } Mods\n}\n",
    ),
];

fn chain(langs: &[&str]) -> Chain {
    Chain {
        languages: langs.iter().map(|l| l.to_string()).collect(),
        pseudo: false,
    }
}

fn args(pairs: &[(&'static str, FluentValue<'static>)]) -> FluentArgs<'static> {
    let mut args = FluentArgs::new();
    for (k, v) in pairs {
        args.set(*k, v.clone());
    }
    args
}

#[test]
fn falls_back_a_message_at_a_time() {
    let l = Localizer::new(TEST, &chain(&["de", DEFAULT]));
    let name = args(&[("name", "Ana".into())]);
    assert_eq!(l.format("hello", Some(&name)), "Hallo, Ana!");
    assert_eq!(l.format("only-english", None), "Only in English");
    assert_eq!(l.format("nowhere", None), "nowhere");
}

#[test]
fn plurals_follow_the_language() {
    let l = Localizer::new(TEST, &Chain::default());
    assert_eq!(
        l.format("mods", Some(&args(&[("count", 1.into())]))),
        "One mod"
    );
    assert_eq!(
        l.format("mods", Some(&args(&[("count", 3.into())]))),
        "3 mods"
    );
    let l = Localizer::new(TEST, &chain(&["de", DEFAULT]));
    assert_eq!(
        l.format("mods", Some(&args(&[("count", 1.into())]))),
        "Ein Mod"
    );
}

#[test]
fn lower_case_names() {
    let l = Localizer::new(TEST, &Chain::default());
    let name = args(&[("name", "Load Order".into())]);
    assert_eq!(l.format("lower", Some(&name)), "Open load order");
}

#[test]
fn no_isolation_marks() {
    let l = Localizer::new(TEST, &Chain::default());
    let text = l.format("hello", Some(&args(&[("name", "Ana".into())])));
    assert!(!text.contains(['\u{2068}', '\u{2069}']), "{text:?}");
}

#[test]
fn negotiates_languages() {
    let available = languages(TEST);
    assert_eq!(available, [DEFAULT, "de"]);
    let langs = |wanted: &[&str]| {
        let wanted: Vec<String> = wanted.iter().map(|s| s.to_string()).collect();
        Chain::negotiate(&wanted, &available).languages
    };
    assert_eq!(langs(&["de-AT"]), ["de", DEFAULT]);
    assert_eq!(langs(&["de_DE.UTF-8"]), ["de", DEFAULT]);
    assert_eq!(langs(&["fr", "de"]), ["de", DEFAULT]);
    assert_eq!(langs(&["en-GB"]), [DEFAULT]);
    assert_eq!(langs(&["C"]), [DEFAULT]);
    assert_eq!(langs(&[]), [DEFAULT]);
    let pseudo = Chain::new(Some(PSEUDO), &available);
    assert!(pseudo.pseudo);
    assert_eq!(pseudo.languages, [DEFAULT]);
}

#[test]
fn pseudo_language() {
    assert_eq!(pseudo("Add mods"), "ȦȦḓḓ ḿǿǿḓş");
    let l = Localizer::new(
        TEST,
        &Chain {
            pseudo: true,
            ..Chain::default()
        },
    );
    // what's put in isn't changed, only the message's own text
    let text = l.format("hello", Some(&args(&[("name", "Ana".into())])));
    assert_eq!(text, "[Ħḗḗŀŀǿǿ, Ana!]");
}

#[test]
fn english_until_set() {
    // nothing in core's tests sets a language
    assert_eq!(current(), Chain::default());
    assert_eq!(tr!("nowhere"), "nowhere");
}

#[test]
fn saves_the_language_beside_other_preferences() {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::rooted(dir.path());
    assert_eq!(saved(&paths).unwrap(), None);
    std::fs::create_dir_all(&paths.config).unwrap();
    std::fs::write(paths.config.join("app.toml"), "later = 1\n").unwrap();
    save(&paths, Some("de")).unwrap();
    assert_eq!(saved(&paths).unwrap().as_deref(), Some("de"));
    save(&paths, None).unwrap();
    assert_eq!(saved(&paths).unwrap(), None);
    let text = std::fs::read_to_string(paths.config.join("app.toml")).unwrap();
    assert!(text.contains("later = 1"), "{text}");
}

#[test]
fn checks_catalogs() {
    assert_eq!(check(TEST), Vec::<String>::new());
    static BAD: Catalog = &[(DEFAULT, "a = A\na = again\nb = {\n"), ("de", "c = C\n")];
    let problems = check(BAD);
    assert!(
        problems.iter().any(|p| p.contains("`a` is there twice")),
        "{problems:?}"
    );
    assert!(
        problems.iter().any(|p| p.contains("line 3")),
        "{problems:?}"
    );
    assert!(
        problems
            .iter()
            .any(|p| p.contains("de: `c` isn't in en-US")),
        "{problems:?}"
    );
}

#[test]
fn finds_used_ids() {
    let source = r#"tr!("one") + tr!("two", n = 1); xtr!("no"); t("three"); set("no")
    /// tr!("commented")"#;
    assert_eq!(used_ids(source, "tr!("), ["one", "two"]);
    assert_eq!(used_ids(source, "t("), ["three"]);
}

#[test]
fn core_messages_are_there() {
    assert_eq!(check(CORE), Vec::<String>::new());
    let ids = ids(CORE);
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut missing = Vec::new();
    for entry in walkdir::WalkDir::new(crates)
        .into_iter()
        .filter_entry(|e| e.file_name() != "target")
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().is_some_and(|x| x == "rs"))
    {
        let source = std::fs::read_to_string(entry.path()).unwrap();
        for id in used_ids(&source, "tr!(") {
            if !ids.iter().any(|i| i == id) && !entry.path().ends_with("src/i18n/tests.rs") {
                missing.push(format!("{}: {id}", entry.path().display()));
            }
        }
    }
    assert_eq!(
        missing,
        Vec::<String>::new(),
        "messages core.ftl hasn't got"
    );
}

#[test]
fn lists_names() {
    let names = ["A", "B", "C", "D"];
    assert_eq!(and_list::<&str>(&[]), "");
    assert_eq!(and_list(&names[..1]), "A");
    assert_eq!(and_list(&names[..2]), "A and B");
    assert_eq!(and_list(&names[..3]), "A, B and C");
    assert_eq!(and_list(&names), "A, B, C and D");
    assert_eq!(or_list(&names[..3]), "A, B or C");
    assert_eq!(and_list_more(&names, 4), "A, B, C and D");
    assert_eq!(and_list_more(&names, 2), "A, B and 2 more");
    // they're asked for by a name put together, which the test that the
    // code's ids are there doesn't see
    let ids = ids(CORE);
    for id in ["list-separator", "list-and-more"] {
        assert!(ids.iter().any(|i| i == id), "{id}");
    }
    for kind in ["and", "or"] {
        for part in ["pair", "start", "middle", "end"] {
            let id = format!("list-{kind}-{part}");
            assert!(ids.contains(&id), "{id}");
        }
    }
}

#[test]
fn says_how_many_deployed_files_changed() {
    let say = |missing: usize, changed: usize| {
        let text = tr!("issue-files-changed", missing = missing, changed = changed);
        text[..text.find(", most likely").unwrap()].to_owned()
    };
    assert_eq!(say(1, 0), "1 file patchwork deployed is missing");
    assert_eq!(say(3, 0), "3 files patchwork deployed are missing");
    assert_eq!(say(0, 1), "1 file patchwork deployed has been replaced");
    assert_eq!(say(0, 2), "2 files patchwork deployed have been replaced");
    assert_eq!(
        say(1, 2),
        "1 file patchwork deployed is missing and 2 replaced"
    );
    assert_eq!(
        say(2, 1),
        "2 files patchwork deployed are missing and 1 replaced"
    );
}

#[test]
fn ids_asked_for_by_name_are_there() {
    // passed to tr! as a variable, which core_messages_are_there doesn't see
    let ids = ids(CORE);
    for id in ["field-int", "field-float"] {
        assert!(ids.iter().any(|i| i == id), "{id}");
    }
}

#[test]
fn selectors_pick_the_right_wording() {
    assert_eq!(
        tr!("keep-deployed", profile = "Main", count = 0),
        "Main was deployed again"
    );
    assert_eq!(
        tr!("keep-deployed", profile = "Main", count = 2),
        "Main was deployed with 2 updates"
    );
    assert_eq!(
        tr!("steam-once-title", named = "no", game = ""),
        "Start the game from Steam once"
    );
    assert_eq!(
        tr!(
            "checkpoint-changed",
            what = "set",
            name = "Shaders",
            redo = "undo"
        ),
        "the folder Shaders has changed since, so that can't be undone"
    );
    assert_eq!(
        tr!("field-int", range = "min", min = "1", max = ""),
        "a whole number of at least 1"
    );
    let text = tr!(
        "sets-changed-detail",
        count = 2,
        names = "A and B",
        profile = "Main",
        deploy = 3,
        copied = "mixed"
    );
    assert!(
        text.starts_with("A and B changed since deploy #3. Putting them back"),
        "{text}"
    );
    assert!(
        text.contains("(or, for those included just for you"),
        "{text}"
    );
    assert_eq!(
        tr!(
            "action-unknown-entries",
            action = "Sort",
            list = "Load Order",
            names = "x"
        ),
        "Sort named what isn't in load order: x"
    );
}
