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
        names: Vec::new(),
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

#[test]
fn leaves_out_names_brackets_and_file_extensions() {
    let loaders = ["fabric", "quilt", "forge", "neoforge"];
    let h = |names: &[&str]| {
        hints(&["1.21.1", "1.21", "1.20.1"], &loaders).with_names(names.iter().copied())
    };
    let cases: [(&str, &[&str], Parts); 14] = [
        (
            "[NeoForge 1.21.1] Sodium 0.6.0",
            &["Sodium"],
            parts("0.6.0", None, &["1.21.1"], &["NeoForge"], &[]),
        ),
        (
            "jei-1.21.1-neoforge-19.21.0.247.jar",
            &["Just Enough Items (JEI)"],
            parts("19.21.0.247", None, &["1.21.1"], &["neoforge"], &[]),
        ),
        (
            "Create 0.5.1f for mc1.20.1",
            &["Create"],
            parts("0.5.1f", None, &["1.20.1"], &[], &[]),
        ),
        (
            "create-1.20.1-0.5.1.f.jar",
            &["Create"],
            parts("0.5.1.f", None, &["1.20.1"], &[], &[]),
        ),
        (
            "Mouse Tweaks 2.26.1 (NeoForge 1.21)",
            &["Mouse Tweaks"],
            parts("2.26.1", None, &["1.21"], &["NeoForge"], &[]),
        ),
        (
            "[1.21.1] Fabric API 0.115.0+1.21.1",
            &["Fabric API"],
            parts("0.115.0", None, &["1.21.1"], &[], &[]),
        ),
        (
            "[NeoForge 1.21.1] v13.0.8",
            &["Architectury API"],
            parts("13.0.8", None, &["1.21.1"], &["NeoForge"], &[]),
        ),
        (
            "Xaero's Minimap 24.5.0 for Fabric 1.21",
            &["Xaero's Minimap"],
            parts("24.5.0", None, &["1.21"], &["Fabric"], &[]),
        ),
        (
            "Xaeros_Minimap_24.5.0_Fabric_1.21.jar",
            &["Xaero's Minimap", "xaeros-minimap"],
            parts("24.5.0", None, &["1.21"], &["Fabric"], &[]),
        ),
        (
            "Terralith_1.21_v2.5.4.jar",
            &["Terralith"],
            parts("2.5.4", None, &["1.21"], &[], &[]),
        ),
        (
            "ferritecore-7.0.2-neoforge.jar",
            &["FerriteCore"],
            parts("7.0.2", None, &[], &["neoforge"], &[]),
        ),
        (
            "emi-1.1.18+1.21.1+neoforge.jar",
            &["EMI"],
            parts("1.1.18", None, &["1.21.1"], &["neoforge"], &[]),
        ),
        (
            "Iris 1.8.1 for Minecraft 1.21.1",
            &["Iris Shaders", "Minecraft"],
            parts("1.8.1", None, &["1.21.1"], &[], &[]),
        ),
        (
            "Mekanism-1.21.1-10.7.7.64.jar",
            &["Mekanism"],
            parts("10.7.7.64", None, &["1.21.1"], &[], &[]),
        ),
    ];
    for (text, names, want) in cases {
        assert_eq!(split(text, &h(names)), want, "{text}");
    }
}

#[test]
fn names_dont_take_numbers_or_wildcards() {
    // a mod called `2048` still has its version found
    let h = Hints::default().with_names(["2048"]);
    let p = split("2048 1.4.0", &h);
    assert_eq!(p.short().as_deref(), Some("1.4.0"));
    assert_eq!(p.rest, ["2048"]);
    assert_eq!(split("1.20.x-3.1.0", &h).game, ["1.20.x"]);
}
