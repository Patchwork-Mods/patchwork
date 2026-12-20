use super::*;
use crate::hash::ContentHash;
use crate::lock::mod_key;
use crate::source::{ArtifactFormat, ArtifactLocation};

fn profile_mod(id: &str) -> ProfileMod {
    ProfileMod {
        kind: None,
        name: id.to_owned(),
        source: "thunderstore".to_owned(),
        id: id.to_owned(),
        version: None,
        enabled: true,
        priority: 0,
        game_versions: None,
        ext: Default::default(),
        replaces: Vec::new(),
        seen: None,
        ignore_updates: false,
        channel: None,
        ignores: Vec::new(),
        edits: Default::default(),
        folder: None,
    }
}

fn locked(id: &str, version: &str, deps: &[&str]) -> LockedMod {
    LockedMod {
        name: id.to_owned(),
        source: "thunderstore".to_owned(),
        id: id.to_owned(),
        requested: None,
        version: Some(version.to_owned()),
        hash: ContentHash::of(format!("{id} {version}").as_bytes()),
        format: ArtifactFormat::Archive,
        artifact: ArtifactLocation::Url {
            url: format!("https://example.com/{id}-{version}.zip"),
        },
        dependencies: deps.iter().map(|d| mod_key("thunderstore", d)).collect(),
        soft_dependencies: Vec::new(),
        incompatible: Default::default(),
        requires: BTreeMap::new(),
        game_versions: None,
        env: Default::default(),
        kind: None,
        replaced: Default::default(),
        without: Vec::new(),
        added: Vec::new(),
    }
}

/// A machine with its own copy of the profile, and its own copy of the
/// synced entries, each with the time it was written.
struct Machine {
    profile: Profile,
    lock: Option<Lockfile>,
    base: Entries,
    replica: BTreeMap<String, (u64, Vec<u8>)>,
}

impl Machine {
    fn new(profile: Profile, lock: Option<Lockfile>) -> Self {
        Self {
            profile,
            lock,
            base: Entries::new(),
            replica: BTreeMap::new(),
        }
    }

    fn entries(&self) -> Entries {
        to_entries(&self.profile, self.lock.as_ref())
    }

    /// Writes what's changed since the last sync to its replica.
    fn publish(&mut self, clock: &mut u64) {
        for (k, v) in changes(&self.base, &self.entries()) {
            *clock += 1;
            self.replica.insert(k, (*clock, v));
        }
    }

    /// Takes what its replica says, as the newest value of each key.
    fn adopt(&mut self) {
        let entries: Entries = self
            .replica
            .iter()
            .map(|(k, (_, v))| (k.clone(), v.clone()))
            .collect();
        let synced = from_entries(&entries).unwrap();
        self.profile = synced.profile;
        self.lock = synced.lock;
        self.base = entries;
    }

    fn names(&self) -> Vec<&str> {
        self.profile.mods.iter().map(|m| m.name.as_str()).collect()
    }

    fn locked(&self) -> Vec<String> {
        let mut keys: Vec<String> = self
            .lock
            .iter()
            .flat_map(|l| &l.mods)
            .map(|m| m.key())
            .collect();
        keys.sort();
        keys
    }
}

/// Last write wins for each key, in both directions, like iroh-docs.
fn merge(a: &mut Machine, b: &mut Machine) {
    for (k, (t, v)) in b.replica.clone() {
        if a.replica.get(&k).is_none_or(|(at, _)| *at < t) {
            a.replica.insert(k, (t, v));
        }
    }
    b.replica = a.replica.clone();
}

/// Two machines with the same profile of mods `ids`, all synced.
fn pair(ids: &[&str]) -> (Machine, Machine, u64) {
    let mut profile = Profile::new("my-game", "default");
    profile.mods = ids.iter().map(|id| profile_mod(id)).collect();
    let lock = Lockfile {
        schema: LOCK_SCHEMA,
        game: LockedGame {
            env: Default::default(),
            id: "my-game".to_owned(),
        },
        mods: ids.iter().map(|id| locked(id, "1.0.0", &[])).collect(),
    };
    let mut a = Machine::new(profile, Some(lock));
    let mut clock = 0;
    a.publish(&mut clock);
    a.adopt();
    let mut b = Machine::new(Profile::new("other", "other"), None);
    merge(&mut a, &mut b);
    b.adopt();
    (a, b, clock)
}

