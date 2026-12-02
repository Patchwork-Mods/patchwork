use std::cmp::Ordering::{Equal, Greater, Less};

use super::*;

#[test]
fn orders_dotted_numbers() {
    assert_eq!(compare("5.4.2100", "5.4.21"), Some(Greater));
    assert_eq!(compare("1.2", "1.2.0"), Some(Equal));
    assert_eq!(compare("1.9", "1.10"), Some(Less));
}

#[test]
fn leaves_out_prefixes_and_build_metadata() {
    assert_eq!(compare("v1.2", "1.10"), Some(Less));
    assert_eq!(compare("V1.2", "1.2.0"), Some(Equal));
    assert_eq!(compare("release-2", "v2.0"), Some(Equal));
    assert_eq!(compare("Version 1.3", "1.2"), Some(Greater));
    assert_eq!(compare("1.2.0+build.7", "1.2.0"), Some(Equal));
    assert_eq!(compare(" 1.2 ", "1.2"), Some(Equal));
}

#[test]
fn pre_releases_come_before_the_release() {
    assert_eq!(compare("1.2.0-beta", "1.2.0"), Some(Less));
    assert_eq!(compare("1.2.0-beta.2", "1.2.0-beta.10"), Some(Less));
    assert_eq!(compare("1.2.0-alpha", "1.2.0-beta"), Some(Less));
    assert_eq!(compare("1.2.0-rc.1", "1.1.9"), Some(Greater));
    assert_eq!(compare("26.2-rc-1", "26.2-rc-2"), Some(Less));
    assert_eq!(compare("1.0.0-beta", "1.0.0-beta.1"), Some(Less));
}

#[test]
fn some_versions_cant_be_ordered() {
    assert_eq!(compare("5.2SE", "5.1"), None);
    // which of the numbers is the version can't be told without hints
    assert_eq!(compare("1.21-0.8", "1.21-0.9"), None);
    assert_eq!(compare("24w14a", "1.20"), None);
    assert_eq!(compare("beta", "1.0"), None);
    assert_eq!(compare("1..2", "1.2"), None);
    // but they're still the same as themselves
    assert_eq!(compare("5.2SE", "5.2se"), Some(Equal));
    assert_eq!(compare("beta", "beta"), Some(Equal));
}

#[test]
fn reads_the_parts() {
    let v = parse("v1.6.1170-beta.2+abc").unwrap();
    assert_eq!(v.numbers, [1, 6, 1170]);
    assert_eq!(v.pre, ["beta", "2"]);
    assert!(v.starts_with(&[1, 6]));
    assert!(!v.starts_with(&[1, 5]));
}

#[test]
fn orders_versions_with_more_around_them() {
    assert_eq!(compare("mc1.21-0.8", "mc1.21-0.9"), Some(Less));
    assert_eq!(
        compare("mc1.21.1-0.15.4-fabric", "mc1.21.1-0.16.0-fabric"),
        Some(Less)
    );
    assert_eq!(
        compare("1.18.4+1.21.1-fabric", "1.18.10+1.21.1-fabric"),
        Some(Less)
    );
    // only if what's around them is the same
    assert_eq!(compare("mc1.21-0.8", "mc1.20-0.9"), None);
    assert_eq!(compare("mc1.21-0.8", "mc1.20-0.8"), None);
}

fn hints(game_versions: &[&str], tags: &[&str]) -> Hints {
    Hints {
        game_versions: game_versions
            .iter()
            .map(|v| crate::compat::GameVersions::try_from(vec![v.to_string()]).unwrap())
            .collect(),
        tags: tags.iter().map(|t| t.to_string()).collect(),
    }
}

fn parts(version: &str, pre: Option<&str>, game: &[&str], tags: &[&str], rest: &[&str]) -> Parts {
    let strings = |s: &[&str]| s.iter().map(|s| s.to_string()).collect();
    Parts {
        version: Some(version.to_owned()),
        pre: pre.map(str::to_owned),
        game: strings(game),
        tags: strings(tags),
        rest: strings(rest),
    }
}

#[test]
fn splits_out_game_versions_and_loaders() {
    let loaders = ["fabric", "quilt", "forge", "neoforge"];
    let h = |game: &[&str]| hints(game, &loaders);
    let cases = [
        (
            "1.18.4+1.21.1-fabric",
            h(&["1.21.1"]),
            parts("1.18.4", None, &["1.21.1"], &["fabric"], &[]),
        ),
        (
            "mc1.21.1-0.15.4-fabric",
            h(&["1.21.1"]),
            parts("0.15.4", None, &["1.21.1"], &["fabric"], &[]),
        ),
        (
            "11.0.5",
            h(&["1.21.1"]),
            parts("11.0.5", None, &[], &[], &[]),
        ),
        (
            "0.4.0-alpha0.3.0+1.21.1",
            h(&["1.21.1"]),
            parts("0.4.0", Some("alpha0.3.0"), &["1.21.1"], &[], &[]),
        ),
        (
            "fabric-0.92.2+1.20.1",
            h(&["1.20.1"]),
            parts("0.92.2", None, &["1.20.1"], &["fabric"], &[]),
        ),
        (
            "1.21.1-21.1.77",
            h(&["1.21.1"]),
            parts("21.1.77", None, &["1.21.1"], &[], &[]),
        ),
        (
            "3.0.0-beta.1+mc1.20.4",
            h(&["1.20.4"]),
            parts("3.0.0", Some("beta.1"), &["1.20.4"], &[], &[]),
        ),
        (
            "forge-1.20.1-47.1.0",
            h(&["1.20.1"]),
            parts("47.1.0", None, &["1.20.1"], &["forge"], &[]),
        ),
        (
            "v2.1.3-1.20.x",
            h(&[]),
            parts("2.1.3", None, &["1.20.x"], &[], &[]),
        ),
        (
            "26.2-rc-1",
            h(&[]),
            parts("26.2", Some("rc-1"), &[], &[], &[]),
        ),
        // a mod numbered after the game is still the mod's version
        (
            "1.21.1",
            h(&["1.21.1"]),
            parts("1.21.1", None, &[], &[], &[]),
        ),
        (
            "1.0.0-NeoForge",
            h(&[]),
            parts("1.0.0", None, &[], &["NeoForge"], &[]),
        ),
    ];
    for (text, hints, want) in cases {
        assert_eq!(split(text, &hints), want, "{text}");
    }
}

#[test]
fn splits_without_hints_as_far_as_it_can() {
    let none = Hints::default();
    assert_eq!(
        split("mc1.21.1-0.15.4-fabric", &none),
        parts("0.15.4", None, &[], &[], &["mc1.21.1", "fabric"])
    );
    assert_eq!(
        split("1.18.4+1.21.1-fabric", &none),
        parts("1.18.4", None, &[], &[], &["1.21.1", "fabric"])
    );
    let unreadable = split("24w14a", &none);
    assert_eq!(unreadable.version, None);
    assert_eq!(unreadable.short(), None);
    assert_eq!(unreadable.rest, ["24w14a"]);
    assert_eq!(split("5.2SE", &none).version, None);
}

#[test]
fn short_is_the_version_and_pre_release() {
    let p = split("0.4.0-alpha0.3.0+1.21.1", &Hints::default());
    assert_eq!(p.short().as_deref(), Some("0.4.0-alpha0.3.0"));
}
