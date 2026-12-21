//! Two machines, each with its own patchwork and iroh node, syncing over
//! localhost.

use std::fs;
use std::path::Path;
use std::time::Duration;

use iroh::endpoint::presets;
use patchwork_core::Patchwork;
use patchwork_core::follow::{Follows, set_followed};
use patchwork_core::game::GameDef;
use patchwork_core::issue::IssueKind;
use patchwork_core::order::Position;
use patchwork_core::paths::Paths;
use patchwork_core::profile::ProfileRef;
use patchwork_core::source::ModSpec;
use patchwork_deployers::RulesDeployer;
use patchwork_sources::LocalSource;
use patchwork_sync::{Addresses, Connect, Joined, Node, Outcome, Role, Route};

const TIMEOUT: Duration = Duration::from_secs(20);

const GAME: &str = r#"
schema = 1
id = "my-game"
name = "My Game"

[deployer]
kind = "rules"
"#;

fn patchwork(root: &Path) -> Patchwork {
    let pw = Patchwork::builder(Paths::rooted(root))
        .source(LocalSource)
        .deployer(RulesDeployer)
        .open()
        .unwrap();
    let game: GameDef = toml::from_str(GAME).unwrap();
    pw.add_game(game).unwrap();
    pw
}

async fn node(pw: &Patchwork) -> Node {
    Node::spawn_with(&pw.paths().sync(), presets::Minimal)
        .await
        .unwrap()
}