/// Each publishes, they sync, and each takes the result.
fn sync(a: &mut Machine, b: &mut Machine, clock: &mut u64) {
    a.publish(clock);
    b.publish(clock);
    merge(a, b);
    a.adopt();
    b.adopt();
}

#[test]
fn a_profile_survives_the_trip() {
    let mut profile = Profile::new("my-game", "default");
    profile.hidden_tags = vec!["library".to_owned()];
    profile.shown_tags = vec!["magic".to_owned()];
    profile.env = BTreeMap::from([("loader".to_owned(), "quilt".to_owned())]);
    profile.mods = vec![profile_mod("B"), profile_mod("A")];
    profile.mods[1].enabled = false;
    profile.mods[1].version = Some("1.0.0".to_owned());
    profile
        .ext
        .insert("names".to_owned(), table("v = 1\nnames = [\"a\"]"));
    profile.mods[0].ext.insert(
        "picks".to_owned(),
        table("v = 2\nwhen = 1979-05-27T07:32:00Z"),
    );
    let lock = Lockfile {
        schema: LOCK_SCHEMA,
        game: LockedGame {
            env: profile.env.clone(),
            id: "my-game".to_owned(),
        },
        mods: vec![
            locked("B", "2.0.0", &["Lib"]),
            locked("A", "1.0.0", &[]),
            locked("Lib", "1.0.0", &[]),
        ],
    };
    let entries = to_entries(&profile, Some(&lock));
    let synced = from_entries(&entries).unwrap();
    assert_eq!(synced.profile.id, profile.id);
    assert_eq!(synced.profile.name, "default");
    assert_eq!(synced.profile.game, "my-game");
    assert_eq!(synced.profile.hidden_tags, profile.hidden_tags);
    assert_eq!(synced.profile.shown_tags, profile.shown_tags);
    assert_eq!(synced.profile.mods, profile.mods);
    assert_eq!(synced.profile.env, profile.env);
    assert_eq!(synced.profile.ext, profile.ext);
    let back = synced.lock.unwrap();
    assert_eq!(back.game.env, lock.game.env);
    assert_eq!(
        serde_json::to_value(&back.mods).unwrap(),
        serde_json::to_value(&lock.mods).unwrap()
    );
    // and nothing needs writing again
    assert!(changes(&entries, &to_entries(&synced.profile, Some(&back))).is_empty());
}

fn table(text: &str) -> toml::Table {
    toml::from_str(text).unwrap()
}

#[test]
fn different_extensions_changed_at_once_both_survive() {
    let (mut a, mut b, mut clock) = pair(&["One"]);
    a.profile
        .ext
        .insert("first".to_owned(), table("v = 1\nx = 1"));
    b.profile
        .ext
        .insert("second".to_owned(), table("v = 1\ny = 2"));
    sync(&mut a, &mut b, &mut clock);
    for m in [&a, &b] {
        assert_eq!(
            m.profile.ext.keys().collect::<Vec<_>>(),
            ["first", "second"]
        );
    }

    // and one's state going away goes away everywhere
    a.profile.ext.remove("first");
    sync(&mut a, &mut b, &mut clock);
    for m in [&a, &b] {
        assert_eq!(m.profile.ext.keys().collect::<Vec<_>>(), ["second"]);
    }
}

