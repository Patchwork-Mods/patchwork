use std::cmp::Ordering;
use std::collections::BTreeMap;

use patchwork_core::game::GameDef;
use patchwork_core::migration_note::{MigrationContext, MigrationNotes};

use super::Notes;

fn game() -> GameDef {
    toml::from_str(
        r#"
        schema = 1
        id = "minecraft"
        name = "Minecraft"
        [deployer]
        kind = "rules"
        "#,
    )
    .unwrap()
}

fn env(version: &str, loader: &str) -> BTreeMap<String, String> {
    BTreeMap::from([
        ("version".to_owned(), version.to_owned()),
        ("loader".to_owned(), loader.to_owned()),
    ])
}

/// What the hook says about moving from `from` to `to`, with the version
/// ordered as `version` says.
fn notes(
    from: &BTreeMap<String, String>,
    to: &BTreeMap<String, String>,
    version: Option<Ordering>,
) -> Vec<(String, Vec<String>)> {
    let game = game();
    let config = toml::Table::new();
    let ctx = MigrationContext::new(&game, &config, from, to, version);
    Notes
        .notes(&ctx)
        .into_iter()
        .map(|n| (n.message, n.backup))
        .collect()
}

#[test]
fn upgrading_says_nothing() {
    let found = notes(
        &env("1.20.1", "fabric"),
        &env("1.21.1", "fabric"),
        Some(Ordering::Greater),
    );
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn going_back_offers_to_back_up_worlds() {
    let found = notes(
        &env("1.21.1", "fabric"),
        &env("1.20.1", "fabric"),
        Some(Ordering::Less),
    );
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].0.contains("1.20.1"), "{}", found[0].0);
    assert_eq!(found[0].1, ["saves"]);
}

#[test]
fn versions_that_cant_be_ordered_say_nothing() {
    let found = notes(&env("24w10a", "fabric"), &env("1.20.1", "fabric"), None);
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn leaving_a_loader_offers_to_back_up_worlds() {
    let to_forge = notes(&env("1.20.1", "fabric"), &env("1.20.1", "forge"), None);
    assert_eq!(to_forge.len(), 1, "{to_forge:?}");
    assert!(to_forge[0].0.contains("forge"), "{}", to_forge[0].0);
    assert_eq!(to_forge[0].1, ["saves"]);

    let to_vanilla = notes(&env("1.20.1", "fabric"), &env("1.20.1", "vanilla"), None);
    assert_eq!(to_vanilla.len(), 1, "{to_vanilla:?}");
    assert_ne!(to_vanilla[0].0, to_forge[0].0);
}

#[test]
fn adding_a_loader_says_nothing() {
    let found = notes(&env("1.20.1", "vanilla"), &env("1.20.1", "fabric"), None);
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn going_back_and_switching_loader_says_both() {
    let found = notes(
        &env("1.21.1", "forge"),
        &env("1.20.1", "neoforge"),
        Some(Ordering::Less),
    );
    assert_eq!(found.len(), 2, "{found:?}");
}