fn local(path: &Path) -> ModSpec {
    ModSpec {
        source: "local".to_owned(),
        id: path.to_string_lossy().into_owned(),
        version: None,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_profile_and_its_local_mods_reach_the_other_machine() {
    let tmp = tempfile::tempdir().unwrap();
    let mods = tmp.path().join("mods");
    fs::create_dir_all(mods.join("Folder/sub")).unwrap();
    fs::write(mods.join("Cool.pak"), "cool bytes").unwrap();
    fs::write(mods.join("Folder/a.txt"), "a").unwrap();
    fs::write(mods.join("Folder/sub/b.txt"), "b").unwrap();
    // iroh-docs won't hold empty entries, so these go another way
    fs::write(mods.join("Folder/sub/empty.log"), "").unwrap();
    fs::write(mods.join("Empty.pak"), "").unwrap();

    let a = patchwork(&tmp.path().join("a"));
    let profile = a.create_profile("my-game", "default").unwrap();
    a.add_mod(&profile, local(&mods.join("Cool.pak")), None, true)
        .await
        .unwrap();
    a.add_mod(&profile, local(&mods.join("Folder")), None, false)
        .await
        .unwrap();
    a.add_mod(&profile, local(&mods.join("Empty.pak")), None, true)
        .await
        .unwrap();
    a.lock(&profile, false).await.unwrap();
    let a_node = node(&a).await;
    let ticket = a_node
        .share(&a, &profile, true, Addresses::Included)
        .await
        .unwrap();

    let b = patchwork(&tmp.path().join("b"));
    let b_node = node(&b).await;
    let joined = joined(b_node.join(&b, &ticket, TIMEOUT).await.unwrap());
    assert_eq!(joined.profile, profile);
    assert!(joined.warnings.is_empty(), "{:?}", joined.warnings);

    let loaded = b.load_profile(&profile).unwrap();
    let names: Vec<_> = loaded.mods.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["Cool", "Folder", "Empty"]);
    assert!(!loaded.mods[1].enabled);
    // the local mods' files came along, so b can lock and deploy it
    assert!(b.missing_local_files(&profile).unwrap().is_empty());
    let lock = b.lock(&profile, false).await.unwrap();
    assert_eq!(lock.mods.len(), 3);

    // a change on b goes to a
    b.set_enabled(&profile, "Folder", true).unwrap();
    b.move_mod(&profile, "Folder", &Position::Top).unwrap();
    let a_has_it = || {
        a.load_profile(&profile).is_ok_and(|p| {
            let names: Vec<_> = p.mods.iter().map(|m| m.name.as_str()).collect();
            names == ["Folder", "Cool", "Empty"] && p.mods[0].enabled
        })
    };
    // one sync can be over before all of it's through, so a syncs until
    // it is
    let a_syncs = async {
        while !a_has_it() {
            a_node.sync_once(&a, TIMEOUT).await.unwrap();
        }
    };
    let both = async { tokio::join!(running_until(&b_node, &b, a_has_it), a_syncs) };
    tokio::time::timeout(TIMEOUT * 2, both)
        .await
        .expect("timed out");

    // each knows someone else has it (unlike linked computers)
    let with_others = |node: &Node| {
        node.synced_profile(&profile)
            .unwrap()
            .is_some_and(|s| s.with_others)
    };
    assert!(with_others(&b_node));
    a_node.sync_once(&a, TIMEOUT).await.unwrap();
    assert!(with_others(&a_node));

    a_node.shutdown().await.unwrap();
    b_node.shutdown().await.unwrap();
}

fn joined(joined: Joined) -> Outcome {
    match joined {
        Joined::Profile(outcome) => outcome,
        Joined::Devices { .. } => panic!("joined devices, not a profile"),
    }
}

/// Waits for `check` to hold, while `node` keeps `pw` in step.
async fn running_until(node: &Node, pw: &Patchwork, check: impl Fn() -> bool) {
    let wait = async {
        while !check() {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    };
    tokio::select! {
        result = node.run(pw, |_| {}) => panic!("stopped running: {result:?}"),
        _ = tokio::time::timeout(TIMEOUT, wait) => {}
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_running_node_takes_changes_as_they_come() {
    let tmp = tempfile::tempdir().unwrap();
    let mods = tmp.path().join("mods");
    fs::create_dir_all(&mods).unwrap();
    fs::write(mods.join("One.pak"), "one").unwrap();
    fs::write(mods.join("Two.pak"), "two").unwrap();

    let a = patchwork(&tmp.path().join("a"));
    let profile = a.create_profile("my-game", "default").unwrap();
    a.add_mod(&profile, local(&mods.join("One.pak")), None, true)
        .await
        .unwrap();
    let a_node = node(&a).await;
    let ticket = a_node
        .share(&a, &profile, true, Addresses::Included)
        .await
        .unwrap();
    let b = patchwork(&tmp.path().join("b"));
    let b_node = node(&b).await;
    b_node.join(&b, &ticket, TIMEOUT).await.unwrap();

    // b adds a mod and syncs once while a runs; a gets the mod, locked by
    // b, and its file
    b.add_mod(&profile, local(&mods.join("Two.pak")), None, true)
        .await
        .unwrap();
    let b_sync = async {
        b_node.sync_once(&b, Duration::from_secs(5)).await.unwrap();
    };
    let a_gets_it = running_until(&a_node, &a, || {
        a.missing_local_files(&profile).is_ok_and(|m| m.is_empty())
            && a.load_lock(&profile)
                .unwrap()
                .is_some_and(|l| l.mods.len() == 2)
    });
    tokio::join!(b_sync, a_gets_it);
    let names: Vec<_> = a
        .load_profile(&profile)
        .unwrap()
        .mods
        .into_iter()
        .map(|m| m.name)
        .collect();
    assert_eq!(names, ["One", "Two"]);

    a_node.shutdown().await.unwrap();
    b_node.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_follower_keeps_its_own_changes_to_itself() {
    let tmp = tempfile::tempdir().unwrap();
    let a = patchwork(&tmp.path().join("a"));
    let profile = a.create_profile("my-game", "default").unwrap();
    a.set_hidden_tags(&profile, &["library".to_owned()])
        .unwrap();
    let a_node = node(&a).await;
    let ticket = a_node
        .share(&a, &profile, false, Addresses::Included)
        .await
        .unwrap();

    let b = patchwork(&tmp.path().join("b"));
    let b_node = node(&b).await;
    b_node.join(&b, &ticket, TIMEOUT).await.unwrap();
    assert!(!b_node.synced_profile(&profile).unwrap().unwrap().writable);
    // and it can't be passed on as something others can change
    let err = b_node
        .share(&b, &profile, true, Addresses::Included)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("only follows"), "{err}");

    // b's own change stays on b, and doesn't go anywhere
    b.set_hidden_tags(&profile, &[]).unwrap();
    let (a_out, b_out) = tokio::join!(
        a_node.sync_once(&a, Duration::from_secs(5)),
        b_node.sync_once(&b, Duration::from_secs(5)),
    );
    a_out.unwrap();
    b_out.unwrap();
    assert_eq!(a.load_profile(&profile).unwrap().hidden_tags, ["library"]);
    assert!(b.load_profile(&profile).unwrap().hidden_tags.is_empty());

    a_node.shutdown().await.unwrap();
    b_node.shutdown().await.unwrap();
}

/// Runs `steps` while both nodes keep their patchworks in step.
async fn both_running(
    (a_node, a): (&Node, &Patchwork),
    (b_node, b): (&Node, &Patchwork),
    steps: impl Future<Output = ()>,
) {
    tokio::select! {
        result = a_node.run(a, |_| {}) => panic!("stopped running: {result:?}"),
        result = b_node.run(b, |_| {}) => panic!("stopped running: {result:?}"),
        () = steps => {}
    }
}

/// Waits for `check` to hold.
async fn until(check: impl Fn() -> bool) {
    let wait = async {
        while !check() {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    };
    tokio::time::timeout(TIMEOUT, wait)
        .await
        .expect("timed out");
}

#[tokio::test(flavor = "multi_thread")]
async fn linked_computers_get_each_others_profiles_including_new_ones() {
    let tmp = tempfile::tempdir().unwrap();
    let a = patchwork(&tmp.path().join("a"));
    let on_a = a.create_profile("my-game", "on-a").unwrap();
    let b = patchwork(&tmp.path().join("b"));
    let on_b = b.create_profile("my-game", "on-b").unwrap();
    let a_node = node(&a).await;
    let b_node = node(&b).await;

    let ticket = a_node.link_devices(&a).await.unwrap();
    assert!(a_node.devices_linked().unwrap());
    let joined = b_node.join(&b, &ticket, TIMEOUT).await.unwrap();
    assert!(
        matches!(joined, Joined::Devices { profiles: 1 }),
        "{joined:?}"
    );

    let has = |pw: &Patchwork, profile: &ProfileRef| pw.load_profile(profile).is_ok();
    let steps = async {
        until(|| has(&a, &on_b) && has(&b, &on_a)).await;
        // each lists the other, and not itself
        assert_eq!(b_node.device_peers().await.unwrap(), [a_node.id()]);

        // a profile made later goes over too, and so do changes to it
        let later = a.create_profile("my-game", "later").unwrap();
        until(|| has(&b, &later)).await;
        b.set_hidden_tags(&later, &["library".to_owned()]).unwrap();
        until(|| {
            a.load_profile(&later)
                .is_ok_and(|p| p.hidden_tags == ["library"])
        })
        .await;

        // the user's own computers aren't other people
        for (node, profile) in [(&a_node, &on_b), (&b_node, &on_a), (&a_node, &later)] {
            assert!(!node.synced_profile(profile).unwrap().unwrap().with_others);
        }

        // one removed on a stops syncing there, and stays on b
        a.remove_profile(&later).unwrap();
        until(|| a_node.synced_profile(&later).unwrap().is_none()).await;
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert!(!has(&a, &later));
        assert!(has(&b, &later));
    };
    both_running((&a_node, &a), (&b_node, &b), steps).await;

    a_node.shutdown().await.unwrap();
    b_node.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn linked_computers_follow_the_same_mods() {
    let tmp = tempfile::tempdir().unwrap();
    let a = patchwork(&tmp.path().join("a"));
    let b = patchwork(&tmp.path().join("b"));
    // followed before linking, so it goes over once they are
    set_followed(a.paths(), "local", "before", true).unwrap();
    let a_node = node(&a).await;
    let b_node = node(&b).await;
    let ticket = a_node.link_devices(&a).await.unwrap();
    b_node.join(&b, &ticket, TIMEOUT).await.unwrap();

    let follows =
        |pw: &Patchwork, id: &str| Follows::load(pw.paths()).is_ok_and(|f| f.follows("local", id));
    let steps = async {
        until(|| follows(&b, "before")).await;
        // followed on one while both run, then dropped on the other
        set_followed(b.paths(), "local", "later", true).unwrap();
        until(|| follows(&a, "later")).await;
        set_followed(a.paths(), "local", "later", false).unwrap();
        until(|| !follows(&b, "later")).await;
        assert!(follows(&a, "before") && follows(&b, "before"));
    };
    both_running((&a_node, &a), (&b_node, &b), steps).await;

    a_node.shutdown().await.unwrap();
    b_node.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn personal_mods_go_to_linked_computers_but_not_to_friends() {
    let tmp = tempfile::tempdir().unwrap();
    let mods = tmp.path().join("mods");
    fs::create_dir_all(&mods).unwrap();
    fs::write(mods.join("Shared.pak"), "shared bytes").unwrap();
    fs::write(mods.join("Mine.pak"), "my bytes").unwrap();

    let a = patchwork(&tmp.path().join("a"));
    let profile = a.create_profile("my-game", "default").unwrap();
    a.add_mod(&profile, local(&mods.join("Shared.pak")), None, true)
        .await
        .unwrap();
    a.lock(&profile, false).await.unwrap();
    let a_node = node(&a).await;
    let b = patchwork(&tmp.path().join("b"));
    let b_node = node(&b).await;
    let ticket = a_node.link_devices(&a).await.unwrap();
    b_node.join(&b, &ticket, TIMEOUT).await.unwrap();

    // linked, so it's synced, and can have personal mods
    a.add_mod(&profile, local(&mods.join("Mine.pak")), None, true)
        .await
        .unwrap();
    a.set_personal(&profile, &["Mine".to_owned()], true)
        .unwrap();
    a.lock(&profile, false).await.unwrap();

    let personal = |pw: &Patchwork| {
        pw.load_profile(&profile)
            .ok()
            .and_then(|p| p.find("Mine").map(|m| p.is_personal(m)))
    };
    let steps = async {
        // b gets it as personal, with its file, ready to deploy
        until(|| personal(&b) == Some(true)).await;
        until(|| {
            b.load_lock(&profile)
                .unwrap()
                .is_some_and(|l| l.mods.iter().any(|m| m.name == "Mine"))
                && b.missing_local_files(&profile).unwrap().is_empty()
        })
        .await;
        assert!(b.unsynced_changes(&profile).unwrap().is_empty());

        // a friend gets the profile without it
        let c = patchwork(&tmp.path().join("c"));
        let c_node = node(&c).await;
        let shared = a_node
            .share(&a, &profile, true, Addresses::Included)
            .await
            .unwrap();
        c_node.join(&c, &shared, TIMEOUT).await.unwrap();
        let names: Vec<String> = c
            .load_profile(&profile)
            .unwrap()
            .mods
            .into_iter()
            .map(|m| m.name)
            .collect();
        assert_eq!(names, ["Shared"]);
        assert!(c.personal_layer(&profile).unwrap().is_none());
        c_node.shutdown().await.unwrap();

        // removed on b, it goes on a too
        b.remove_mod(&profile, "Mine").unwrap();
        until(|| personal(&a).is_none()).await;
        assert!(a.personal_layer(&profile).unwrap().is_none());
    };
    both_running((&a_node, &a), (&b_node, &b), steps).await;

    a_node.shutdown().await.unwrap();
    b_node.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn linked_computers_share_folders_between_profiles() {
    let tmp = tempfile::tempdir().unwrap();
    let mods = tmp.path().join("mods");
    fs::create_dir_all(&mods).unwrap();
    for name in ["Minimap", "Hud", "Extra"] {
        fs::write(mods.join(format!("{name}.pak")), name).unwrap();
    }
    let a = patchwork(&tmp.path().join("a"));
    let one = a.create_profile("my-game", "one").unwrap();
    let two = a.create_profile("my-game", "two").unwrap();
    for name in ["Minimap", "Hud"] {
        a.add_mod(&one, local(&mods.join(format!("{name}.pak"))), None, true)
            .await
            .unwrap();
    }
    a.add_folder(&one, "QOL", &["Minimap".to_owned(), "Hud".to_owned()])
        .unwrap();
    let set = a.share_folder(&one, "QOL").unwrap();
    a.include_set(&two, set.id, None, false).unwrap();
    let a_node = node(&a).await;
    let b = patchwork(&tmp.path().join("b"));
    let b_node = node(&b).await;
    let ticket = a_node.link_devices(&a).await.unwrap();
    b_node.join(&b, &ticket, TIMEOUT).await.unwrap();

    let linked = |pw: &Patchwork, profile: &ProfileRef| {
        pw.load_profile(profile)
            .is_ok_and(|p| p.include(set.id).is_some())
    };
    let names = |pw: &Patchwork, profile: &ProfileRef| -> Vec<String> {
        pw.load_profile(profile)
            .map(|p| p.mods.into_iter().map(|m| m.name).collect())
            .unwrap_or_default()
    };
    let steps = async {
        // b gets the set, and both profiles have it linked
        until(|| linked(&b, &one) && linked(&b, &two)).await;

        // changed through one profile on b, it changes in both on a,
        // without being taken for a friend's change
        b.add_mod(&two, local(&mods.join("Extra.pak")), None, true)
            .await
            .unwrap();
        b.set_mod_folder(&two, "Extra", Some("QOL")).unwrap();
        until(|| names(&a, &one).contains(&"Extra".to_owned())).await;
        until(|| linked(&a, &one) && linked(&a, &two)).await;
        assert_eq!(a.find_set("my-game", "QOL").unwrap().id, set.id);
        assert_eq!(a.find_set("my-game", "QOL").unwrap().mods.len(), 3);
        for profile in [&one, &two] {
            assert!(
                a.issues(profile)
                    .unwrap()
                    .iter()
                    .all(|i| !matches!(i.kind, IssueKind::FolderChanged { .. })),
                "{:?}",
                a.issues(profile).unwrap()
            );
        }

        // and once it's only in one profile, it's that one's own folder on
        // both
        a.unlink_set(&two, set.id, false).unwrap();
        until(|| !linked(&b, &one) && !linked(&b, &two)).await;
        until(|| b.load_set(set.id).unwrap().is_none()).await;
        assert!(!names(&b, &two).contains(&"Minimap".to_owned()));
        assert!(names(&b, &one).contains(&"Minimap".to_owned()));
    };
    both_running((&a_node, &a), (&b_node, &b), steps).await;

    a_node.shutdown().await.unwrap();
    b_node.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn friends_pass_changes_on_without_whoever_shared() {
    let tmp = tempfile::tempdir().unwrap();
    let a = patchwork(&tmp.path().join("a"));
    let profile = a.create_profile("my-game", "default").unwrap();
    let a_node = node(&a).await;
    let ticket = a_node
        .share(&a, &profile, true, Addresses::Included)
        .await
        .unwrap();
    let b = patchwork(&tmp.path().join("b"));
    let b_node = node(&b).await;
    b_node.join(&b, &ticket, TIMEOUT).await.unwrap();
    let c = patchwork(&tmp.path().join("c"));
    let c_node = node(&c).await;
    c_node.join(&c, &ticket, TIMEOUT).await.unwrap();
    // c hears about b from a before a goes
    a_node.sync_once(&a, Duration::from_secs(2)).await.unwrap();
    c_node.sync_once(&c, Duration::from_secs(5)).await.unwrap();
    a_node.shutdown().await.unwrap();

    b.set_hidden_tags(&profile, &["library".to_owned()])
        .unwrap();
    let c_gets_it = until(|| {
        c.load_profile(&profile)
            .is_ok_and(|p| p.hidden_tags == ["library"])
    });
    both_running((&b_node, &b), (&c_node, &c), c_gets_it).await;

    b_node.shutdown().await.unwrap();
    c_node.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_machine_keeps_syncing_after_its_id_is_reset() {
    let tmp = tempfile::tempdir().unwrap();
    let a = patchwork(&tmp.path().join("a"));
    let profile = a.create_profile("my-game", "default").unwrap();
    let a_node = node(&a).await;
    let ticket = a_node
        .share(&a, &profile, true, Addresses::Included)
        .await
        .unwrap();
    let b = patchwork(&tmp.path().join("b"));
    let b_node = node(&b).await;
    b_node.join(&b, &ticket, TIMEOUT).await.unwrap();
    // a hears where b is, which offline it couldn't look up
    a_node.sync_once(&a, Duration::from_secs(2)).await.unwrap();

    let old = a_node.id();
    let new = a_node.reset_id().await.unwrap();
    assert_ne!(old, new);
    let a_node = node(&a).await;
    assert_eq!(a_node.id(), new);

    a.set_hidden_tags(&profile, &["library".to_owned()])
        .unwrap();
    let b_gets_it = until(|| {
        b.load_profile(&profile)
            .is_ok_and(|p| p.hidden_tags == ["library"])
    });
    both_running((&a_node, &a), (&b_node, &b), b_gets_it).await;

    a_node.shutdown().await.unwrap();
    b_node.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_ticket_can_leave_out_ip_addresses() {
    let tmp = tempfile::tempdir().unwrap();
    let a = patchwork(&tmp.path().join("a"));
    let profile = a.create_profile("my-game", "default").unwrap();
    let a_node = node(&a).await;
    let addrs = async |addresses| {
        let ticket = a_node.share(&a, &profile, false, addresses).await.unwrap();
        let ticket: iroh_docs::DocTicket = ticket.parse().unwrap();
        ticket
            .nodes
            .iter()
            .map(|n| n.ip_addrs().count())
            .sum::<usize>()
    };
    assert!(addrs(Addresses::Included).await > 0);
    assert_eq!(addrs(Addresses::Hidden).await, 0);
    a_node.shutdown().await.unwrap();
}

/// Three friends sharing a profile, who all know where each other are.
async fn three_friends(tmp: &Path) -> ([Patchwork; 3], [Node; 3], ProfileRef) {
    let a = patchwork(&tmp.join("a"));
    let profile = a.create_profile("my-game", "default").unwrap();
    let a_node = node(&a).await;
    let ticket = a_node
        .share(&a, &profile, true, Addresses::Included)
        .await
        .unwrap();
    let b = patchwork(&tmp.join("b"));
    let b_node = node(&b).await;
    b_node.join(&b, &ticket, TIMEOUT).await.unwrap();
    let c = patchwork(&tmp.join("c"));
    let c_node = node(&c).await;
    c_node.join(&c, &ticket, TIMEOUT).await.unwrap();
    // offline, each only finds the others at the addresses they announce
    let short = Duration::from_secs(3);
    let (a_out, b_out, c_out) = tokio::join!(
        a_node.sync_once(&a, short),
        b_node.sync_once(&b, short),
        c_node.sync_once(&c, short),
    );
    a_out.unwrap();
    b_out.unwrap();
    c_out.unwrap();
    let mut peers = a_node.peers(&profile).await.unwrap();
    peers.sort();
    let mut expected = vec![b_node.id(), c_node.id()];
    expected.sort();
    assert_eq!(peers, expected);
    ([a, b, c], [a_node, b_node, c_node], profile)
}

fn doc_of(node: &Node, profile: &ProfileRef) -> String {
    node.synced_profile(profile).unwrap().unwrap().doc
}

/// Waits up to `within` for `check` to hold.
async fn until_within(within: Duration, check: impl Fn() -> bool) {
    let wait = async {
        while !check() {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    };
    tokio::time::timeout(within, wait).await.expect("timed out");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_friend_stops_getting_changes() {
    let tmp = tempfile::tempdir().unwrap();
    let ([a, b, c], [a_node, b_node, c_node], profile) = three_friends(tmp.path()).await;
    let old = doc_of(&a_node, &profile);

    let steps = async {
        let removed = a_node
            .remove_peers(&a, &profile, &[c_node.id()])
            .await
            .unwrap();
        assert_eq!(removed.told, 1);
        assert_eq!(removed.to_tell, 0);
        let new = doc_of(&a_node, &profile);
        assert_ne!(new, old);
        assert_eq!(doc_of(&b_node, &profile), new);
        assert_eq!(b_node.peers(&profile).await.unwrap(), [a_node.id()]);
        // c heard the old document was left, so takes nothing more from it
        until(|| c_node.synced_profile(&profile).unwrap().unwrap().moved).await;
        assert_eq!(doc_of(&c_node, &profile), old);

        // a and b still sync with each other
        a.set_hidden_tags(&profile, &["library".to_owned()])
            .unwrap();
        until(|| {
            b.load_profile(&profile)
                .is_ok_and(|p| p.hidden_tags == ["library"])
        })
        .await;
        tokio::time::sleep(Duration::from_secs(2)).await;
        assert!(c.load_profile(&profile).unwrap().hidden_tags.is_empty());
    };
    tokio::select! {
        result = a_node.run(&a, |_| {}) => panic!("stopped running: {result:?}"),
        result = b_node.run(&b, |_| {}) => panic!("stopped running: {result:?}"),
        result = c_node.run(&c, |_| {}) => panic!("stopped running: {result:?}"),
        () = steps => {}
    }

    // nor can c remove anyone now
    assert!(
        c_node
            .remove_peers(&c, &profile, &[a_node.id()])
            .await
            .is_err()
    );

    a_node.shutdown().await.unwrap();
    b_node.shutdown().await.unwrap();
    c_node.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_friend_offline_during_a_removal_is_told_later() {
    let tmp = tempfile::tempdir().unwrap();
    let ([a, b, _c], [a_node, b_node, c_node], profile) = three_friends(tmp.path()).await;
    let c_id = c_node.id();
    b_node.shutdown().await.unwrap();
    c_node.shutdown().await.unwrap();

    let removed = a_node.remove_peers(&a, &profile, &[c_id]).await.unwrap();
    assert_eq!(removed.told, 0);
    assert_eq!(removed.to_tell, 1);
    let new = doc_of(&a_node, &profile);

    let b_node = node(&b).await;
    // b takes the new document before it answers, so a hearing back is
    // waited for too, rather than checked once b has moved
    let b_moves = until_within(Duration::from_secs(60), || {
        doc_of(&b_node, &profile) == new
            && a_node
                .synced_profile(&profile)
                .unwrap()
                .unwrap()
                .to_tell
                .is_empty()
    });
    both_running((&a_node, &a), (&b_node, &b), b_moves).await;

    a_node.shutdown().await.unwrap();
    b_node.shutdown().await.unwrap();
}

/// Waits until `node` sees `other` syncing `profile`, able to change it
/// and connected with a round trip measured.
async fn sees(
    node: &Node,
    profile: &ProfileRef,
    other: iroh::PublicKey,
) -> patchwork_sync::PeerLink {
    loop {
        let found = node.connections(Some(profile)).await.unwrap();
        if let Some(peer) = found.iter().find(|p| p.id == other)
            && peer.online
            && peer.last_seen.is_some()
            // a follower until its `peer/` entry arrives
            && peer.role == Role::Writer
            && peer.link.as_ref().is_some_and(|l| l.latency.is_some())
        {
            return peer.clone();
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn each_machine_sees_how_its_connected_to_the_other() {
    let tmp = tempfile::tempdir().unwrap();
    let a = patchwork(&tmp.path().join("a"));
    let profile = a.create_profile("my-game", "default").unwrap();
    let a_node = node(&a).await;
    let ticket = a_node
        .share(&a, &profile, true, Addresses::Included)
        .await
        .unwrap();
    let b = patchwork(&tmp.path().join("b"));
    // what B goes by reaches A; A has given none
    patchwork_sync::set_my_name(&b.paths().sync(), "Sam").unwrap();
    let b_node = node(&b).await;
    b_node.join(&b, &ticket, TIMEOUT).await.unwrap();

    let (a_id, b_id) = (a_node.id(), b_node.id());
    both_running((&a_node, &a), (&b_node, &b), async {
        let (from_a, from_b) = tokio::time::timeout(
            TIMEOUT,
            futures_util::future::join(
                sees(&a_node, &profile, b_id),
                sees(&b_node, &profile, a_id),
            ),
        )
        .await
        .expect("timed out");
        assert_eq!(from_b.goes_by, None);
        for peer in [from_a, from_b] {
            assert_eq!(peer.role, Role::Writer);
            assert_eq!(peer.link.unwrap().route, Route::Direct);
        }
        // its `who/` entry is written with its `peer/` one, but may come
        // just after it
        tokio::time::timeout(TIMEOUT, async {
            loop {
                let found = a_node.connections(Some(&profile)).await.unwrap();
                let b = found.iter().find(|p| p.id == b_id).unwrap();
                if b.goes_by.as_deref() == Some("Sam") {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        })
        .await
        .expect("A never saw what B goes by");
    })
    .await;
    // when it was last seen is still known once the node's started again
    a_node.shutdown().await.unwrap();
    let a_node = node(&a).await;
    let found = a_node.connections(Some(&profile)).await.unwrap();
    let peer = found.iter().find(|p| p.id == b_id).unwrap();
    assert!(peer.last_seen.is_some() && !peer.online && peer.link.is_none());

    a_node.shutdown().await.unwrap();
    b_node.shutdown().await.unwrap();
}

#[test]
fn the_connect_setting_starts_out_any() {
    let tmp = tempfile::tempdir().unwrap();
    assert_eq!(patchwork_sync::connect(tmp.path()).unwrap(), Connect::Any);
}

fn some_settings() -> patchwork_core::sent::SentSettings {
    use patchwork_core::options::Value;
    let mut sent = patchwork_core::sent::SentSettings::new("my-game");
    sent.add(patchwork_core::sent::SentFile {
        path: "config/fast.cfg".parse().unwrap(),
        from: Some("Fast".into()),
        version: None,
        settings: patchwork_core::config::Edits::from([(
            "speed".into(),
            [("level".to_owned(), Value::Int(4))].into(),
        )]),
    });
    sent
}

#[tokio::test(flavor = "multi_thread")]
async fn settings_reach_everyone_one_person_or_the_owners() {
    use patchwork_sync::To;

    let tmp = tempfile::tempdir().unwrap();
    let a = patchwork(&tmp.path().join("a"));
    let profile = a.create_profile("my-game", "default").unwrap();
    let a_node = node(&a).await;
    patchwork_sync::set_my_name(&a.paths().sync(), "Alex").unwrap();
    let ticket = a_node
        .share(&a, &profile, true, Addresses::Included)
        .await
        .unwrap();
    let follow = a_node
        .share(&a, &profile, false, Addresses::Included)
        .await
        .unwrap();
    let b = patchwork(&tmp.path().join("b"));
    let b_node = node(&b).await;
    b_node.join(&b, &ticket, TIMEOUT).await.unwrap();
    let c = patchwork(&tmp.path().join("c"));
    let c_node = node(&c).await;
    c_node.join(&c, &follow, TIMEOUT).await.unwrap();
    let b_person = b_node.me().unwrap().person;

    let received = |pw: &Patchwork| pw.received_sent(&profile).unwrap();
    let steps = async {
        // a sees b, by b's person, but not c, which only follows
        let a_sees_b = async {
            loop {
                let people = a_node.people(&profile).await.unwrap();
                if people.iter().any(|p| p.person == b_person) {
                    assert_eq!(people.len(), 1);
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        };
        tokio::time::timeout(TIMEOUT, a_sees_b)
            .await
            .expect("timed out");
        // and b sees a by name
        let a_named = async {
            while !b_node
                .people(&profile)
                .await
                .unwrap()
                .iter()
                .any(|p| p.name.as_deref() == Some("Alex"))
            {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        };
        tokio::time::timeout(TIMEOUT, a_named)
            .await
            .expect("timed out");

        // to everyone: b and c, from Alex, but not a itself
        let everyone = a_node
            .send(&profile, To::Everyone, some_settings())
            .unwrap();
        until(|| received(&b).len() == 1 && received(&c).len() == 1).await;
        assert_eq!(received(&b)[0].id, everyone);
        assert_eq!(received(&c)[0].sent.from.as_deref(), Some("Alex"));
        assert!(received(&a).is_empty());

        // to b alone
        let to_b = a_node
            .send(&profile, To::Person { person: b_person }, some_settings())
            .unwrap();
        until(|| received(&b).len() == 2).await;
        assert_eq!(received(&b)[1].id, to_b);
        assert!(!received(&b)[1].suggestion);

        // a follower's suggestion goes to a and b
        c_node.send(&profile, To::Owners, some_settings()).unwrap();
        until(|| received(&a).len() == 1 && received(&b).len() == 3).await;
        assert!(received(&a)[0].suggestion);
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(received(&c).len(), 1);
        assert_eq!(
            patchwork_sync::waiting(&c.paths().sync(), &profile).unwrap(),
            0
        );

        // dismissed, it isn't taken again when it next syncs
        b.sent_done(&profile, everyone).unwrap();
        b.set_hidden_tags(&profile, &["x".to_owned()]).unwrap();
        until(|| {
            a.load_profile(&profile)
                .is_ok_and(|p| p.hidden_tags == ["x"])
        })
        .await;
        assert_eq!(received(&b).len(), 2);
    };
    tokio::select! {
        result = a_node.run(&a, |_| {}) => panic!("stopped running: {result:?}"),
        result = b_node.run(&b, |_| {}) => panic!("stopped running: {result:?}"),
        result = c_node.run(&c, |_| {}) => panic!("stopped running: {result:?}"),
        () = steps => {}
    }
    a_node.shutdown().await.unwrap();
    b_node.shutdown().await.unwrap();
    c_node.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn linked_computers_share_a_person_and_put_away_what_ones_done_with() {
    use patchwork_sync::To;

    let tmp = tempfile::tempdir().unwrap();
    let a = patchwork(&tmp.path().join("a"));
    let profile = a.create_profile("my-game", "default").unwrap();
    let a_node = node(&a).await;
    let b = patchwork(&tmp.path().join("b"));
    let b_node = node(&b).await;
    let ticket = a_node.link_devices(&a).await.unwrap();
    b_node.join(&b, &ticket, TIMEOUT).await.unwrap();
    // a friend, f, who can change it too
    let f = patchwork(&tmp.path().join("f"));
    let f_node = node(&f).await;
    let share = a_node
        .share(&a, &profile, true, Addresses::Included)
        .await
        .unwrap();
    f_node.join(&f, &share, TIMEOUT).await.unwrap();

    let received = |pw: &Patchwork| pw.received_sent(&profile).unwrap_or_default();
    let steps = async {
        until(|| b_node.me().unwrap().person == a_node.me().unwrap().person).await;
        until(|| b.load_profile(&profile).is_ok()).await;
        let person = a_node.me().unwrap().person;
        // f sees one person, with two computers
        let both = async {
            loop {
                let people = f_node.people(&profile).await.unwrap();
                if people.len() == 1 && people[0].person == person && people[0].machines.len() == 2
                {
                    break;
                }
                f_node.sync_once(&f, Duration::from_secs(1)).await.unwrap();
            }
        };
        tokio::time::timeout(TIMEOUT, both)
            .await
            .expect("timed out");
        let id = f_node
            .send(&profile, To::Person { person }, some_settings())
            .unwrap();
        let sent = async {
            while patchwork_sync::waiting(&f.paths().sync(), &profile).unwrap() > 0 {
                f_node.sync_once(&f, Duration::from_secs(1)).await.unwrap();
            }
        };
        tokio::time::timeout(TIMEOUT, sent)
            .await
            .expect("timed out");
        until(|| received(&a).len() == 1 && received(&b).len() == 1).await;

        // dismissed on a, it goes from b
        a.sent_done(&profile, id).unwrap();
        until(|| received(&b).is_empty()).await;
    };
    both_running((&a_node, &a), (&b_node, &b), steps).await;
    a_node.shutdown().await.unwrap();
    b_node.shutdown().await.unwrap();
    f_node.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn machines_that_leave_stop_being_listed() {
    let tmp = tempfile::tempdir().unwrap();
    let a = patchwork(&tmp.path().join("a"));
    let profile = a.create_profile("my-game", "default").unwrap();
    let a_node = node(&a).await;
    let writer = a_node
        .share(&a, &profile, true, Addresses::Included)
        .await
        .unwrap();
    let follower = a_node
        .share(&a, &profile, false, Addresses::Included)
        .await
        .unwrap();
    let b = patchwork(&tmp.path().join("b"));
    let b_node = node(&b).await;
    b_node.join(&b, &writer, TIMEOUT).await.unwrap();
    let c = patchwork(&tmp.path().join("c"));
    let c_node = node(&c).await;
    c_node.join(&c, &follower, TIMEOUT).await.unwrap();

    let (b_id, c_id) = (b_node.id(), c_node.id());
    let listed = |found: &[patchwork_sync::PeerLink], id| found.iter().any(|p| p.id == id);
    let steps = async {
        // both are there, B able to change it and C following
        sees(&a_node, &profile, b_id).await;
        tokio::time::timeout(TIMEOUT, async {
            loop {
                let found = a_node.connections(Some(&profile)).await.unwrap();
                if found.iter().any(|p| p.id == c_id && p.online) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        })
        .await
        .expect("A never saw C");
        b_node.leave(&b, &profile).await.unwrap();
        c_node.leave(&c, &profile).await.unwrap();
        let since = std::time::Instant::now();
        loop {
            let found = a_node.connections(Some(&profile)).await.unwrap();
            if !listed(&found, b_id) && !listed(&found, c_id) {
                break;
            }
            assert!(
                since.elapsed() < TIMEOUT,
                "A still lists a machine that left (B {b_id}, C {c_id}): {found:?}"
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    };
    tokio::select! {
        result = a_node.run(&a, |_| {}) => panic!("stopped running: {result:?}"),
        result = b_node.run(&b, |_| {}) => panic!("stopped running: {result:?}"),
        result = c_node.run(&c, |_| {}) => panic!("stopped running: {result:?}"),
        () = steps => {}
    }
    // and they stay gone once A's started again
    a_node.shutdown().await.unwrap();
    let a_node = node(&a).await;
    let found = a_node.connections(Some(&profile)).await.unwrap();
    assert!(!listed(&found, b_id) && !listed(&found, c_id), "{found:?}");

    a_node.shutdown().await.unwrap();
    b_node.shutdown().await.unwrap();
    c_node.shutdown().await.unwrap();
}

/// The name someone suggested for `profile` on `pw`, if it's asking.
fn suggested(pw: &Patchwork, profile: &ProfileRef) -> Option<String> {
    pw.issues(profile)
        .unwrap()
        .into_iter()
        .find_map(|i| match i.kind {
            IssueKind::NameSuggested { name } => Some(name),
            _ => None,
        })
}

#[tokio::test(flavor = "multi_thread")]
async fn renames_are_your_own_unless_suggested() {
    let tmp = tempfile::tempdir().unwrap();
    let a = patchwork(&tmp.path().join("a"));
    let profile = a.create_profile("my-game", "default").unwrap();
    let a_node = node(&a).await;
    let ticket = a_node
        .share(&a, &profile, true, Addresses::Included)
        .await
        .unwrap();
    let b = patchwork(&tmp.path().join("b"));
    let b_node = node(&b).await;
    b_node.join(&b, &ticket, TIMEOUT).await.unwrap();
    let name = |pw: &Patchwork| pw.load_profile(&profile).map(|p| p.name).ok();

    let steps = async {
        // b's own name stays b's, and a change on b still goes to a
        b.rename_profile(&profile, "mine", false).unwrap();
        b.set_hidden_tags(&profile, &["library".to_owned()])
            .unwrap();
        until(|| {
            a.load_profile(&profile)
                .is_ok_and(|p| p.hidden_tags == ["library"])
        })
        .await;
        assert_eq!(name(&a).as_deref(), Some("default"));
        assert_eq!(suggested(&a, &profile), None);
        assert_eq!(name(&b).as_deref(), Some("mine"));

        // suggested, it's asked about on a, and stays as it was until a
        // takes it
        b.rename_profile(&profile, "ours", true).unwrap();
        until(|| suggested(&a, &profile).as_deref() == Some("ours")).await;
        assert_eq!(name(&a).as_deref(), Some("default"));
        a.take_shared_name(&profile).unwrap();
        assert_eq!(name(&a).as_deref(), Some("ours"));
        assert_eq!(suggested(&a, &profile), None);

        // and one a keeps its own name over isn't asked about again
        b.rename_profile(&profile, "theirs", true).unwrap();
        until(|| suggested(&a, &profile).as_deref() == Some("theirs")).await;
        a.keep_own_name(&profile).unwrap();
        assert_eq!(suggested(&a, &profile), None);
        assert_eq!(name(&a).as_deref(), Some("ours"));
        a.set_hidden_tags(&profile, &[]).unwrap();
        until(|| {
            b.load_profile(&profile)
                .is_ok_and(|p| p.hidden_tags.is_empty())
        })
        .await;
        assert_eq!(name(&b).as_deref(), Some("theirs"));
        assert_eq!(suggested(&a, &profile), None);

        // a copy is a's own
        let copy = a.duplicate_profile(&profile, "copy").unwrap();
        assert!(a_node.synced_profile(&copy).unwrap().is_none());
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert!(b.load_profile(&copy).is_err());

        // deleted on a, it stays on b, which a stops syncing with
        a.remove_profile(&profile).unwrap();
        until(|| a_node.synced_profile(&profile).unwrap().is_none()).await;
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(name(&b).as_deref(), Some("theirs"));
    };
    both_running((&a_node, &a), (&b_node, &b), steps).await;

    a_node.shutdown().await.unwrap();
    b_node.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_name_taken_there_doesnt_stop_it_syncing() {
    let tmp = tempfile::tempdir().unwrap();
    let a = patchwork(&tmp.path().join("a"));
    let profile = a.create_profile("my-game", "taken").unwrap();
    let a_node = node(&a).await;
    let ticket = a_node
        .share(&a, &profile, true, Addresses::Included)
        .await
        .unwrap();
    // b has one of its own by that name, and by the one a suggests later
    let b = patchwork(&tmp.path().join("b"));
    b.create_profile("my-game", "taken").unwrap();
    b.create_profile("my-game", "later").unwrap();
    let b_node = node(&b).await;
    b_node.join(&b, &ticket, TIMEOUT).await.unwrap();
    let on_b = b.load_profile(&profile).unwrap();
    assert_eq!(on_b.name, "taken 2");
    assert_eq!(suggested(&b, &profile), None);

    a.rename_profile(&profile, "later", true).unwrap();
    a.set_hidden_tags(&profile, &["library".to_owned()])
        .unwrap();
    let (a_out, b_out) = tokio::join!(
        a_node.sync_once(&a, Duration::from_secs(5)),
        b_node.sync_once(&b, Duration::from_secs(5)),
    );
    a_out.unwrap();
    b_out.unwrap();
    let on_b = b.load_profile(&profile).unwrap();
    assert_eq!(on_b.name, "taken 2");
    assert_eq!(on_b.hidden_tags, ["library"]);
    assert_eq!(suggested(&b, &profile).as_deref(), Some("later"));
    // taking it says it's taken, rather than having two
    assert!(b.take_shared_name(&profile).is_err());

    a_node.shutdown().await.unwrap();
    b_node.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn your_name_for_it_follows_you_to_your_other_computers() {
    let tmp = tempfile::tempdir().unwrap();
    let a = patchwork(&tmp.path().join("a"));
    let profile = a.create_profile("my-game", "default").unwrap();
    let a_node = node(&a).await;
    // shared with a friend, so it's synced, then a links another computer
    let friend = patchwork(&tmp.path().join("friend"));
    let friend_node = node(&friend).await;
    let ticket = a_node
        .share(&a, &profile, true, Addresses::Included)
        .await
        .unwrap();
    friend_node.join(&friend, &ticket, TIMEOUT).await.unwrap();
    let b = patchwork(&tmp.path().join("b"));
    let b_node = node(&b).await;
    let ticket = a_node.link_devices(&a).await.unwrap();
    b_node.join(&b, &ticket, TIMEOUT).await.unwrap();

    let name = |pw: &Patchwork| pw.load_profile(&profile).map(|p| p.name).ok();
    let steps = async {
        until(|| name(&b).is_some()).await;
        a.rename_profile(&profile, "mine", false).unwrap();
        until(|| name(&b).as_deref() == Some("mine")).await;
        assert_eq!(suggested(&b, &profile), None);
    };
    both_running((&a_node, &a), (&b_node, &b), steps).await;
    friend_node
        .sync_once(&friend, Duration::from_secs(2))
        .await
        .ok();
    assert_eq!(name(&friend).as_deref(), Some("default"));

    a_node.shutdown().await.unwrap();
    b_node.shutdown().await.unwrap();
    friend_node.shutdown().await.unwrap();
}