#[test]
fn settings_changed_in_different_config_files_at_once_both_survive() {
    use crate::options::Value;

    let (mut a, mut b, mut clock) = pair(&["One"]);
    let edits = |n: i64| {
        BTreeMap::from([(
            "General".to_owned(),
            BTreeMap::from([("Speed".to_owned(), Value::Int(n))]),
        )])
    };
    let one: crate::deploy::Dest = "BepInEx/config/one.cfg".parse().unwrap();
    let two: crate::deploy::Dest = "appdata:two.cfg".parse().unwrap();
    a.profile.config.insert(one.clone(), edits(1));
    b.profile.config.insert(two.clone(), edits(2));
    sync(&mut a, &mut b, &mut clock);
    for m in [&a, &b] {
        assert_eq!(m.profile.config.len(), 2);
        assert_eq!(m.profile.config[&one], edits(1));
        assert_eq!(m.profile.config[&two], edits(2));
    }

    // and forgetting a file's settings forgets them everywhere
    a.profile.config.remove(&one);
    sync(&mut a, &mut b, &mut clock);
    for m in [&a, &b] {
        assert_eq!(m.profile.config.keys().collect::<Vec<_>>(), [&two]);
    }
}

#[test]
fn accepted_requirements_survive_the_trip_and_their_removal() {
    use crate::source::VersionReq;

    let (mut a, mut b, mut clock) = pair(&["One", "Two"]);
    let accepted =
        |v: &str| BTreeMap::from([("test:lib".to_owned(), VersionReq::Exact(v.to_owned()))]);
    a.profile
        .accepts
        .insert("test:One".to_owned(), accepted("1.0"));
    b.profile
        .accepts
        .insert("test:Two".to_owned(), accepted("2.0"));
    sync(&mut a, &mut b, &mut clock);
    for m in [&a, &b] {
        assert_eq!(m.profile.accepts["test:One"], accepted("1.0"));
        assert_eq!(m.profile.accepts["test:Two"], accepted("2.0"));
    }

    a.profile.accepts.remove("test:One");
    sync(&mut a, &mut b, &mut clock);
    for m in [&a, &b] {
        assert_eq!(m.profile.accepts.keys().collect::<Vec<_>>(), ["test:Two"]);
    }
}

#[test]
fn dependencies_added_survive_the_trip_and_their_removal() {
    let (mut a, mut b, mut clock) = pair(&["One"]);
    let with = std::collections::BTreeSet::from(["test:lib".to_owned()]);
    a.profile.with.insert("test:One".to_owned(), with.clone());
    sync(&mut a, &mut b, &mut clock);
    assert_eq!(b.profile.with["test:One"], with);

    b.profile.with.clear();
    sync(&mut a, &mut b, &mut clock);
    for m in [&a, &b] {
        assert!(m.profile.with.is_empty());
    }
}

#[test]
fn what_mods_dont_need_survives_the_trip_and_its_removal() {
    let (mut a, mut b, mut clock) = pair(&["One"]);
    let ids = std::collections::BTreeSet::from(["irons_lib".to_owned()]);
    a.profile
        .not_needed
        .insert("test:One".to_owned(), ids.clone());
    sync(&mut a, &mut b, &mut clock);
    assert_eq!(b.profile.not_needed["test:One"], ids);

    b.profile.not_needed.clear();
    sync(&mut a, &mut b, &mut clock);
    for m in [&a, &b] {
        assert!(m.profile.not_needed.is_empty());
    }
}

#[test]
fn dependencies_gone_without_survive_the_trip_and_their_removal() {
    let (mut a, mut b, mut clock) = pair(&["One"]);
    let without = std::collections::BTreeSet::from(["test:lib".to_owned()]);
    a.profile
        .without
        .insert("test:One".to_owned(), without.clone());
    sync(&mut a, &mut b, &mut clock);
    assert_eq!(b.profile.without["test:One"], without);

    b.profile.without.clear();
    sync(&mut a, &mut b, &mut clock);
    for m in [&a, &b] {
        assert!(m.profile.without.is_empty());
    }
}

