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
        wanted: Vec::new(),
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
fn locales_are_what_the_user_asked_for_even_without_text_in_it() {
    let available = languages(TEST);
    let locales = |wanted: &[&str]| {
        let wanted: Vec<String> = wanted.iter().map(|s| s.to_string()).collect();
        Chain::negotiate(&wanted, &available).locales()
    };
    assert_eq!(
        locales(&["fr_FR.UTF-8", "de"]),
        ["fr-FR", "fr", "de", DEFAULT]
    );
    assert_eq!(locales(&["en-US"]), [DEFAULT, "en"]);
    assert_eq!(
        locales(&["zh-Hans-CN"]),
        ["zh-Hans-CN", "zh-CN", "zh", DEFAULT]
    );
    assert_eq!(locales(&["C"]), [DEFAULT]);
    assert_eq!(Chain::default().locales(), [DEFAULT]);
    assert_eq!(Chain::new(Some(PSEUDO), &available).locales(), [DEFAULT]);
    assert_eq!(locales(&[]), [DEFAULT]);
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

/// The ids in the English Fluent files under `dir`
/// (`<dir>/locales/en-US/*.ftl`), or `None` if it hasn't any.
fn crate_ids(dir: &Path) -> Option<Vec<String>> {
    let files = std::fs::read_dir(dir.join("locales").join(DEFAULT)).ok()?;
    let mut ids = Vec::new();
    for file in files.filter_map(|e| e.ok()) {
        if file.path().extension().is_some_and(|x| x == "ftl") {
            let source: &'static str = std::fs::read_to_string(file.path()).unwrap().leak();
            let catalog: Catalog = Box::leak(Box::new([(DEFAULT, source)]));
            assert_eq!(
                check(catalog),
                Vec::<String>::new(),
                "{}",
                file.path().display()
            );
            ids.extend(self::ids(catalog));
        }
    }
    Some(ids)
}

#[test]
fn messages_are_there() {
    // a crate with Fluent files of its own asks for its messages with a
    // `tr!` of its own (see `tr!`'s docs), and core's with
    // `patchwork_core::tr!`; one without asks for core's
    assert_eq!(check(CORE), Vec::<String>::new());
    let core = ids(CORE);
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut missing = Vec::new();
    for dir in std::fs::read_dir(crates).unwrap().filter_map(|e| e.ok()) {
        let own = crate_ids(&dir.path());
        for entry in walkdir::WalkDir::new(dir.path())
            .into_iter()
            .filter_entry(|e| e.file_name() != "target")
            .filter_map(|e| e.ok())
            .filter(|e| e.path().extension().is_some_and(|x| x == "rs"))
            .filter(|e| !e.path().ends_with("src/i18n/tests.rs"))
        {
            let source = std::fs::read_to_string(entry.path()).unwrap();
            let cores = used_ids(&source, "patchwork_core::tr!(");
            for id in used_ids(&source, "tr!(") {
                let ids = match &own {
                    Some(own) if !cores.contains(&id) => own,
                    _ => &core,
                };
                if !ids.iter().any(|i| i == id) {
                    missing.push(format!("{}: {id}", entry.path().display()));
                }
            }
        }
    }
    assert_eq!(missing, Vec::<String>::new(), "messages that aren't there");
}

#[test]
fn crates_have_their_own_messages() {
    static OWN: Catalog = &[(DEFAULT, "own = Own { $n }\n")];
    assert_eq!(tr!(in OWN; "own", n = 1), "Own 1");
    // each catalog has only its own
    assert_eq!(tr!(in OWN; "list-separator"), "list-separator");
    assert_eq!(tr!("own"), "own");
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

#[test]
fn text_from_elsewhere_is_used_when_no_language_has_it() {
    let l = Localizer::new(TEST, &chain(&["de", DEFAULT]));
    assert_eq!(l.format_or("only-english", "unused"), "Only in English");
    assert_eq!(l.format_or("nowhere", "Resource pack"), "Resource pack");
    let pseudo = Localizer::new(TEST, &Chain::new(Some(PSEUDO), &[]));
    assert_eq!(pseudo.format_or("nowhere", "Pack"), "[Ƥȧȧƈķ]");
}