#[test]
fn dependencies_turned_off_survive_the_trip_and_being_turned_on() {
    let (mut a, mut b, mut clock) = pair(&["One"]);
    a.profile
        .disabled_dependencies
        .insert("test:lib".to_owned());
    a.profile
        .disabled_dependencies
        .insert("test:other".to_owned());
    sync(&mut a, &mut b, &mut clock);
    assert_eq!(
        b.profile.disabled_dependencies,
        a.profile.disabled_dependencies
    );

    b.profile.disabled_dependencies.remove("test:lib");
    sync(&mut a, &mut b, &mut clock);
    for m in [&a, &b] {
        assert_eq!(
            m.profile.disabled_dependencies.iter().collect::<Vec<_>>(),
            ["test:other"]
        );
    }
}

#[test]
fn starting_files_survive_the_trip_and_their_removal() {
    let (mut a, mut b, mut clock) = pair(&["One"]);
    let files = ContentHash::of(b"files");
    a.profile.starting_files = Some(files);
    sync(&mut a, &mut b, &mut clock);
    assert_eq!(b.profile.starting_files, Some(files));
    // their own entry, which a build that doesn't know them leaves be
    assert!(a.base.contains_key(STARTING_FILES));

    // a change to the profile's name leaves them
    b.profile.name = "renamed".to_owned();
    sync(&mut a, &mut b, &mut clock);
    assert_eq!(a.profile.starting_files, Some(files));

    b.profile.starting_files = None;
    sync(&mut a, &mut b, &mut clock);
    for m in [&a, &b] {
        assert_eq!(m.profile.starting_files, None);
    }
}

#[test]
fn format_1s_plugins_become_the_bethesda_extensions_state() {
    let (mut a, _, mut clock) = pair(&["One"]);
    a.replica.insert(
        PLUGINS.to_owned(),
        (0, br#"[{"name": "A.esp", "enabled": false}]"#.to_vec()),
    );
    a.adopt();
    let state = &a.profile.ext["bethesda"];
    assert_eq!(state["v"].as_integer(), Some(1));
    assert_eq!(state["plugins"][0]["name"].as_str(), Some("A.esp"));
    assert_eq!(state["plugins"][0]["enabled"].as_bool(), Some(false));

    // once it's published where it goes now, the old entry's removed, and
    // clearing the new one doesn't bring the old one back
    a.publish(&mut clock);
    assert_eq!(a.replica[PLUGINS].1, REMOVED);
    a.adopt();
    a.profile.ext.clear();
    a.publish(&mut clock);
    a.adopt();
    assert!(a.profile.ext.is_empty());
}

#[test]
fn mods_added_at_once_on_both_machines_both_survive() {
    let (mut a, mut b, mut clock) = pair(&["Base"]);
    a.profile.mods.push(profile_mod("FromA"));
    a.lock
        .as_mut()
        .unwrap()
        .mods
        .push(locked("FromA", "1.0.0", &["LibA"]));
    a.lock
        .as_mut()
        .unwrap()
        .mods
        .push(locked("LibA", "1.0.0", &[]));
    b.profile.mods.push(profile_mod("FromB"));
    b.lock
        .as_mut()
        .unwrap()
        .mods
        .push(locked("FromB", "1.0.0", &[]));

    sync(&mut a, &mut b, &mut clock);
    for m in [&a, &b] {
        // b published last, so its order wins, and a's new mod goes after
        assert_eq!(m.names(), ["Base", "FromB", "FromA"]);
        // each one's lock came along with it, so nothing needs resolving
        assert_eq!(
            m.locked(),
            [
                "thunderstore:Base",
                "thunderstore:FromA",
                "thunderstore:FromB",
                "thunderstore:LibA"
            ]
        );
    }
}

#[test]
fn changes_to_different_mods_at_once_both_survive() {
    let (mut a, mut b, mut clock) = pair(&["One", "Two", "Three"]);
    a.profile.find_mut("One").unwrap().enabled = false;
    b.profile.find_mut("Two").unwrap().version = Some("1.0.0".to_owned());
    b.profile.mods.retain(|m| m.name != "Three");
    b.lock.as_mut().unwrap().mods.retain(|m| m.id != "Three");

    sync(&mut a, &mut b, &mut clock);
    for m in [&a, &b] {
        assert_eq!(m.names(), ["One", "Two"]);
        assert!(!m.profile.mods[0].enabled);
        assert_eq!(m.profile.mods[1].version.as_deref(), Some("1.0.0"));
        assert_eq!(m.locked(), ["thunderstore:One", "thunderstore:Two"]);
    }
    // and it settles: nothing's left to publish
    sync(&mut a, &mut b, &mut clock);
    assert!(changes(&a.base, &a.entries()).is_empty());
    assert!(changes(&b.base, &b.entries()).is_empty());
}

#[test]
fn priorities_changed_at_once_both_survive() {
    let (mut a, mut b, mut clock) = pair(&["One", "Two", "Three"]);
    a.profile.find_mut("One").unwrap().priority = 2;
    b.profile.find_mut("Three").unwrap().priority = -1;

    sync(&mut a, &mut b, &mut clock);
    for m in [&a, &b] {
        // where they are is left alone
        assert_eq!(m.names(), ["One", "Two", "Three"]);
        let priorities: Vec<i32> = m.profile.mods.iter().map(|m| m.priority).collect();
        assert_eq!(priorities, [2, 0, -1]);
    }
}

#[test]
fn of_two_reorders_at_once_the_later_wins() {
    let (mut a, mut b, mut clock) = pair(&["One", "Two", "Three"]);
    a.profile.mods.rotate_left(1);
    b.profile.mods.reverse();
    // a mod added while someone else reorders isn't lost
    b.profile.mods.push(profile_mod("New"));

    sync(&mut a, &mut b, &mut clock);
    for m in [&a, &b] {
        assert_eq!(m.names(), ["Three", "Two", "One", "New"]);
    }
}

#[test]
fn of_a_change_and_a_removal_of_one_mod_the_later_wins() {
    let (mut a, mut b, mut clock) = pair(&["One", "Two"]);
    b.profile.mods.retain(|m| m.name != "One");
    b.lock.as_mut().unwrap().mods.retain(|m| m.id != "One");
    a.profile.find_mut("One").unwrap().enabled = false;

    // a publishes after b
    b.publish(&mut clock);
    a.publish(&mut clock);
    merge(&mut a, &mut b);
    a.adopt();
    b.adopt();
    for m in [&a, &b] {
        assert_eq!(m.names(), ["Two", "One"]);
        assert!(!m.profile.mods[1].enabled);
        // b's removal of its lock went through, though, as a didn't
        // change that, so it has to be locked again
        assert_eq!(m.locked(), ["thunderstore:Two"]);
        assert_eq!(unlocked(&m.profile, m.lock.as_ref()), ["One"]);
    }
}

#[test]
fn two_mods_given_one_name_at_once_are_told_apart() {
    let (mut a, mut b, mut clock) = pair(&[]);
    let mut from_a = profile_mod("A");
    from_a.name = "Cool".to_owned();
    a.profile.mods.push(from_a);
    let mut from_b = profile_mod("B");
    from_b.name = "Cool".to_owned();
    b.profile.mods.push(from_b);

    sync(&mut a, &mut b, &mut clock);
    sync(&mut a, &mut b, &mut clock);
    assert_eq!(a.names(), ["Cool", "Cool-2"]);
    assert_eq!(a.names(), b.names());
}

#[test]
fn locked_dependencies_nothing_needs_are_left_out() {
    let mut profile = Profile::new("my-game", "default");
    profile.mods = vec![profile_mod("A")];
    let lock = Lockfile {
        schema: LOCK_SCHEMA,
        game: LockedGame {
            env: Default::default(),
            id: "my-game".to_owned(),
        },
        mods: vec![locked("A", "1.0.0", &["Lib"]), locked("Lib", "1.0.0", &[])],
    };
    let mut entries = to_entries(&profile, Some(&lock));
    // A was relocked elsewhere to a version without the dependency
    entries.insert(
        "lock/thunderstore:A".to_owned(),
        json(&locked("A", "2.0.0", &[])),
    );
    let synced = from_entries(&entries).unwrap();
    let mods = synced.lock.unwrap().mods;
    assert_eq!(mods.len(), 1);
    assert_eq!(mods[0].version.as_deref(), Some("2.0.0"));
}

#[test]
fn newer_formats_are_refused() {
    let mut entries = to_entries(&Profile::new("my-game", "default"), None);
    entries.insert(
        FORMAT.to_owned(),
        json(&FormatEntry {
            format: SYNC_FORMAT + 1,
        }),
    );
    let err = from_entries(&entries).unwrap_err();
    assert!(err.to_string().contains("newer patchwork"), "{err}");

    // but things it doesn't know about are fine
    let mut entries = to_entries(&Profile::new("my-game", "default"), None);
    entries.insert("something-new".to_owned(), b"{}".to_vec());
    entries.insert(
        "mod/thunderstore:A".to_owned(),
        br#"{"name":"A","source":"thunderstore","id":"A","new_field":1}"#.to_vec(),
    );
    assert_eq!(from_entries(&entries).unwrap().profile.mods.len(), 1);

    let err = from_entries(&Entries::new()).unwrap_err();
    assert!(err.to_string().contains("hasn't arrived"), "{err}");
}

#[test]
fn folders_survive_the_trip_and_moves_made_at_once() {
    let (mut a, mut b, mut clock) = pair(&["A", "B", "C", "D"]);
    let ui = Folder::new("UI");
    a.profile.folders.push(ui.clone());
    a.profile.mods[0].folder = Some(ui.id);
    sync(&mut a, &mut b, &mut clock);
    assert_eq!(b.profile.folders, std::slice::from_ref(&ui));
    assert_eq!(b.profile.mods[0].folder, Some(ui.id));

    // each moves a different mod into the folder
    a.profile.mods[3].folder = Some(ui.id);
    b.profile.mods[2].folder = Some(ui.id);
    sync(&mut a, &mut b, &mut clock);
    // grouped where the folder's first mod is
    assert_eq!(a.names(), ["A", "C", "D", "B"]);
    assert_eq!(b.names(), a.names());

    // removed on one side, it's gone on both; a mod still naming it
    // is kept as it is
    a.profile.folders.clear();
    sync(&mut a, &mut b, &mut clock);
    assert!(b.profile.folders.is_empty());
    assert_eq!(b.profile.mods[0].folder, Some(ui.id));
}

#[test]
fn folders_made_at_once_with_one_name_are_told_apart() {
    let (mut a, mut b, mut clock) = pair(&["A"]);
    a.profile.folders.push(Folder::new("UI"));
    b.profile.folders.push(Folder::new("ui"));
    sync(&mut a, &mut b, &mut clock);
    let mut names: Vec<String> = a.profile.folders.iter().map(|f| f.name.clone()).collect();
    names.sort();
    assert_eq!(names.len(), 2);
    assert_ne!(names[0].to_lowercase(), names[1].to_lowercase());
}

#[test]
fn a_lockfile_with_no_mods_keeps_its_env() {
    let profile = Profile::new("minecraft", "default");
    let lock = Lockfile {
        schema: LOCK_SCHEMA,
        game: LockedGame {
            id: "minecraft".to_owned(),
            env: BTreeMap::from([
                ("loader".to_owned(), "fabric".to_owned()),
                ("version".to_owned(), "1.21.1".to_owned()),
            ]),
        },
        mods: Vec::new(),
    };
    let entries = to_entries(&profile, Some(&lock));
    let back = from_entries(&entries).unwrap().lock.unwrap();
    assert_eq!(back.game.env, lock.game.env);
    // and one that's never been locked still has none
    assert!(
        from_entries(&to_entries(&profile, None))
            .unwrap()
            .lock
            .is_none()
    );
}
