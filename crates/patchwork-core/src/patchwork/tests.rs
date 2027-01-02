use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering::SeqCst;

use super::*;
use crate::relpath::RelPath;
use crate::set::FolderSource;
use crate::source::SoftDependency;

fn known_summary(latest: &str, fetched: &str) -> KnownSummary {
    KnownSummary {
        id: "a-b".to_owned(),
        fetched: fetched.parse().unwrap(),
        summary: Some(ModSummary {
            source: "thunderstore".to_owned(),
            id: "a-b".to_owned(),
            name: "b".to_owned(),
            url: None,
            author: None,
            author_url: None,
            summary: None,
            icon_url: None,
            downloads: None,
            rating: None,
            updated: None,
            latest_version: Some(latest.to_owned()),
            file: None,
            categories: Vec::new(),
        }),
    }
}

fn known_versions(newest: &str, fetched: &str) -> KnownVersions {
    KnownVersions {
        id: "a-b".to_owned(),
        fetched: fetched.parse().unwrap(),
        versions: Versions::newest_first([newest.to_owned(), "1.0.0".to_owned()]),
    }
}

#[test]
fn summary_is_behind_once_later_versions_have_a_newer_one() {
    let s = known_summary("1.1.0", "2026-10-01T00:00:00Z");
    let later = "2026-10-02T00:00:00Z";
    assert!(s.is_behind(&known_versions("1.2.0", later)));
    assert!(!s.is_behind(&known_versions("1.1.0", later)));
    // versions from before the summary was fetched don't count
    let earlier = "2026-09-30T00:00:00Z";
    assert!(!s.is_behind(&known_versions("1.2.0", earlier)));
}

#[test]
fn updates_go_to_the_latest_version() {
    let versions = Versions::newest_first(["2.08".to_owned(), "2.07".to_owned()]);
    let newer = |current| versions.newer(Channel::Release, current);
    assert_eq!(newer(Some("2.07")), Some("2.08"));
    assert_eq!(newer(Some("2.08")), None);
    // a mod at no version in particular has nothing to compare
    assert_eq!(newer(None), None);
    assert_eq!(
        Versions::default().newer(Channel::Release, Some("2.08")),
        None
    );
}

/// Answers one HTTP request with `status` and `body`, returning its URL.
fn serve_once(status: &'static str, body: &'static [u8]) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/mod.zip", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0; 1024];
        let _ = stream.read(&mut request).unwrap();
        write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .unwrap();
        stream.write_all(body).unwrap();
    });
    url
}

pub(super) struct NoDeployer;

impl Deployer for NoDeployer {
    fn kind(&self) -> &str {
        "none"
    }

    fn plan(&self, _: &DeployContext<'_>, _: &[InstalledMod]) -> Result<deploy::DesiredState> {
        Ok(Default::default())
    }
}

/// Stands in for patchwork-deployers' `rules`, which builtin games like
/// Lethal Company use: without a deployer of their kind, they're left out of
/// the registry.
struct FakeRules;

impl Deployer for FakeRules {
    fn kind(&self) -> &str {
        "rules"
    }

    fn plan(&self, _: &DeployContext<'_>, _: &[InstalledMod]) -> Result<deploy::DesiredState> {
        Ok(Default::default())
    }
}

#[test]
fn games_whose_deployer_is_missing_are_left_out() {
    let tmp = tempfile::tempdir().unwrap();
    let without = Patchwork::builder(Paths::rooted(tmp.path()))
        .deployer(NoDeployer)
        .open()
        .unwrap();
    assert!(without.registry().game("lethal-company").is_err());
    drop(without);
    let with = Patchwork::builder(Paths::rooted(tmp.path()))
        .deployer(FakeRules)
        .open()
        .unwrap();
    assert!(with.registry().game("lethal-company").is_ok());
    with.reload_registry().unwrap();
    assert!(with.registry().game("lethal-company").is_ok());
}

pub(super) fn new_game(id: &str, kind: &str) -> GameDef {
    GameDef {
        kinds: Default::default(),
        tabs: Vec::new(),
        schema: 0,
        id: id.to_owned(),
        name: "My Game".to_owned(),
        description: None,
        image: None,
        banner: None,
        hidden: false,
        wip: Default::default(),
        accent: None,
        provided: Vec::new(),
        sources: BTreeMap::new(),
        deployer: crate::game::DeployerSpec {
            kind: kind.to_owned(),
            config: toml::Table::new(),
        },
        link: Default::default(),
        detect: Default::default(),
        versions: Default::default(),
        env: Default::default(),
        roots: Default::default(),
        launch: Default::default(),
        capture: None,
        instances: None,
        config: Vec::new(),
        ext: Default::default(),
    }
}

#[test]
fn added_games_are_saved_and_usable_straight_away() {
    let tmp = tempfile::tempdir().unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .deployer(NoDeployer)
        .deployer(FakeRules)
        .open()
        .unwrap();

    pw.add_game(new_game("my-game", "none")).unwrap();
    let entry = pw.registry().game("my-game").unwrap().clone();
    assert_eq!(entry.origin, crate::registry::Origin::User);
    assert_eq!(entry.value.schema, GAME_SCHEMA);
    pw.create_profile("my-game", "default").unwrap();

    let duplicate = pw.add_game(new_game("my-game", "none")).unwrap_err();
    assert!(duplicate.to_string().contains("already"), "{duplicate}");
    let builtin = pw.add_game(new_game("lethal-company", "none")).unwrap_err();
    assert!(builtin.to_string().contains("already"), "{builtin}");
    assert!(pw.add_game(new_game("My Game", "none")).is_err());
    assert!(pw.add_game(new_game("other", "missing")).is_err());
}

/// Resolves every mod to the same URL.
struct FixedUrl(String);

#[async_trait::async_trait]
impl Source for FixedUrl {
    fn id(&self) -> &str {
        "fixed"
    }

    async fn resolve(
        &self,
        _: &SourceContext<'_>,
        id: &str,
        _: Option<&str>,
    ) -> Result<crate::source::ResolvedMod> {
        Ok(crate::source::ResolvedMod {
            size: None,
            id: id.to_owned(),
            name: id.to_owned(),
            version: Some("1.0".to_owned()),
            artifact: ArtifactLocation::Url {
                url: self.0.clone(),
            },
            format: ArtifactFormat::File,
            dependencies: Vec::new(),
            soft_dependencies: Vec::new(),
            incompatible: Default::default(),
            game_versions: None,
            env: Default::default(),
            kind: None,
        })
    }
}

#[tokio::test]
async fn updating_skips_downloads_that_havent_changed() {
    let tmp = tempfile::tempdir().unwrap();
    // the server answers once, so a second download would fail
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .source(FixedUrl(serve_once("200 OK", b"mod bytes")))
        .deployer(NoDeployer)
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "none")).unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    let spec = ModSpec {
        source: "fixed".to_owned(),
        id: "a".to_owned(),
        version: None,
    };
    pw.add_mod(&profile, spec, None, true).await.unwrap();

    let first = pw.lock(&profile, true).await.unwrap();
    let second = pw.lock(&profile, true).await.unwrap();
    assert_eq!(first.mods[0].hash, second.mods[0].hash);
}

/// A lock cut short, say while downloading another mod, never saves its
/// lockfile; the next one finds what it did download without the lockfile.
#[tokio::test]
async fn downloads_outlive_a_lock_that_was_cut_short() {
    let tmp = tempfile::tempdir().unwrap();
    // the server answers once, so a second download would fail
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .source(FixedUrl(serve_once("200 OK", b"mod bytes")))
        .deployer(NoDeployer)
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "none")).unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    let spec = ModSpec {
        source: "fixed".to_owned(),
        id: "a".to_owned(),
        version: None,
    };
    pw.add_mod(&profile, spec, None, true).await.unwrap();

    let first = pw.lock(&profile, true).await.unwrap();
    fs::remove_file(pw.lock_file(&profile)).unwrap();
    let second = pw.lock(&profile, true).await.unwrap();
    assert_eq!(first.mods[0].hash, second.mods[0].hash);

    // nor is a stale entry trusted once the store has lost the file
    fs::remove_file(pw.lock_file(&profile)).unwrap();
    fs::remove_dir_all(tmp.path().join("data/store")).unwrap();
    assert!(pw.lock(&profile, true).await.is_err());
}

/// Locking records each download, for the profile it was for, and a
/// failure with why.
#[tokio::test]
async fn downloads_are_recorded() {
    for (status, failed) in [("200 OK", false), ("404 Not Found", true)] {
        let tmp = tempfile::tempdir().unwrap();
        let pw = Patchwork::builder(Paths::rooted(tmp.path()))
            .source(FixedUrl(serve_once(status, b"mod bytes")))
            .deployer(NoDeployer)
            .open()
            .unwrap();
        pw.add_game(new_game("my-game", "none")).unwrap();
        let profile = pw.create_profile("my-game", "default").unwrap();
        let spec = ModSpec {
            source: "fixed".to_owned(),
            id: "a".to_owned(),
            version: None,
        };
        pw.add_mod(&profile, spec, None, true).await.unwrap();
        assert_eq!(pw.lock(&profile, false).await.is_err(), failed);
        let history = pw.download_history();
        assert_eq!(history.len(), 1, "{history:?}");
        let record = &history[0];
        assert_eq!(record.profile, Some(profile.uuid));
        assert_eq!(record.game.as_deref(), Some("my-game"));
        assert_eq!(record.host.as_deref(), Some("127.0.0.1"));
        assert_eq!(record.error.is_some(), failed, "{record:?}");
        if !failed {
            assert_eq!(record.bytes, 9);
        }
        pw.clear_download_history().unwrap();
        assert!(pw.download_history().is_empty());
    }
}

/// Resolves every mod to a file of its own, which downloads from `url`, or
/// needs the user if there's no `url`. Counts how often it's asked. Takes
/// links like `own://<mod id>`, which download from `link_url`.
struct OwnFiles {
    url: Option<String>,
    link_url: Option<String>,
    downloads: Arc<AtomicUsize>,
    /// What the files the user downloads should be.
    expect: Option<crate::source::ExpectedFile>,
}

#[async_trait::async_trait]
impl Source for OwnFiles {
    fn id(&self) -> &str {
        "own"
    }

    async fn resolve(
        &self,
        _: &SourceContext<'_>,
        id: &str,
        _: Option<&str>,
    ) -> Result<crate::source::ResolvedMod> {
        Ok(crate::source::ResolvedMod {
            size: None,
            id: id.to_owned(),
            // `a/x` and `a/y` are two files of mod `a`
            name: id.split('/').next().unwrap().to_owned(),
            version: Some("1.0".to_owned()),
            artifact: ArtifactLocation::Source {
                file: "7".to_owned(),
                name: format!("{}.txt", id.replace('/', "-")),
            },
            format: ArtifactFormat::File,
            dependencies: Vec::new(),
            soft_dependencies: Vec::new(),
            incompatible: Default::default(),
            game_versions: None,
            env: Default::default(),
            kind: None,
        })
    }

    fn mod_id<'a>(&self, id: &'a str) -> &'a str {
        id.split('/').next().unwrap()
    }

    async fn download(&self, _: &SourceContext<'_>, id: &str, file: &str) -> Result<Download> {
        assert_eq!(file, "7");
        self.downloads.fetch_add(1, SeqCst);
        Ok(match &self.url {
            Some(url) => Download::Url(url.clone()),
            None => Download::NeedsUser {
                page: format!("https://example.com/{id}"),
                expect: self.expect.clone(),
            },
        })
    }

    async fn accept_link(
        &self,
        _: &SourceContext<'_>,
        link: &str,
    ) -> Result<Option<crate::source::Handoff>> {
        Ok(link
            .strip_prefix("own://")
            .map(|id| crate::source::Handoff {
                id: id.to_owned(),
                file: "7".to_owned(),
                url: self.link_url.clone().unwrap(),
            }))
    }
}

/// A profile with mods `ids` from [`OwnFiles`], and its download count.
async fn own_files_profile(
    tmp: &Path,
    url: Option<String>,
    ids: &[&str],
) -> (Patchwork, ProfileRef, Arc<AtomicUsize>) {
    let downloads = Arc::new(AtomicUsize::new(0));
    let source = OwnFiles {
        link_url: url.clone(),
        url,
        downloads: downloads.clone(),
        expect: None,
    };
    own_files_with(tmp, source, ids).await
}

/// A profile with mods `ids` from `source`, and its download count.
async fn own_files_with(
    tmp: &Path,
    source: OwnFiles,
    ids: &[&str],
) -> (Patchwork, ProfileRef, Arc<AtomicUsize>) {
    let downloads = source.downloads.clone();
    let paths = Paths {
        browser_downloads: Some(tmp.join("browser")),
        ..Paths::rooted(tmp)
    };
    let pw = Patchwork::builder(paths)
        .source(source)
        .deployer(NoDeployer)
        .open()
        .unwrap();
    let mut game = new_game("my-game", "none");
    game.sources.insert("own".to_owned(), toml::Table::new());
    pw.add_game(game).unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    for id in ids {
        let spec = ModSpec {
            source: "own".to_owned(),
            id: id.to_string(),
            version: None,
        };
        pw.add_mod(&profile, spec, None, true).await.unwrap();
    }
    (pw, profile, downloads)
}

/// [`OwnFiles`]' mods, which can't be downloaded without a key.
struct KeyNeeded;

#[async_trait::async_trait]
impl Source for KeyNeeded {
    fn id(&self) -> &str {
        "own"
    }

    async fn resolve(
        &self,
        _: &SourceContext<'_>,
        _: &str,
        _: Option<&str>,
    ) -> Result<crate::source::ResolvedMod> {
        unreachable!()
    }

    async fn download(&self, _: &SourceContext<'_>, _: &str, _: &str) -> Result<Download> {
        Err(Error::blocked(
            "own needs a key",
            "Own needs a key",
            "Add one in Settings.",
            crate::fix::Fix::SourceSettings {
                source: "own".to_owned(),
                name: "Own".to_owned(),
            },
        ))
    }
}

/// A locked mod that can't be downloaded in the background because
/// something's in the way is an issue with a fix, rather than a warning.
#[tokio::test]
async fn a_blocked_download_is_an_issue() {
    let tmp = tempfile::tempdir().unwrap();
    let url = serve_once("200 OK", b"mod bytes");
    let (pw, profile, _) = own_files_profile(tmp.path(), Some(url), &["a"]).await;
    pw.lock(&profile, false).await.unwrap();
    drop(pw);
    fs::remove_dir_all(tmp.path().join("data/store")).unwrap();

    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .source(KeyNeeded)
        .deployer(NoDeployer)
        .open()
        .unwrap();
    let blocked = |pw: &Patchwork| {
        pw.issues(&profile)
            .unwrap()
            .into_iter()
            .filter(|i| matches!(i.kind, crate::issue::IssueKind::DownloadBlocked { .. }))
            .collect::<Vec<_>>()
    };
    // nothing's downloaded for a game that isn't set up here, so nothing's
    // in the way yet
    pw.download_locked(&profile).await.unwrap();
    assert!(blocked(&pw).is_empty());

    set_up_game(&pw, tmp.path());
    pw.download_locked(&profile).await.unwrap();
    let blocked = blocked(&pw);
    assert_eq!(blocked.len(), 1);
    assert_eq!(blocked[0].mods, ["a"]);
    assert_eq!(blocked[0].severity, crate::issue::Severity::Error);
    assert_eq!(
        blocked[0].message,
        "`a` can't be downloaded: Own needs a key"
    );
    assert_eq!(blocked[0].fix, Some(crate::fix::Fix::Lock));
    // downloading them shows the blocker itself
    let err = pw.lock(&profile, false).await.unwrap_err();
    assert!(matches!(
        err.fix(),
        Some(crate::fix::Fix::SourceSettings { .. })
    ));
}

/// A locked mod whose file isn't here (a profile synced from another PC,
/// for a game that isn't set up here) offers to download it, rather than
/// failing on the missing file in the store.
#[tokio::test]
async fn a_mod_not_downloaded_here_offers_to_download_it() {
    let tmp = tempfile::tempdir().unwrap();
    let url = serve_once("200 OK", b"mod bytes");
    let (pw, profile, _) = own_files_profile(tmp.path(), Some(url), &["a"]).await;
    pw.lock(&profile, false).await.unwrap();
    fs::remove_dir_all(tmp.path().join("data/store")).unwrap();

    let err = pw.mod_options(&profile, "a", None, None).unwrap_err();
    assert_eq!(err.fix(), Some(crate::fix::Fix::Lock));
    assert_eq!(err.to_string(), "`a` hasn't been downloaded yet");
}

#[tokio::test]
async fn names_another_file_of_a_mod_after_the_file() {
    let tmp = tempfile::tempdir().unwrap();
    let (pw, profile, _) = own_files_profile(tmp.path(), None, &["a/main"]).await;
    let spec = |id: &str| ModSpec {
        source: "own".to_owned(),
        id: id.to_owned(),
        version: None,
    };
    let added = pw.add_mod(&profile, spec("a/preloader"), None, true).await;
    assert_eq!(added.unwrap().name, "a (a-preloader.txt)");
    // the same file twice is still refused
    let err = pw.add_mod(&profile, spec("a/main"), None, true).await;
    assert!(
        err.unwrap_err()
            .to_string()
            .contains("already has that mod")
    );
    // and a name asked for is kept to
    let err = pw
        .add_mod(&profile, spec("a/third"), Some("a".to_owned()), true)
        .await;
    assert!(err.unwrap_err().to_string().contains("named `a`"));
}

fn pending(err: Error) -> Vec<PendingDownload> {
    match err {
        Error::NeedsDownload(pending) => pending,
        err => panic!("expected NeedsDownload, got {err}"),
    }
}

#[tokio::test]
async fn source_files_are_downloaded_once() {
    let tmp = tempfile::tempdir().unwrap();
    let url = serve_once("200 OK", b"mod bytes");
    let (pw, profile, downloads) = own_files_profile(tmp.path(), Some(url), &["a"]).await;

    let first = pw.lock(&profile, true).await.unwrap();
    let second = pw.lock(&profile, true).await.unwrap();
    assert_eq!(first.mods[0].hash, second.mods[0].hash);
    assert_eq!(first.mods[0].artifact.file_name(), "a.txt");
    assert_eq!(downloads.load(SeqCst), 1);

    // a lockfile lost along with the store's copy of its download still
    // finds the file through the source, rather than trusting a stale entry
    fs::remove_dir_all(tmp.path().join("data/store")).unwrap();
    let err = pw.lock(&profile, false).await.unwrap_err();
    assert!(err.to_string().contains("mod.zip"), "{err}");
    assert_eq!(downloads.load(SeqCst), 2);
}

#[tokio::test]
async fn every_download_the_user_has_to_do_is_listed_at_once() {
    let tmp = tempfile::tempdir().unwrap();
    let (pw, profile, _) = own_files_profile(tmp.path(), None, &["a", "b"]).await;

    let err = pw.lock(&profile, false).await.unwrap_err();
    assert!(err.to_string().contains("https://example.com/b"), "{err}");
    let pending = pending(err);
    assert_eq!(
        pending[0],
        PendingDownload {
            name: "a".to_owned(),
            page: "https://example.com/a".to_owned(),
            file: SourceFile {
                game: "my-game".to_owned(),
                source: "own".to_owned(),
                id: "a".to_owned(),
                file: "7".to_owned(),
            },
            expect: None,
        }
    );
    assert_eq!(pending[1].name, "b");
    assert!(pw.load_lock(&profile).unwrap().is_none());
}

#[tokio::test]
async fn provided_files_are_used_by_the_next_lock() {
    let tmp = tempfile::tempdir().unwrap();
    let (pw, profile, _) = own_files_profile(tmp.path(), None, &["a", "b"]).await;
    let file = tmp.path().join("a.zip");
    fs::write(&file, b"a bytes").unwrap();

    let pending = pending(pw.lock(&profile, false).await.unwrap_err());
    let hash = pw.provide(&pending[0], &file).unwrap();
    let still = self::pending(pw.lock(&profile, false).await.unwrap_err());
    assert_eq!(still.len(), 1);
    assert_eq!(still[0].name, "b");

    fs::write(&file, b"b bytes").unwrap();
    pw.provide(&still[0], &file).unwrap();
    let lock = pw.lock(&profile, false).await.unwrap();
    assert_eq!(lock.mods[0].hash, hash);
    assert_ne!(lock.mods[1].hash, hash);
}

/// A source that says what its files will be has them found in the
/// browser's downloads folder, under whatever name, and refuses others.
#[tokio::test]
async fn expected_files_are_picked_up_from_the_downloads_folder() {
    use sha1::{Digest, Sha1};
    let tmp = tempfile::tempdir().unwrap();
    let bytes = b"the mod's bytes";
    let source = OwnFiles {
        url: None,
        link_url: None,
        downloads: Default::default(),
        expect: Some(crate::source::ExpectedFile {
            name: "a.jar".to_owned(),
            size: bytes.len() as u64,
            sha1: Some(format!("{:x}", Sha1::digest(bytes))),
        }),
    };
    let (pw, profile, _) = own_files_with(tmp.path(), source, &["a"]).await;
    let browser = tmp.path().join("browser");
    fs::create_dir_all(&browser).unwrap();

    let pending = pending(pw.lock(&profile, false).await.unwrap_err());
    assert!(pending[0].expect.is_some());
    assert!(pw.pick_up_downloads(&pending).is_empty());
    // the wrong file, of the right size, under the right name
    let wrong = browser.join("a.jar");
    fs::write(&wrong, b"the mod's bites").unwrap();
    let err = pw.provide(&pending[0], &wrong).unwrap_err();
    assert!(err.to_string().contains("isn't the file"), "{err}");
    assert!(pw.pick_up_downloads(&pending).is_empty());

    // renamed, as a browser does when the name's taken
    fs::write(browser.join("a (1).jar"), bytes).unwrap();
    let lock = pw.lock(&profile, false).await.unwrap();
    assert_eq!(lock.mods[0].hash, ContentHash::of(bytes));
}

#[tokio::test]
async fn updates_waiting_on_downloads_are_remembered() {
    let tmp = tempfile::tempdir().unwrap();
    let (pw, profile, _) = own_files_profile(tmp.path(), None, &["a", "b"]).await;
    let file = tmp.path().join("mod.zip");
    let provide_all = |pending: Vec<PendingDownload>| {
        for (i, p) in pending.iter().enumerate() {
            fs::write(&file, format!("bytes {i}")).unwrap();
            pw.provide(p, &file).unwrap();
        }
    };
    provide_all(pending(pw.lock(&profile, false).await.unwrap_err()));
    pw.lock(&profile, false).await.unwrap();
    fs::remove_dir_all(tmp.path().join("data/store")).unwrap();

    let keys = |k: &[&str]| k.iter().map(|k| k.to_string()).collect::<Vec<_>>();
    let err = pw
        .update_mods(&profile, &keys(&["own:a"]))
        .await
        .unwrap_err();
    assert_eq!(pending(err).len(), 2);
    assert_eq!(pw.waiting_updates(&profile).unwrap(), keys(&["own:a"]));
    // a second update joins the first
    let err = pw
        .update_mods(&profile, &keys(&["own:b"]))
        .await
        .unwrap_err();
    let still = pending(err);
    assert_eq!(
        pw.waiting_updates(&profile).unwrap(),
        keys(&["own:a", "own:b"])
    );

    // and once the files are here, both are done
    provide_all(still);
    pw.update_mods(&profile, &[]).await.unwrap();
    assert!(pw.waiting_updates(&profile).unwrap().is_empty());
}

/// Like [`OwnFiles`] without a `url`, but its mods' newest version is
/// `1.<newest>`, file `<newest>`, so they can be updated. Mods asked for at
/// a version get that one.
struct Releases {
    newest: Arc<AtomicUsize>,
}

#[async_trait::async_trait]
impl Source for Releases {
    fn id(&self) -> &str {
        "own"
    }

    fn lists_versions(&self) -> bool {
        true
    }

    async fn resolve(
        &self,
        _: &SourceContext<'_>,
        id: &str,
        version: Option<&str>,
    ) -> Result<crate::source::ResolvedMod> {
        let n = match version {
            Some(v) => v.trim_start_matches("1.").parse().unwrap(),
            None => self.newest.load(SeqCst),
        };
        Ok(crate::source::ResolvedMod {
            size: None,
            id: id.to_owned(),
            name: id.to_owned(),
            version: Some(format!("1.{n}")),
            artifact: ArtifactLocation::Source {
                file: n.to_string(),
                name: format!("{id}-{n}.txt"),
            },
            format: ArtifactFormat::File,
            dependencies: Vec::new(),
            soft_dependencies: Vec::new(),
            incompatible: Default::default(),
            game_versions: None,
            env: Default::default(),
            kind: None,
        })
    }

    async fn download(&self, _: &SourceContext<'_>, id: &str, _: &str) -> Result<Download> {
        Ok(Download::NeedsUser {
            page: format!("https://example.com/{id}"),
            expect: None,
        })
    }
}

/// A profile with mods `a` and `b` from [`Releases`], locked at 1.1 with
/// their files here, and a way to make `1.<n>` the newest.
async fn releases_profile(tmp: &Path) -> (Patchwork, ProfileRef, Arc<AtomicUsize>) {
    let newest = Arc::new(AtomicUsize::new(1));
    let pw = Patchwork::builder(Paths::rooted(tmp))
        .source(Releases {
            newest: newest.clone(),
        })
        .deployer(NoDeployer)
        .open()
        .unwrap();
    let mut game = new_game("my-game", "none");
    game.sources.insert("own".to_owned(), toml::Table::new());
    pw.add_game(game).unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    for id in ["a", "b"] {
        let spec = ModSpec {
            source: "own".to_owned(),
            id: id.to_owned(),
            version: None,
        };
        pw.add_mod(&profile, spec, None, true).await.unwrap();
    }
    let pending = pending(pw.lock(&profile, false).await.unwrap_err());
    provide(&pw, tmp, &pending);
    pw.lock(&profile, false).await.unwrap();
    (pw, profile, newest)
}

/// Hands patchwork a file for each of `pending`, each with its own bytes.
fn provide(pw: &Patchwork, tmp: &Path, pending: &[PendingDownload]) {
    let file = tmp.join("download.zip");
    for p in pending {
        fs::write(&file, format!("{}:{}", p.file.id, p.file.file)).unwrap();
        pw.provide(p, &file).unwrap();
    }
}

fn locked_version(pw: &Patchwork, profile: &ProfileRef, name: &str) -> String {
    let lock = pw.load_lock(profile).unwrap().unwrap();
    let m = lock.mods.iter().find(|m| m.name == name).unwrap();
    m.version.clone().unwrap()
}

#[tokio::test]
async fn updates_that_can_go_ahead_do_while_others_wait() {
    let tmp = tempfile::tempdir().unwrap();
    let (pw, profile, newest) = releases_profile(tmp.path()).await;
    newest.store(2, SeqCst);
    // b's new file is here already; a's has to be downloaded
    let b2 = PendingDownload {
        name: "b".to_owned(),
        page: String::new(),
        file: SourceFile {
            game: "my-game".to_owned(),
            source: "own".to_owned(),
            id: "b".to_owned(),
            file: "2".to_owned(),
        },
        expect: None,
    };
    provide(&pw, tmp.path(), &[b2]);

    let keys = |k: &[&str]| k.iter().map(|k| k.to_string()).collect::<Vec<_>>();
    let updated = pw
        .update_mods(&profile, &keys(&["own:a", "own:b"]))
        .await
        .unwrap();
    assert_eq!(locked_version(&pw, &profile, "b"), "1.2");
    assert_eq!(locked_version(&pw, &profile, "a"), "1.1");
    assert_eq!(updated.waiting.len(), 1);
    assert_eq!(updated.waiting[0].file.file, "2");
    assert_eq!(pw.waiting_updates(&profile).unwrap(), keys(&["own:a"]));

    // a plain lock leaves it waiting
    pw.lock(&profile, false).await.unwrap();
    assert_eq!(locked_version(&pw, &profile, "a"), "1.1");
    // finishing it asks for its download
    let still = pending(pw.finish_updates(&profile).await.unwrap_err());
    assert_eq!(still.len(), 1);
    assert_eq!(pw.waiting_updates(&profile).unwrap(), keys(&["own:a"]));
    provide(&pw, tmp.path(), &still);
    pw.finish_updates(&profile).await.unwrap();
    assert_eq!(locked_version(&pw, &profile, "a"), "1.2");
    assert!(pw.waiting_updates(&profile).unwrap().is_empty());
}

#[tokio::test]
async fn a_version_picked_waits_on_its_download_too() {
    let tmp = tempfile::tempdir().unwrap();
    let (pw, profile, _) = releases_profile(tmp.path()).await;
    pw.set_version(&profile, "a", Some("1.3".to_owned()))
        .unwrap();
    let updated = pw.update_mods(&profile, &[]).await.unwrap();
    assert_eq!(updated.waiting.len(), 1);
    assert_eq!(locked_version(&pw, &profile, "a"), "1.1");
    assert_eq!(
        pw.waiting_updates(&profile).unwrap(),
        vec!["own:a".to_owned()]
    );

    // and can be called off, putting the pin back being the caller's
    pw.unqueue_update(&profile, "own:a").unwrap();
    pw.set_version(&profile, "a", None).unwrap();
    pw.update_mods(&profile, &[]).await.unwrap();
    assert!(pw.waiting_updates(&profile).unwrap().is_empty());
    assert_eq!(locked_version(&pw, &profile, "a"), "1.1");
}

#[tokio::test]
async fn links_from_the_browser_download_their_file() {
    let tmp = tempfile::tempdir().unwrap();
    let url = serve_once("200 OK", b"mod bytes");
    let (pw, profile, downloads) = own_files_profile(tmp.path(), Some(url), &["a"]).await;

    assert_eq!(pw.accept_link("https://example.com").await.unwrap(), None);
    assert_eq!(pw.link_file("https://example.com").await.unwrap(), None);
    // which file it's for is known before it downloads, with the name its
    // progress comes under
    let linked = pw.link_file("own://a").await.unwrap().unwrap();
    assert_eq!(linked.name, linked.file.key());
    let file = pw.accept_link("own://a").await.unwrap().unwrap();
    assert_eq!(file, linked.file);
    assert_eq!(
        (file.game.as_str(), file.key()),
        ("my-game", "own:a".to_owned())
    );
    // the lock doesn't need the source to download it again
    pw.lock(&profile, false).await.unwrap();
    assert_eq!(downloads.load(SeqCst), 0);
}

/// A mod added with one of its files picked (`a/main`) needs the user to
/// download it, and the link the browser hands back only names mod `a`.
#[tokio::test]
async fn links_are_for_mods_added_with_a_file_picked() {
    let tmp = tempfile::tempdir().unwrap();
    let source = OwnFiles {
        url: None,
        link_url: Some(serve_once("200 OK", b"mod bytes")),
        downloads: Arc::new(AtomicUsize::new(0)),
        expect: None,
    };
    let (pw, profile, _) = own_files_with(tmp.path(), source, &["a/main"]).await;

    let pending = pending(pw.lock(&profile, false).await.unwrap_err());
    let linked = pw.link_file("own://a").await.unwrap().unwrap();
    // so the window can tell which pending download it's for
    assert_eq!(linked.file, pending[0].file);
    pw.download_linked(&linked).await.unwrap();
    let lock = pw.lock(&profile, false).await.unwrap();
    assert_eq!(lock.mods[0].id, "a/main");
}

/// Resolves every mod to `<id>-<version>.txt` in a folder, at whichever
/// version is current.
struct Versioned {
    dir: PathBuf,
    version: std::sync::Mutex<String>,
}

#[async_trait::async_trait]
impl Source for Versioned {
    fn id(&self) -> &str {
        "versioned"
    }

    async fn resolve(
        &self,
        _: &SourceContext<'_>,
        id: &str,
        requested: Option<&str>,
    ) -> Result<crate::source::ResolvedMod> {
        let current = self.version.lock().unwrap().clone();
        let version = requested.unwrap_or(&current).to_owned();
        let path = self.dir.join(format!("{id}-{version}.txt"));
        fs::write(&path, format!("{id} {version}")).unwrap();
        Ok(crate::source::ResolvedMod {
            size: None,
            id: id.to_owned(),
            name: id.to_owned(),
            version: Some(version),
            artifact: ArtifactLocation::Path { path },
            format: ArtifactFormat::File,
            dependencies: Vec::new(),
            soft_dependencies: Vec::new(),
            incompatible: Default::default(),
            game_versions: None,
            env: Default::default(),
            kind: None,
        })
    }
}

#[tokio::test]
async fn cleaning_the_store_keeps_what_is_used() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("mods");
    fs::create_dir_all(&dir).unwrap();
    let source = std::sync::Arc::new(Versioned {
        dir,
        version: std::sync::Mutex::new("1.0".to_owned()),
    });
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .source(SharedSource(source.clone()))
        .source(LocalFiles)
        .deployer(NoDeployer)
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "none")).unwrap();
    set_up_game(&pw, tmp.path());
    let profile = pw.create_profile("my-game", "default").unwrap();
    let spec = |id: &str| ModSpec {
        source: "versioned".to_owned(),
        id: id.to_owned(),
        version: None,
    };
    let local = tmp.path().join("local.txt");
    fs::write(&local, "local").unwrap();
    pw.add_mod(&profile, spec("a"), None, true).await.unwrap();
    pw.add_mod(&profile, spec("gone"), None, true)
        .await
        .unwrap();
    pw.add_mod(&profile, local_spec(&local), None, true)
        .await
        .unwrap();
    pw.apply(&pw.plan_deploy(&profile).await.unwrap()).unwrap();
    let hashes = |pw: &Patchwork| -> Vec<(String, ContentHash, ArtifactFormat)> {
        let lock = pw.load_lock(&profile).unwrap().unwrap();
        lock.mods
            .iter()
            .map(|m| (m.id.clone(), m.hash, m.format))
            .collect()
    };
    let before = hashes(&pw);

    // `a` updated, and `gone` and the local mod taken out, then deployed
    *source.version.lock().unwrap() = "2.0".to_owned();
    pw.lock(&profile, true).await.unwrap();
    let local_id = before
        .iter()
        .find(|(id, ..)| id != "a" && id != "gone")
        .unwrap();
    let local_name = pw
        .load_lock(&profile)
        .unwrap()
        .unwrap()
        .mods
        .into_iter()
        .find(|m| m.source == "local")
        .unwrap()
        .name;
    pw.remove_mods(&profile, &["gone".to_owned(), local_name])
        .unwrap();
    pw.apply(&pw.plan_deploy(&profile).await.unwrap()).unwrap();
    let after = hashes(&pw);
    assert_eq!(after.len(), 1);

    // nothing's old enough yet
    assert_eq!(pw.unused_store().unwrap().mods, 0);
    let found = pw.sweep_store(false, std::time::Duration::ZERO).unwrap();
    // updating locked `gone` 2.0 too, before it was taken out
    assert_eq!(found.mods, 3, "a 1.0 and both of gone");
    let removed = pw.sweep_store(true, std::time::Duration::ZERO).unwrap();
    assert_eq!(removed.mods, 3);
    assert!(removed.bytes > 0);

    let has = |(_, hash, format): &(String, ContentHash, ArtifactFormat)| {
        pw.store.contains(hash, *format)
    };
    assert!(has(&after[0]), "a 2.0 is locked");
    assert!(has(local_id), "local mods in the history are kept");
    let old: Vec<_> = before.iter().filter(|m| m.0 != local_id.0).collect();
    assert!(
        old.iter().all(|m| !has(m)),
        "a 1.0 and gone are only in the history"
    );
    assert_eq!(
        pw.sweep_store(false, std::time::Duration::ZERO)
            .unwrap()
            .mods,
        0
    );
}

#[tokio::test]
async fn updating_some_mods_leaves_the_rest_locked() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("mods");
    fs::create_dir_all(&dir).unwrap();
    let source = std::sync::Arc::new(Versioned {
        dir,
        version: std::sync::Mutex::new("1.0".to_owned()),
    });
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .source(SharedSource(source.clone()))
        .deployer(NoDeployer)
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "none")).unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    for id in ["a", "b"] {
        let spec = ModSpec {
            source: "versioned".to_owned(),
            id: id.to_owned(),
            version: None,
        };
        pw.add_mod(&profile, spec, None, true).await.unwrap();
    }
    pw.lock(&profile, false).await.unwrap();

    *source.version.lock().unwrap() = "2.0".to_owned();
    let lock = pw
        .lock_updating(&profile, &["versioned:a".to_owned()])
        .await
        .unwrap();
    let version = |id: &str| {
        let m = lock.mods.iter().find(|m| m.id == id).unwrap();
        m.version.clone().unwrap()
    };
    assert_eq!(version("a"), "2.0");
    assert_eq!(version("b"), "1.0");
}

/// Mods whose files changed upstream since they were locked, here without
/// them in the store (as on a second PC the lockfile synced to), stop
/// locking, all in one error, until the new files are accepted, which keeps
/// their versions.
#[tokio::test]
async fn changed_files_are_kept_out_until_accepted() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("mods");
    fs::create_dir_all(&dir).unwrap();
    let source = std::sync::Arc::new(Versioned {
        dir: dir.clone(),
        version: std::sync::Mutex::new("1.0".to_owned()),
    });
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .source(SharedSource(source.clone()))
        .deployer(NoDeployer)
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "none")).unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    for id in ["a", "b"] {
        let spec = ModSpec {
            source: "versioned".to_owned(),
            id: id.to_owned(),
            version: None,
        };
        pw.add_mod(&profile, spec, None, true).await.unwrap();
    }
    let before = pw.lock(&profile, false).await.unwrap().mods;

    for (m, id) in before.iter().zip(["a", "b"]) {
        fs::write(
            dir.join(format!("{id}-1.0.txt")),
            format!("{id} 1.0, repackaged"),
        )
        .unwrap();
        fs::remove_file(pw.store.path(&m.hash, m.format)).unwrap();
    }
    let err = pw.lock(&profile, false).await.unwrap_err();
    let Error::ArtifactChanged(changed) = &err else {
        panic!("locking should have stopped on the changed files: {err}");
    };
    assert_eq!(changed.len(), 2, "both changed mods are found at once");
    assert_eq!(
        err.to_string(),
        "`a` and `b` changed since they were locked"
    );
    let keys = vec!["versioned:a".to_owned(), "versioned:b".to_owned()];
    let names = vec!["a".to_owned(), "b".to_owned()];
    let blocker = err.blocker().unwrap();
    assert_eq!(blocker.title, "2 mods changed since they were locked");
    assert_eq!(
        blocker.fixes,
        [
            crate::fix::Fix::AcceptChanged {
                keys: keys.clone(),
                names: names.clone(),
            },
            crate::fix::Fix::UpdateMods {
                keys: keys.clone(),
                names: names.clone(),
            },
            crate::fix::Fix::RemoveMods { names },
        ]
    );
    let crate::error::ArtifactChanged { expected, got, .. } = changed[0].clone();
    assert_eq!(expected, before[0].hash);
    assert_ne!(got, before[0].hash);

    let accepted = pw.accept_changed(&profile, &keys).await.unwrap();
    assert_eq!(accepted, ["a", "b"]);
    let after = pw.lock(&profile, false).await.unwrap().mods[0].clone();
    assert_eq!(after.hash, got);
    assert_eq!(after.version.as_deref(), Some("1.0"));
}

/// A changed mod the profile pins can't be updated, and one that's only a
/// dependency can't be removed, so neither is offered.
#[test]
fn a_changed_file_only_offers_what_applies() {
    let changed = |in_profile, pinned| crate::error::ArtifactChanged {
        key: "s:a".to_owned(),
        name: "A".to_owned(),
        version: Some("1.0".to_owned()),
        expected: crate::hash::ContentHash::of(b"old"),
        got: crate::hash::ContentHash::of(b"new"),
        in_profile,
        pinned,
    };
    let labels = |c| {
        Error::ArtifactChanged(vec![c])
            .blocker()
            .unwrap()
            .fixes
            .iter()
            .map(|f| f.label())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        labels(changed(true, false)),
        ["Use the new file", "Update to latest", "Remove A"]
    );
    assert_eq!(
        labels(changed(true, true)),
        ["Use the new file", "Remove A"]
    );
    assert_eq!(
        labels(changed(false, false)),
        ["Use the new file", "Update to latest"]
    );
}

/// A changed file found while downloading a synced lockfile is an issue
/// with a fix until it's accepted, rather than just a warning.
#[tokio::test]
async fn a_changed_file_found_downloading_is_an_issue() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("mods");
    fs::create_dir_all(&dir).unwrap();
    let source = std::sync::Arc::new(Versioned {
        dir: dir.clone(),
        version: std::sync::Mutex::new("1.0".to_owned()),
    });
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .source(SharedSource(source.clone()))
        .deployer(NoDeployer)
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "none")).unwrap();
    set_up_game(&pw, tmp.path());
    let profile = pw.create_profile("my-game", "default").unwrap();
    let spec = ModSpec {
        source: "versioned".to_owned(),
        id: "a".to_owned(),
        version: None,
    };
    pw.add_mod(&profile, spec, None, true).await.unwrap();
    let before = pw.lock(&profile, false).await.unwrap().mods[0].clone();
    let changed = |pw: &Patchwork| {
        pw.issues(&profile)
            .unwrap()
            .into_iter()
            .filter(|i| matches!(i.kind, crate::issue::IssueKind::ArtifactChanged { .. }))
            .collect::<Vec<_>>()
    };
    assert!(changed(&pw).is_empty());

    fs::write(dir.join("a-1.0.txt"), "a 1.0, repackaged").unwrap();
    fs::remove_file(pw.store.path(&before.hash, before.format)).unwrap();
    pw.download_locked(&profile).await.unwrap();
    let issues = changed(&pw);
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].severity, crate::issue::Severity::Error);
    let Some(crate::fix::Fix::AcceptChanged { keys, .. }) = issues[0].fix.clone() else {
        panic!("{:?}", issues[0].fix);
    };
    let json = serde_json::to_value(&issues[0]).unwrap();
    assert_eq!(json["fix"]["type"], "acceptChanged");
    assert_eq!(json["fix"]["label"], "Use the new file");

    pw.accept_changed(&profile, &keys).await.unwrap();
    assert!(changed(&pw).is_empty());
}

/// Lists the same versions for every mod, counting how often it's asked.
struct SlowVersions(std::sync::Arc<AtomicUsize>);

#[async_trait::async_trait]
impl Source for SlowVersions {
    fn id(&self) -> &str {
        "slow"
    }

    async fn resolve(
        &self,
        _: &SourceContext<'_>,
        _: &str,
        _: Option<&str>,
    ) -> Result<crate::source::ResolvedMod> {
        unimplemented!()
    }

    fn lists_versions(&self) -> bool {
        true
    }

    async fn versions(&self, _: &SourceContext<'_>, _: &str) -> Result<Versions> {
        self.0.fetch_add(1, SeqCst);
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        Ok(Versions::newest_first(["2.0".to_owned(), "1.0".to_owned()]))
    }
}

/// Lists whatever versions it's given, newest first.
struct ListedVersions(std::sync::Arc<Mutex<Vec<String>>>);

#[async_trait::async_trait]
impl Source for ListedVersions {
    fn id(&self) -> &str {
        "listed"
    }

    async fn resolve(
        &self,
        _: &SourceContext<'_>,
        _: &str,
        _: Option<&str>,
    ) -> Result<crate::source::ResolvedMod> {
        unimplemented!()
    }

    fn lists_versions(&self) -> bool {
        true
    }

    async fn versions(&self, _: &SourceContext<'_>, _: &str) -> Result<Versions> {
        Ok(Versions::newest_first(self.0.lock().unwrap().clone()))
    }
}

#[tokio::test]
async fn a_mod_is_told_only_about_versions_not_yet_seen() {
    let tmp = tempfile::tempdir().unwrap();
    let listed = std::sync::Arc::new(Mutex::new(vec!["1.1".to_owned(), "1.0".to_owned()]));
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .source(ListedVersions(listed.clone()))
        .deployer(NoDeployer)
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "none")).unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    let mut loaded = pw.load_profile(&profile).unwrap();
    loaded.mods.push(ProfileMod {
        kind: None,
        name: "mod".to_owned(),
        source: "listed".to_owned(),
        id: "a".to_owned(),
        version: None,
        seen: None,
        ignore_updates: false,
        channel: None,
        enabled: true,
        priority: 0,
        game_versions: None,
        ext: Default::default(),
        replaces: Vec::new(),
        ignores: Vec::new(),
        edits: Default::default(),
        folder: None,
    });
    pw.save_profile(&profile, &loaded).unwrap();
    let lookup = pw.lookup(&loaded).unwrap();
    let update = || {
        let loaded = pw.load_profile(&profile).unwrap();
        pw.known_update(
            &lookup,
            loaded.channel_of(&loaded.mods[0]),
            &loaded.mods[0],
            None,
        )
    };
    pw.versions(&lookup, "listed", "a").await.unwrap();

    // pinning to an older version than the latest known means it's been seen
    pw.set_version(&profile, "mod", Some("1.0".to_owned()))
        .unwrap();
    assert_eq!(
        pw.load_profile(&profile).unwrap().mods[0].seen.as_deref(),
        Some("1.1")
    );
    assert_eq!(update(), None);

    // a newer one is pointed out until it's dismissed
    listed.lock().unwrap().insert(0, "1.2".to_owned());
    pw.versions(&lookup, "listed", "a").await.unwrap();
    assert_eq!(update().as_deref(), Some("1.2"));
    pw.dismiss_update(&profile, "mod", "1.2").unwrap();
    assert_eq!(update(), None);
    listed.lock().unwrap().insert(0, "1.3".to_owned());
    pw.versions(&lookup, "listed", "a").await.unwrap();
    assert_eq!(update().as_deref(), Some("1.3"));

    // ignoring its updates hides every newer one, until it's unpinned
    pw.set_ignore_updates(&profile, "mod", true).unwrap();
    assert_eq!(update(), None);
    listed.lock().unwrap().insert(0, "1.4".to_owned());
    pw.versions(&lookup, "listed", "a").await.unwrap();
    assert_eq!(update(), None);
    pw.set_ignore_updates(&profile, "mod", false).unwrap();
    assert_eq!(update().as_deref(), Some("1.4"));
    pw.set_ignore_updates(&profile, "mod", true).unwrap();
    pw.set_version(&profile, "mod", None).unwrap();
    assert!(!pw.load_profile(&profile).unwrap().mods[0].ignore_updates);
    assert!(pw.set_ignore_updates(&profile, "mod", true).is_err());

    // pinning to the latest leaves nothing seen, and unpinning forgets it
    pw.set_version(&profile, "mod", Some("1.4".to_owned()))
        .unwrap();
    assert_eq!(pw.load_profile(&profile).unwrap().mods[0].seen, None);
    pw.set_version(&profile, "mod", Some("1.0".to_owned()))
        .unwrap();
    pw.set_version(&profile, "mod", None).unwrap();
    assert_eq!(pw.load_profile(&profile).unwrap().mods[0].seen, None);

    // one that follows the latest can ignore an update until a newer one's out
    let lock = Lockfile {
        schema: 2,
        game: LockedGame {
            env: Default::default(),
            id: "my-game".to_owned(),
        },
        mods: vec![LockedMod {
            name: "mod".to_owned(),
            source: "listed".to_owned(),
            id: "a".to_owned(),
            requested: None,
            version: Some("1.3".to_owned()),
            hash: ContentHash::of(b"1.3"),
            format: ArtifactFormat::File,
            artifact: ArtifactLocation::Path {
                path: tmp.path().join("a"),
            },
            dependencies: Vec::new(),
            soft_dependencies: Vec::new(),
            incompatible: Default::default(),
            requires: BTreeMap::new(),
            game_versions: None,
            env: Default::default(),
            kind: None,
            replaced: Default::default(),
            without: Vec::new(),
            added: Vec::new(),
        }],
    };
    let auto_update = || {
        let loaded = pw.load_profile(&profile).unwrap();
        let m = &loaded.mods[0];
        pw.known_update(&lookup, loaded.channel_of(m), m, Some(&lock))
    };
    assert_eq!(auto_update().as_deref(), Some("1.4"));
    pw.dismiss_update(&profile, "mod", "1.4").unwrap();
    assert_eq!(auto_update(), None);
    listed.lock().unwrap().insert(0, "1.5".to_owned());
    pw.versions(&lookup, "listed", "a").await.unwrap();
    assert_eq!(auto_update().as_deref(), Some("1.5"));
}

#[tokio::test]
async fn versions_being_fetched_are_waited_on_not_fetched_again() {
    let tmp = tempfile::tempdir().unwrap();
    let fetches = std::sync::Arc::new(AtomicUsize::new(0));
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .source(SlowVersions(fetches.clone()))
        .deployer(NoDeployer)
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "none")).unwrap();

    let (a, b) = futures_util::future::join(
        pw.versions(&Lookup::game("my-game"), "slow", "a"),
        pw.versions(&Lookup::game("my-game"), "slow", "a"),
    )
    .await;
    let newest_first =
        |v: Versions| -> Vec<String> { v.numbers_newest_first().map(str::to_owned).collect() };
    assert_eq!(newest_first(a.unwrap()), ["2.0", "1.0"]);
    assert_eq!(newest_first(b.unwrap()), ["2.0", "1.0"]);
    assert_eq!(fetches.load(SeqCst), 1);

    // ones fetched recently enough are used as they are
    let since = Timestamp::now() - SignedDuration::from_mins(5);
    pw.versions_since(&Lookup::game("my-game"), "slow", "a", since)
        .await
        .unwrap();
    assert_eq!(fetches.load(SeqCst), 1);
    pw.versions(&Lookup::game("my-game"), "slow", "a")
        .await
        .unwrap();
    assert_eq!(fetches.load(SeqCst), 2);
}

#[tokio::test]
async fn reverting_undoes_changes_since_the_last_deploy() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("mods");
    fs::create_dir_all(&dir).unwrap();
    let source = std::sync::Arc::new(Versioned {
        dir,
        version: std::sync::Mutex::new("1.0".to_owned()),
    });
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .source(SharedSource(source.clone()))
        .deployer(NoDeployer)
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "none")).unwrap();
    let game = tmp.path().join("game");
    fs::create_dir_all(&game).unwrap();
    pw.set_game_path("my-game", &game).unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    let spec = |id: &str| ModSpec {
        source: "versioned".to_owned(),
        id: id.to_owned(),
        version: None,
    };
    pw.add_mod(&profile, spec("a"), None, true).await.unwrap();
    // nothing to go back to before the first deploy
    assert!(!pw.has_changes(&profile).unwrap());
    assert!(pw.revert(&profile).is_err());

    pw.apply(&pw.plan_deploy(&profile).await.unwrap()).unwrap();
    assert!(!pw.has_changes(&profile).unwrap());

    pw.add_mod(&profile, spec("b"), None, true).await.unwrap();
    pw.set_enabled(&profile, "a", false).unwrap();
    *source.version.lock().unwrap() = "2.0".to_owned();
    pw.lock(&profile, true).await.unwrap();
    assert!(pw.has_changes(&profile).unwrap());

    pw.revert(&profile).unwrap();
    assert!(!pw.has_changes(&profile).unwrap());
    let loaded = pw.load_profile(&profile).unwrap();
    assert_eq!(loaded.mods.len(), 1);
    assert!(loaded.mods[0].enabled);
    let lock = pw.load_lock(&profile).unwrap().unwrap();
    assert_eq!(lock.mods.len(), 1);
    assert_eq!(lock.mods[0].version.as_deref(), Some("1.0"));
}

#[tokio::test]
async fn going_back_keeps_folders_and_how_mods_are_filed() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("mods");
    fs::create_dir_all(&dir).unwrap();
    let source = std::sync::Arc::new(Versioned {
        dir,
        version: std::sync::Mutex::new("1.0".to_owned()),
    });
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .source(SharedSource(source.clone()))
        .deployer(NoDeployer)
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "none")).unwrap();
    let game = tmp.path().join("game");
    fs::create_dir_all(&game).unwrap();
    pw.set_game_path("my-game", &game).unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    let spec = |id: &str| ModSpec {
        source: "versioned".to_owned(),
        id: id.to_owned(),
        version: None,
    };
    for id in ["a", "b", "c"] {
        pw.add_mod(&profile, spec(id), None, true).await.unwrap();
    }
    let libs = pw.add_folder(&profile, "Libs", &["b".to_owned()]).unwrap();
    pw.apply(&pw.plan_deploy(&profile).await.unwrap()).unwrap();
    let filed = || -> Vec<(String, Option<String>)> {
        let loaded = pw.load_profile(&profile).unwrap();
        loaded
            .mods
            .iter()
            .map(|m| (m.name.clone(), loaded.folder_of(m).map(|f| f.name.clone())))
            .collect()
    };
    let row = |name: &str, folder: Option<&str>| (name.to_owned(), folder.map(str::to_owned));

    // filing mods doesn't change what's deployed, and going back keeps it
    pw.add_folder(&profile, "UI", &["c".to_owned()]).unwrap();
    assert!(!pw.has_changes(&profile).unwrap());
    pw.remove_mod(&profile, "a").unwrap();
    assert!(pw.has_changes(&profile).unwrap());
    pw.revert(&profile).unwrap();
    assert!(!pw.has_changes(&profile).unwrap());
    assert_eq!(
        filed(),
        [row("a", None), row("b", Some("Libs")), row("c", Some("UI"))]
    );

    // a mod coming back is in the folder it was in, which comes back too,
    // renamed if its name has been taken since
    pw.remove_folder(&profile, "Libs").unwrap();
    pw.remove_mod(&profile, "b").unwrap();
    pw.rename_folder(&profile, "UI", "libs").unwrap();
    pw.revert(&profile).unwrap();
    assert!(!pw.has_changes(&profile).unwrap());
    let loaded = pw.load_profile(&profile).unwrap();
    let back = loaded.folders.iter().find(|f| f.id == libs.id).unwrap();
    assert_eq!(back.name, "Libs 2");
    assert_eq!(
        filed(),
        [
            row("a", None),
            row("b", Some("Libs 2")),
            row("c", Some("libs"))
        ]
    );

    // filing that moved a mod can't be kept without moving it again, so
    // it's filed as it was
    pw.set_mod_folder(&profile, "a", Some("libs")).unwrap();
    assert!(pw.has_changes(&profile).unwrap());
    pw.revert(&profile).unwrap();
    assert!(!pw.has_changes(&profile).unwrap());
    assert_eq!(
        filed(),
        [
            row("a", None),
            row("b", Some("Libs 2")),
            row("c", Some("libs"))
        ]
    );
}

#[tokio::test]
async fn history_keeps_each_different_deploy_to_roll_back_to() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("mods");
    fs::create_dir_all(&dir).unwrap();
    let source = std::sync::Arc::new(Versioned {
        dir,
        version: std::sync::Mutex::new("1.0".to_owned()),
    });
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .source(SharedSource(source.clone()))
        .deployer(NoDeployer)
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "none")).unwrap();
    let game = tmp.path().join("game");
    fs::create_dir_all(&game).unwrap();
    pw.set_game_path("my-game", &game).unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    let spec = |id: &str| ModSpec {
        source: "versioned".to_owned(),
        id: id.to_owned(),
        version: None,
    };
    let deploy = async || pw.apply(&pw.plan_deploy(&profile).await.unwrap()).unwrap();
    assert!(pw.history(&profile).unwrap().is_empty());
    assert!(pw.rollback(&profile, 1).is_err());

    pw.add_mod(&profile, spec("a"), None, true).await.unwrap();
    pw.add_mod(&profile, spec("b"), None, true).await.unwrap();
    deploy().await;
    // deploying the same thing again doesn't add to the history
    deploy().await;
    assert_eq!(pw.history(&profile).unwrap().len(), 1);

    *source.version.lock().unwrap() = "2.0".to_owned();
    pw.lock(&profile, true).await.unwrap();
    pw.set_enabled(&profile, "b", false).unwrap();
    pw.add_mod(&profile, spec("c"), None, true).await.unwrap();
    assert_eq!(
        pw.rollback_changes(&profile, 1).unwrap(),
        vec![
            Change::Updated {
                name: "a".to_owned(),
                from: Some("2.0".to_owned()),
                to: Some("1.0".to_owned()),
            },
            Change::Updated {
                name: "b".to_owned(),
                from: Some("2.0".to_owned()),
                to: Some("1.0".to_owned()),
            },
            // not locked yet, so its version isn't known
            Change::Removed {
                name: "c".to_owned(),
                version: None,
            },
            Change::Enabled {
                name: "b".to_owned()
            },
        ]
    );
    deploy().await;

    let history = pw.history(&profile).unwrap();
    assert_eq!(history.len(), 2);
    assert!(history[0].changes.is_empty());
    assert!(!history[0].current);
    assert_eq!(history[0].enabled, 2);
    assert_eq!(history[1].number, 2);
    assert_eq!(history[1].changes.len(), 4);
    assert!(history[1].current);
    assert!(history[1].deployed_at.is_some());

    pw.rollback(&profile, 1).unwrap();
    let loaded = pw.load_profile(&profile).unwrap();
    assert_eq!(loaded.mods.len(), 2);
    assert!(loaded.mods.iter().all(|m| m.enabled));
    let lock = pw.load_lock(&profile).unwrap().unwrap();
    assert!(
        lock.mods
            .iter()
            .all(|m| m.version.as_deref() == Some("1.0"))
    );
    // locking again keeps the old versions rather than updating them
    pw.lock(&profile, false).await.unwrap();
    let lock = pw.load_lock(&profile).unwrap().unwrap();
    assert!(
        lock.mods
            .iter()
            .all(|m| m.version.as_deref() == Some("1.0"))
    );
    assert!(pw.history(&profile).unwrap()[0].current);
    // rolling back is undone like any other change
    assert!(pw.has_changes(&profile).unwrap());
    pw.revert(&profile).unwrap();
    assert_eq!(pw.load_profile(&profile).unwrap().mods.len(), 3);

    pw.rollback(&profile, 1).unwrap();
    deploy().await;
    let numbers: Vec<u32> = pw
        .history(&profile)
        .unwrap()
        .iter()
        .map(|e| e.number)
        .collect();
    assert_eq!(numbers, [1, 2, 3]);
}

#[tokio::test]
async fn history_drops_the_oldest_deploys() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("mods");
    fs::create_dir_all(&dir).unwrap();
    let source = std::sync::Arc::new(Versioned {
        dir,
        version: std::sync::Mutex::new("0".to_owned()),
    });
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .source(SharedSource(source.clone()))
        .deployer(NoDeployer)
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "none")).unwrap();
    let game = tmp.path().join("game");
    fs::create_dir_all(&game).unwrap();
    pw.set_game_path("my-game", &game).unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    let spec = ModSpec {
        source: "versioned".to_owned(),
        id: "a".to_owned(),
        version: None,
    };
    pw.add_mod(&profile, spec, None, true).await.unwrap();
    for n in 0..HISTORY_LIMIT + 2 {
        *source.version.lock().unwrap() = n.to_string();
        pw.lock(&profile, true).await.unwrap();
        pw.apply(&pw.plan_deploy(&profile).await.unwrap()).unwrap();
    }
    let history = pw.history(&profile).unwrap();
    assert_eq!(history.len(), HISTORY_LIMIT);
    assert_eq!(history[0].number, 3);
    assert_eq!(history.last().unwrap().number as usize, HISTORY_LIMIT + 2);
}

#[tokio::test]
async fn removing_a_profile_needs_it_undeployed_first() {
    let tmp = tempfile::tempdir().unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .deployer(NoDeployer)
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "none")).unwrap();
    let game = tmp.path().join("game");
    fs::create_dir_all(&game).unwrap();
    pw.set_game_path("my-game", &game).unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    let other = pw.create_profile("my-game", "other").unwrap();
    pw.use_profile(&profile).unwrap();

    pw.apply(&pw.plan_deploy(&profile).await.unwrap()).unwrap();
    let err = pw.remove_profile(&profile).unwrap_err();
    assert_eq!(
        err.fix(),
        Some(crate::fix::Fix::Undeploy {
            game: "my-game".into(),
            instance: None
        }),
        "{err}"
    );

    pw.apply(
        &pw.plan_undeploy(&DeployTarget::Game("my-game".into()))
            .unwrap(),
    )
    .unwrap();
    pw.remove_profile(&profile).unwrap();
    assert!(pw.load_profile(&profile).is_err());
    assert!(pw.find_profile("my-game/default").is_err());
    assert_eq!(pw.current_profile().unwrap(), None);
    // only the current profile is forgotten
    pw.use_profile(&other).unwrap();
    pw.remove_profile(&pw.create_profile("my-game", "third").unwrap())
        .unwrap();
    assert_eq!(pw.current_profile().unwrap(), Some(other));
}

#[test]
fn remembers_when_each_profile_was_played() {
    let tmp = tempfile::tempdir().unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .deployer(NoDeployer)
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "none")).unwrap();
    let a = pw.create_profile("my-game", "a").unwrap();
    let b = pw.create_profile("my-game", "b").unwrap();
    assert!(pw.last_played().unwrap().is_empty());

    pw.mark_played(&a).unwrap();
    let played = pw.last_played().unwrap();
    assert!(played[&a] > 0);
    assert!(!played.contains_key(&b));

    // a removed profile is forgotten
    pw.remove_profile(&a).unwrap();
    assert!(pw.last_played().unwrap().is_empty());

    // even when it was also the game's last profile
    pw.use_profile(&b).unwrap();
    pw.mark_played(&b).unwrap();
    pw.remove_profile(&b).unwrap();
    assert!(pw.last_played().unwrap().is_empty());
}

#[test]
fn remembers_the_last_profile_of_each_game() {
    let tmp = tempfile::tempdir().unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .deployer(NoDeployer)
        .open()
        .unwrap();
    pw.add_game(new_game("game-a", "none")).unwrap();
    pw.add_game(new_game("game-b", "none")).unwrap();
    pw.create_profile("game-a", "first").unwrap();
    let a = pw.create_profile("game-a", "second").unwrap();
    let b = pw.create_profile("game-b", "only").unwrap();

    pw.use_profile(&a).unwrap();
    pw.use_profile(&b).unwrap();
    assert_eq!(pw.current_profile().unwrap(), Some(b.clone()));
    let last = pw.last_profiles().unwrap();
    assert_eq!(last.get("game-a"), Some(&a));
    assert_eq!(last.get("game-b"), Some(&b));

    // removing a game's last profile forgets it, even when it isn't current
    pw.remove_profile(&a).unwrap();
    let last = pw.last_profiles().unwrap();
    assert_eq!(last.get("game-a"), None);
    assert_eq!(last.get("game-b"), Some(&b));
    assert_eq!(pw.current_profile().unwrap(), Some(b));
}

/// Lets a test keep hold of a source it's handed to [`Patchwork`].
struct SharedSource(std::sync::Arc<Versioned>);

#[async_trait::async_trait]
impl Source for SharedSource {
    fn id(&self) -> &str {
        self.0.id()
    }

    async fn resolve(
        &self,
        ctx: &SourceContext<'_>,
        id: &str,
        version: Option<&str>,
    ) -> Result<crate::source::ResolvedMod> {
        self.0.resolve(ctx, id, version).await
    }
}

/// Builds `data.txt` from the game's own copy, counting how often it runs.
#[derive(Default)]
struct Builder {
    builds: AtomicUsize,
    version: std::sync::Mutex<String>,
}

struct SharedBuilder(std::sync::Arc<Builder>);

impl Deployer for SharedBuilder {
    fn kind(&self) -> &str {
        "builder"
    }

    fn plan(&self, _: &DeployContext<'_>, _: &[InstalledMod]) -> Result<deploy::DesiredState> {
        Ok(Default::default())
    }

    fn builds(&self, _: &DeployContext<'_>) -> bool {
        true
    }

    fn build(
        &self,
        _: &DeployContext<'_>,
        build: &BuildContext<'_>,
        _: &[InstalledMod],
    ) -> Result<deploy::DesiredState> {
        self.0.builds.fetch_add(1, SeqCst);
        let dst = crate::relpath::RelPath::new("data.txt").unwrap();
        let original = fs::read_to_string(build.game.original(&dst).unwrap()).unwrap();
        fs::write(build.out.join("data.txt"), format!("{original} patched")).unwrap();
        Ok(deploy::DesiredState {
            placements: vec![deploy::Placement {
                dst: deploy::Dest::game(dst.clone()),
                src: deploy::Src::Built(dst),
                mod_name: "built".to_owned(),
            }],
            warnings: Vec::new(),
        })
    }

    fn fingerprint(&self, _: &DeployContext<'_>, _: &GameFiles<'_>) -> Result<Option<ContentHash>> {
        Ok(Some(ContentHash::of(
            self.0.version.lock().unwrap().as_bytes(),
        )))
    }
}

#[tokio::test]
async fn built_files_are_reused_until_the_game_changes() {
    let tmp = tempfile::tempdir().unwrap();
    let builder = std::sync::Arc::new(Builder::default());
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .deployer(SharedBuilder(builder.clone()))
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "builder")).unwrap();
    let game = tmp.path().join("game");
    fs::create_dir_all(&game).unwrap();
    fs::write(game.join("data.txt"), "vanilla").unwrap();
    pw.set_game_path("my-game", &game).unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    let data = || fs::read_to_string(game.join("data.txt")).unwrap();
    let generated = tmp.path().join("data/generated/my-game");
    let builds = || fs::read_dir(&generated).unwrap().count();

    pw.apply(&pw.plan_deploy(&profile).await.unwrap()).unwrap();
    assert_eq!(data(), "vanilla patched");
    assert_eq!(builder.builds.load(SeqCst), 1);
    assert_eq!(pw.deploy_status(&profile).unwrap(), DeployStatus::Deployed);

    // the same inputs reuse the last build
    assert!(pw.plan_deploy(&profile).await.unwrap().is_noop());
    assert_eq!(builder.builds.load(SeqCst), 1);

    // a game update builds again, from the game's own file rather than the
    // deployed one
    *builder.version.lock().unwrap() = "2".to_owned();
    assert_eq!(pw.deploy_status(&profile).unwrap(), DeployStatus::Stale);
    pw.apply(&pw.plan_deploy(&profile).await.unwrap()).unwrap();
    assert_eq!(builder.builds.load(SeqCst), 2);
    assert_eq!(data(), "vanilla patched");
    // the old build is gone: one directory and its record
    assert_eq!(builds(), 2);

    pw.apply(
        &pw.plan_undeploy(&DeployTarget::Game("my-game".into()))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(data(), "vanilla");
    assert_eq!(builds(), 0);
}

#[test]
fn renaming_a_profile_keeps_its_id_and_checks_the_name() {
    let tmp = tempfile::tempdir().unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .deployer(NoDeployer)
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "none")).unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    pw.create_profile("my-game", "taken").unwrap();

    pw.rename_profile(&profile, "renamed", false).unwrap();
    assert_eq!(pw.find_profile("my-game/renamed").unwrap(), profile);
    assert!(pw.find_profile("my-game/default").is_err());
    // renaming to its own name does nothing
    pw.rename_profile(&profile, "renamed", false).unwrap();

    let taken = pw.rename_profile(&profile, "taken", false).unwrap_err();
    assert!(taken.to_string().contains("already exists"), "{taken}");
    // names differing only in case would be too easy to mix up
    let taken = pw.rename_profile(&profile, "Taken", false).unwrap_err();
    assert!(
        taken.to_string().contains("my-game/taken already exists"),
        "{taken}"
    );
    assert!(pw.create_profile("my-game", "TAKEN").is_err());
    // but a profile can change its own name's case
    pw.rename_profile(&profile, "Renamed", false).unwrap();

    // names are tidied up, and can have spaces but not `/`
    pw.rename_profile(&profile, "  My   Mods ", false).unwrap();
    assert_eq!(pw.load_profile(&profile).unwrap().name, "My Mods");
    assert_eq!(pw.find_profile("my-game/My Mods").unwrap(), profile);
    assert!(pw.rename_profile(&profile, "a/b", false).is_err());
    assert!(pw.rename_profile(&profile, "   ", false).is_err());
}

/// Local files, like the real `local` source.
struct LocalFiles;

#[async_trait::async_trait]
impl Source for LocalFiles {
    fn id(&self) -> &str {
        "local"
    }

    async fn resolve(
        &self,
        _: &SourceContext<'_>,
        id: &str,
        _: Option<&str>,
    ) -> Result<crate::source::ResolvedMod> {
        let path = PathBuf::from(id);
        if !path.exists() {
            return Err(Error::invalid(format!("{id} isn't there")));
        }
        Ok(crate::source::ResolvedMod {
            size: None,
            id: id.to_owned(),
            name: path.file_stem().unwrap().to_string_lossy().into_owned(),
            version: None,
            format: ArtifactFormat::of_path(&path),
            artifact: ArtifactLocation::Path { path },
            dependencies: Vec::new(),
            soft_dependencies: Vec::new(),
            incompatible: Default::default(),
            game_versions: None,
            env: Default::default(),
            kind: None,
        })
    }
}

/// patchwork with the `local` source, rooted at `root`.
/// Sets up `my-game` as installed in a folder under `root`.
fn set_up_game(pw: &Patchwork, root: &Path) {
    let game = root.join("game");
    fs::create_dir_all(&game).unwrap();
    pw.set_game_path("my-game", &game).unwrap();
}

fn with_local_files(root: &Path) -> Patchwork {
    let pw = Patchwork::builder(Paths::rooted(root))
        .source(LocalFiles)
        .deployer(NoDeployer)
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "none")).unwrap();
    pw
}

fn local_spec(path: &Path) -> ModSpec {
    ModSpec {
        source: "local".to_owned(),
        id: path.to_string_lossy().into_owned(),
        version: None,
    }
}

#[test]
fn duplicating_a_profile_copies_its_mods_and_lockfile() {
    let tmp = tempfile::tempdir().unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .deployer(NoDeployer)
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "none")).unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    let mut loaded = pw.load_profile(&profile).unwrap();
    loaded.mods.push(ProfileMod {
        kind: None,
        name: "mod".to_owned(),
        source: "local".to_owned(),
        id: ContentHash::of(b"mod bytes").to_string(),
        version: None,
        enabled: false,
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
    });
    loaded.hidden_tags = vec!["library".to_owned()];
    pw.save_profile(&profile, &loaded).unwrap();
    let lock = Lockfile {
        schema: LOCK_SCHEMA,
        game: LockedGame {
            env: Default::default(),
            id: "my-game".to_owned(),
        },
        mods: Vec::new(),
    };
    fsutil::write_toml(&pw.lock_file(&profile), &lock).unwrap();

    let copy = pw.duplicate_profile(&profile, "copy").unwrap();
    assert_ne!(copy, profile);
    assert_eq!(pw.find_profile("my-game/copy").unwrap(), copy);
    let copied = pw.load_profile(&copy).unwrap();
    assert_eq!(copied.hidden_tags, loaded.hidden_tags);
    assert_eq!(copied.mods, loaded.mods);
    assert!(pw.lock_file(&copy).is_file());

    // the copy stands on its own
    pw.remove_profile(&profile).unwrap();
    assert!(pw.load_profile(&copy).is_ok());
    let taken = pw.duplicate_profile(&copy, "copy").unwrap_err();
    assert!(taken.to_string().contains("already exists"), "{taken}");
}

#[test]
fn priorities_change_the_load_order_but_not_the_list() {
    let tmp = tempfile::tempdir().unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .deployer(NoDeployer)
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "none")).unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    let mut loaded = pw.load_profile(&profile).unwrap();
    for name in ["a", "b", "c"] {
        loaded.mods.push(ProfileMod {
            kind: None,
            name: name.to_owned(),
            source: "local".to_owned(),
            id: name.to_owned(),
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
        });
    }
    pw.save_profile(&profile, &loaded).unwrap();

    pw.set_priority(&profile, "a", 3).unwrap();
    pw.set_priority(&profile, "c", -1).unwrap();
    assert!(pw.set_priority(&profile, "missing", 1).is_err());
    let loaded = pw.load_profile(&profile).unwrap();
    let names = |mods: Vec<&ProfileMod>| -> Vec<String> {
        mods.into_iter().map(|m| m.name.clone()).collect()
    };
    assert_eq!(names(loaded.mods.iter().collect()), ["a", "b", "c"]);
    assert_eq!(
        names(crate::order::load_order(&loaded.mods)),
        ["c", "b", "a"]
    );
    // only priorities that aren't 0 are written down
    let text = fs::read_to_string(pw.profile_file(&profile)).unwrap();
    assert_eq!(text.matches("priority").count(), 2, "{text}");

    // and back to 0 leaves everything where it was
    pw.set_priority(&profile, "a", 0).unwrap();
    pw.set_priority(&profile, "c", 0).unwrap();
    let loaded = pw.load_profile(&profile).unwrap();
    assert_eq!(
        names(crate::order::load_order(&loaded.mods)),
        ["a", "b", "c"]
    );
}

#[tokio::test]
async fn local_mods_are_known_by_their_hash() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("mods/Cool.pak");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, "v1").unwrap();
    let pw = with_local_files(&tmp.path().join("a"));
    let profile = pw.create_profile("my-game", "default").unwrap();

    let added = pw
        .add_mod(&profile, local_spec(&file), None, true)
        .await
        .unwrap();
    let v1 = ContentHash::of(b"v1");
    assert_eq!(added.id, v1.to_string());
    assert_eq!(added.name, "Cool");
    // the same file twice is the same mod
    let again = pw
        .add_mod(&profile, local_spec(&file), Some("other".to_owned()), true)
        .await
        .unwrap_err();
    assert!(
        again.to_string().contains("already has that mod"),
        "{again}"
    );
    // it's shown by its file's name, not its hash
    assert_eq!(pw.display_id(None, &added), "Cool.pak");

    let lock = pw.lock(&profile, false).await.unwrap();
    assert_eq!(lock.mods[0].id, v1.to_string());
    assert_eq!(lock.mods[0].hash, v1);
    assert_eq!(
        lock.mods[0].artifact,
        ArtifactLocation::Local {
            name: "Cool.pak".to_owned()
        }
    );
    // nothing about where it is on this machine is in the profile
    for file in [pw.profile_file(&profile), pw.lock_file(&profile)] {
        let text = fs::read_to_string(&file).unwrap();
        assert!(!text.contains(&*tmp.path().to_string_lossy()), "{text}");
    }

    // changes to the file are picked up when it's updated, like any mod,
    // and it keeps its id
    fs::write(&file, "v2").unwrap();
    assert_eq!(pw.lock(&profile, false).await.unwrap().mods[0].hash, v1);
    let lock = pw.lock(&profile, true).await.unwrap();
    assert_eq!(lock.mods[0].hash, ContentHash::of(b"v2"));
    assert_eq!(lock.mods[0].id, v1.to_string());
}

#[tokio::test]
async fn local_mods_from_another_machine_come_from_the_store() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("mods/Cool.pak");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, "v1").unwrap();
    let a = with_local_files(&tmp.path().join("a"));
    let profile = a.create_profile("my-game", "default").unwrap();
    a.add_mod(&profile, local_spec(&file), None, true)
        .await
        .unwrap();
    a.lock(&profile, false).await.unwrap();

    // the profile's own folder is all another machine gets
    let b = with_local_files(&tmp.path().join("b"));
    fs::create_dir_all(b.profile_dir(&profile)).unwrap();
    for name in ["profile.toml", "profile.lock"] {
        fs::copy(
            a.profile_dir(&profile).join(name),
            b.profile_dir(&profile).join(name),
        )
        .unwrap();
    }
    for update in [false, true] {
        let err = b.lock(&profile, update).await.unwrap_err();
        assert!(err.to_string().contains("isn't on this one"), "{err}");
        assert_eq!(err.fix(), Some(crate::fix::Fix::Sync));
    }

    // the lockfile still has its name
    let loaded = b.load_profile(&profile).unwrap();
    let lock = b.load_lock(&profile).unwrap();
    assert_eq!(b.display_id(lock.as_ref(), &loaded.mods[0]), "Cool.pak");
    assert_eq!(
        b.display_id(None, &loaded.mods[0]),
        &loaded.mods[0].id[..12]
    );

    b.store.ingest_path(&file, ArtifactFormat::File).unwrap();
    // there's nothing to update it from here, so it stays as it was
    for update in [false, true] {
        let lock = b.lock(&profile, update).await.unwrap();
        assert_eq!(lock.mods[0].hash, ContentHash::of(b"v1"));
    }
}

#[tokio::test]
async fn profiles_from_before_local_mod_ids_are_migrated() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("mods/Cool.pak");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, "cool").unwrap();
    let unlocked = tmp.path().join("mods/New.pak");
    fs::write(&unlocked, "new").unwrap();

    let pw = with_local_files(&tmp.path().join("root"));
    let profile = pw.create_profile("my-game", "default").unwrap();
    let dir = pw.profile_dir(&profile);
    let imported = dir.join("files/abc/Imported.pak");
    fs::create_dir_all(imported.parent().unwrap()).unwrap();
    fs::write(&imported, "imported").unwrap();
    let cool = ContentHash::of(b"cool");
    let imported_hash = ContentHash::of(b"imported");
    pw.store.ingest_path(&file, ArtifactFormat::File).unwrap();

    // how it was: ids and artifacts were paths, and everything was in the
    // profile's own folder
    let local_mod = |path: &Path| ProfileMod {
        kind: None,
        name: path.file_stem().unwrap().to_string_lossy().into_owned(),
        source: "local".to_owned(),
        id: path.to_string_lossy().into_owned(),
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
    };
    let locked = |path: &Path, hash| LockedMod {
        name: path.file_stem().unwrap().to_string_lossy().into_owned(),
        source: "local".to_owned(),
        id: path.to_string_lossy().into_owned(),
        requested: None,
        version: None,
        hash,
        format: ArtifactFormat::File,
        artifact: ArtifactLocation::Path {
            path: path.to_owned(),
        },
        dependencies: Vec::new(),
        soft_dependencies: Vec::new(),
        incompatible: Default::default(),
        requires: BTreeMap::new(),
        game_versions: None,
        env: Default::default(),
        kind: None,
        replaced: Default::default(),
        without: Vec::new(),
        added: Vec::new(),
    };
    let mut loaded = pw.load_profile(&profile).unwrap();
    loaded.mods = vec![local_mod(&file), local_mod(&imported), local_mod(&unlocked)];
    pw.save_profile(&profile, &loaded).unwrap();
    let lock = Lockfile {
        schema: 2,
        game: LockedGame {
            env: Default::default(),
            id: "my-game".to_owned(),
        },
        mods: vec![locked(&file, cool), locked(&imported, imported_hash)],
    };
    fsutil::write_toml(&pw.lock_file(&profile), &lock).unwrap();
    let mut deployed = toml::Table::new();
    deployed.insert(
        "mod".to_owned(),
        toml::Value::try_from(&loaded.mods[..2]).unwrap(),
    );
    deployed.insert("lock".to_owned(), toml::Value::try_from(&lock).unwrap());
    fsutil::write_toml(&dir.join("deployed.toml"), &deployed).unwrap();
    fsutil::write_toml(&dir.join("history/1.toml"), &deployed).unwrap();
    drop(pw);

    let pw = Patchwork::builder(Paths::rooted(&tmp.path().join("root")))
        .source(LocalFiles)
        .deployer(NoDeployer)
        .open()
        .unwrap();
    let loaded = pw.load_profile(&profile).unwrap();
    let ids: Vec<&str> = loaded.mods.iter().map(|m| m.id.as_str()).collect();
    let new = ContentHash::of(b"new").to_string();
    assert_eq!(
        ids,
        [cool.to_string(), imported_hash.to_string(), new.clone()]
    );
    let lock = pw.load_lock(&profile).unwrap().unwrap();
    assert_eq!(lock.schema, LOCK_SCHEMA);
    assert!(
        lock.mods
            .iter()
            .all(|m| matches!(m.artifact, ArtifactLocation::Local { .. }))
    );

    // imported files are in the store instead of the profile's folder
    assert!(!dir.join("files").exists());
    assert!(pw.store.contains(&imported_hash, ArtifactFormat::File));
    assert_eq!(pw.local_origin(&cool.to_string()).unwrap(), Some(file));
    assert_eq!(pw.local_origin(&new).unwrap(), Some(unlocked));
    assert_eq!(pw.local_origin(&imported_hash.to_string()).unwrap(), None);

    // and what was deployed moved out, with the same ids
    assert!(!dir.join("deployed.toml").exists());
    assert!(!dir.join("history").exists());
    let entries = pw.history(&profile).unwrap();
    assert_eq!(entries.len(), 1);
    pw.revert(&profile).unwrap();
    let reverted = pw.load_profile(&profile).unwrap();
    assert_eq!(reverted.mods[0].id, cool.to_string());

    // it all still locks
    pw.lock(&profile, false).await.unwrap();
}

#[tokio::test]
async fn a_new_patchwork_is_checked_rather_than_called_stale() {
    let tmp = tempfile::tempdir().unwrap();
    let mods = tmp.path().join("mods/Cool.pak");
    fs::create_dir_all(mods.parent().unwrap()).unwrap();
    fs::write(&mods, "v1").unwrap();
    let pw = with_local_files(&tmp.path().join("a"));
    set_up_game(&pw, tmp.path());
    let profile = pw.create_profile("my-game", "default").unwrap();
    pw.add_mod(&profile, local_spec(&mods), None, true)
        .await
        .unwrap();
    pw.apply(&pw.plan_deploy(&profile).await.unwrap()).unwrap();
    assert_eq!(pw.deploy_status(&profile).unwrap(), DeployStatus::Deployed);
    let target = DeployTarget::Game("my-game".into());
    let file = pw.deploy_state_file(&target);
    let tamper = |profile_too: bool| {
        let mut state = pw.deploy_state(&target).unwrap();
        state.inputs = Some(ContentHash::of(b"another patchwork"));
        if profile_too {
            state.profile_inputs = None;
        }
        fsutil::write_json(&file, &state).unwrap();
    };

    // what a new patchwork or registry looks like: the deploy's inputs
    // change, the profile's own don't
    tamper(false);
    assert_eq!(pw.deploy_status(&profile).unwrap(), DeployStatus::Unchecked);
    // deploying would change nothing, so that's recorded
    assert_eq!(
        pw.check_deployed(&profile, &Cancel::never()).await.unwrap(),
        DeployStatus::Deployed
    );
    assert_eq!(pw.deploy_status(&profile).unwrap(), DeployStatus::Deployed);
    let state = pw.deploy_state(&target).unwrap();
    assert_eq!(state.profile.as_deref(), Some(profile.to_string().as_str()));
    assert!(state.profile_inputs.is_some());

    // a deploy from before the profile's own inputs were recorded is stale
    tamper(true);
    assert_eq!(pw.deploy_status(&profile).unwrap(), DeployStatus::Stale);
    assert_eq!(
        pw.check_deployed(&profile, &Cancel::never()).await.unwrap(),
        DeployStatus::Stale
    );
    pw.apply(&pw.plan_deploy(&profile).await.unwrap()).unwrap();
    assert_eq!(pw.deploy_status(&profile).unwrap(), DeployStatus::Deployed);

    // and so is a change to the profile
    pw.set_enabled(&profile, "Cool", false).unwrap();
    assert_eq!(pw.deploy_status(&profile).unwrap(), DeployStatus::Stale);
}

#[tokio::test]
async fn a_game_update_shows_up_as_stale_and_an_issue() {
    let tmp = tempfile::tempdir().unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .deployer(NoDeployer)
        .open()
        .unwrap();
    let mut def = new_game("my-game", "none");
    def.detect.version = vec![crate::game::VersionProbe::Json {
        file: crate::relpath::RelPath::new("version.json").unwrap(),
        key: "version".to_owned(),
    }];
    pw.add_game(def).unwrap();
    let game = tmp.path().join("game");
    fs::create_dir_all(&game).unwrap();
    let set_version = |v: &str| {
        fs::write(
            game.join("version.json"),
            format!(r#"{{"version": "{v}"}}"#),
        )
        .unwrap()
    };
    set_version("1.0");
    pw.set_game_path("my-game", &game).unwrap();
    let target = DeployTarget::Game("my-game".into());
    assert_eq!(
        pw.game_env(&target).unwrap().unwrap().version.as_deref(),
        Some("1.0")
    );
    let profile = pw.create_profile("my-game", "default").unwrap();
    pw.apply(&pw.plan_deploy(&profile).await.unwrap()).unwrap();
    assert_eq!(pw.deploy_status(&profile).unwrap(), DeployStatus::Deployed);
    assert_eq!(pw.issues(&profile).unwrap(), []);

    set_version("1.1");
    assert_eq!(pw.deploy_status(&profile).unwrap(), DeployStatus::Stale);
    let issues = pw.issues(&profile).unwrap();
    assert_eq!(issues.len(), 1);
    assert!(
        issues[0].message.contains("(1.0 -> 1.1)"),
        "{}",
        issues[0].message
    );
    assert!(matches!(
        &issues[0].kind,
        crate::issue::IssueKind::GameChanged { from, to }
            if from.version.as_deref() == Some("1.0") && to.version.as_deref() == Some("1.1")
    ));
    // only the deployed profile has it
    let other = pw.create_profile("my-game", "other").unwrap();
    assert_eq!(pw.issues(&other).unwrap(), []);

    // deploying again, even with nothing to change, records the new version
    let plan = pw.plan_deploy(&profile).await.unwrap();
    assert!(plan.is_noop());
    pw.apply(&plan).unwrap();
    assert_eq!(pw.deploy_status(&profile).unwrap(), DeployStatus::Deployed);
    assert_eq!(pw.issues(&profile).unwrap(), []);
}

/// Mods that are folders under `dir`, which all say they're for 1.5.97.
/// Remembers which game version it was last told about.
struct ForOldGame {
    dir: PathBuf,
    saw: Arc<std::sync::Mutex<Option<String>>>,
}

#[async_trait::async_trait]
impl Source for ForOldGame {
    fn id(&self) -> &str {
        "old"
    }

    async fn resolve(
        &self,
        ctx: &SourceContext<'_>,
        id: &str,
        _: Option<&str>,
    ) -> Result<crate::source::ResolvedMod> {
        *self.saw.lock().unwrap() = ctx.env.and_then(|e| e.version.clone());
        Ok(crate::source::ResolvedMod {
            size: None,
            id: id.to_owned(),
            name: id.to_owned(),
            version: Some("1.0".to_owned()),
            artifact: ArtifactLocation::Path {
                path: self.dir.join(id),
            },
            format: ArtifactFormat::Dir,
            dependencies: Vec::new(),
            soft_dependencies: Vec::new(),
            incompatible: Default::default(),
            game_versions: Some("1.5.97".parse().unwrap()),
            env: Default::default(),
            kind: None,
        })
    }
}

#[tokio::test]
async fn mods_for_other_versions_of_the_game_are_issues() {
    let tmp = tempfile::tempdir().unwrap();
    let mods = tmp.path().join("mods");
    for (id, file) in [("plugin", "SKSE/Plugins/fix.dll"), ("textures", "a.dds")] {
        let path = mods.join(id).join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, id).unwrap();
    }
    let saw = Arc::new(std::sync::Mutex::new(None));
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .source(ForOldGame {
            dir: mods,
            saw: saw.clone(),
        })
        .deployer(NoDeployer)
        .open()
        .unwrap();
    let mut def = new_game("my-game", "none");
    def.sources.insert("old".to_owned(), toml::Table::new());
    def.detect.version = vec![crate::game::VersionProbe::Json {
        file: crate::relpath::RelPath::new("version.json").unwrap(),
        key: "version".to_owned(),
    }];
    def.versions = toml::from_str(r#"files = ["**/SKSE/Plugins/*.dll"]"#).unwrap();
    pw.add_game(def).unwrap();
    let game = tmp.path().join("game");
    fs::create_dir_all(&game).unwrap();
    fs::write(game.join("version.json"), r#"{"version": "1.6.1170"}"#).unwrap();
    pw.set_game_path("my-game", &game).unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    for id in ["plugin", "textures"] {
        let spec = ModSpec {
            source: "old".to_owned(),
            id: id.to_owned(),
            version: None,
        };
        pw.add_mod(&profile, spec, None, true).await.unwrap();
    }
    assert_eq!(saw.lock().unwrap().as_deref(), Some("1.6.1170"));

    // only the mod with a DLL cares what version it's on
    let lock = pw.lock(&profile, false).await.unwrap();
    let locked = |id: &str| lock.mods.iter().find(|m| m.id == id).unwrap().clone();
    assert!(locked("plugin").game_versions.is_some());
    assert_eq!(locked("textures").game_versions, None);
    let issues = pw.issues(&profile).unwrap();
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].mods, ["plugin"]);
    assert!(
        issues[0]
            .message
            .contains("is for My Game 1.5.97, but 1.6.1170 is installed"),
        "{}",
        issues[0].message
    );
    let plan = pw.plan_deploy(&profile).await.unwrap();
    assert_eq!(plan.warnings, [issues[0].message.clone()]);

    // the profile can say otherwise, for either kind of mod
    pw.set_game_versions(&profile, "plugin", Some("1.6.*".parse().unwrap()))
        .unwrap();
    pw.set_game_versions(&profile, "textures", Some("<1.6".parse().unwrap()))
        .unwrap();
    let issues = pw.issues(&profile).unwrap();
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].mods, ["textures"]);
    // disabled mods aren't deployed, so they don't count
    pw.set_enabled(&profile, "textures", false).unwrap();
    assert_eq!(pw.issues(&profile).unwrap(), []);
    pw.set_game_versions(&profile, "plugin", None).unwrap();
    assert_eq!(pw.issues(&profile).unwrap().len(), 1);
}

fn token() -> SettingSpec {
    SettingSpec::new("token", "Token", crate::settings::SettingKind::Secret)
}

/// Takes a token, and says what it is when its settings are checked.
struct Keyed;

#[async_trait::async_trait]
impl Source for Keyed {
    fn id(&self) -> &str {
        "keyed"
    }

    fn settings(&self) -> Vec<SettingSpec> {
        vec![token()]
    }

    async fn check_settings(&self, settings: Option<&toml::Table>) -> Result<Option<String>> {
        Ok(settings
            .and_then(|s| s.get("token"))
            .and_then(|t| t.as_str())
            .map(|t| format!("token {t}")))
    }

    async fn resolve(
        &self,
        _: &SourceContext<'_>,
        _: &str,
        _: Option<&str>,
    ) -> Result<crate::source::ResolvedMod> {
        unreachable!()
    }
}

#[tokio::test]
async fn source_settings_are_saved_and_kept_secret() {
    let tmp = tempfile::tempdir().unwrap();
    let open = || {
        Patchwork::builder(Paths::rooted(tmp.path()))
            .source(Keyed)
            .open()
            .unwrap()
    };
    let pw = open();
    assert_eq!(
        pw.configurable_sources(),
        vec![("keyed", "keyed".to_owned())]
    );
    assert_eq!(pw.check_source_settings("keyed").await.unwrap(), None);

    // there's no keychain for rooted paths, so it goes in the file
    let origin = pw
        .set_source_setting("keyed", "token", Some("abc".into()))
        .unwrap();
    assert_eq!(origin, Some(Origin::File));
    assert_eq!(
        pw.check_source_settings("keyed").await.unwrap().as_deref(),
        Some("token abc")
    );
    let states = pw.source_settings("keyed").unwrap();
    assert_eq!(states[0].origin, Some(Origin::File));
    assert_eq!(states[0].value, None, "secrets aren't handed back out");

    assert!(
        pw.set_source_setting("keyed", "other", Some("x".into()))
            .is_err()
    );
    assert!(
        pw.set_source_setting("keyed", "token", Some("  ".into()))
            .is_err()
    );

    drop(pw);
    let pw = open();
    assert_eq!(
        pw.check_source_settings("keyed").await.unwrap().as_deref(),
        Some("token abc")
    );
    pw.set_source_setting("keyed", "token", None).unwrap();
    assert_eq!(pw.source_settings("keyed").unwrap()[0].origin, None);
    assert_eq!(pw.check_source_settings("keyed").await.unwrap(), None);
}

fn greeting() -> SettingSpec {
    SettingSpec::new("greeting", "Greeting", crate::settings::SettingKind::Text)
}

/// Builds `hello.txt` saying its config's `greeting`.
struct Greeter;

impl Deployer for Greeter {
    fn kind(&self) -> &str {
        "greeter"
    }

    fn settings(&self) -> Vec<SettingSpec> {
        vec![greeting()]
    }

    fn plan(&self, _: &DeployContext<'_>, _: &[InstalledMod]) -> Result<deploy::DesiredState> {
        Ok(Default::default())
    }

    fn builds(&self, _: &DeployContext<'_>) -> bool {
        true
    }

    fn build(
        &self,
        ctx: &DeployContext<'_>,
        build: &BuildContext<'_>,
        _: &[InstalledMod],
    ) -> Result<deploy::DesiredState> {
        let greeting = ctx.config["greeting"].as_str().unwrap();
        fs::write(build.out.join("hello.txt"), greeting).unwrap();
        let dst = crate::relpath::RelPath::new("hello.txt").unwrap();
        Ok(deploy::DesiredState {
            placements: vec![deploy::Placement {
                dst: deploy::Dest::game(dst.clone()),
                src: deploy::Src::Built(dst),
                mod_name: "built".to_owned(),
            }],
            warnings: Vec::new(),
        })
    }
}

#[test]
fn a_picked_exe_is_kept_relative_to_the_game() {
    let tmp = tempfile::tempdir().unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .deployer(Greeter)
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "greeter")).unwrap();
    let game = tmp.path().join("game");
    fs::create_dir_all(game.join("bin")).unwrap();
    fs::write(game.join("bin/Game.exe"), "").unwrap();
    fs::write(tmp.path().join("Other.exe"), "").unwrap();
    pw.set_game_path("my-game", &game).unwrap();

    let mut install = pw.game_install("my-game").unwrap().unwrap();
    install.exe = Some(game.join("bin/Game.exe"));
    let saved = pw.set_game_install("my-game", install.clone()).unwrap();
    assert_eq!(saved.exe, Some(PathBuf::from("bin/Game.exe")));
    assert_eq!(
        saved.exe_path(),
        Some(game.canonicalize().unwrap().join("bin/Game.exe"))
    );

    // one outside the game's folder stays where it is
    install.exe = Some(tmp.path().join("Other.exe"));
    let saved = pw.set_game_install("my-game", install.clone()).unwrap();
    assert_eq!(
        saved.exe,
        Some(tmp.path().canonicalize().unwrap().join("Other.exe"))
    );

    install.exe = Some(PathBuf::from("bin"));
    let err = pw.set_game_install("my-game", install.clone()).unwrap_err();
    assert!(err.to_string().contains("isn't a file"), "{err}");
    install.exe = Some(PathBuf::from("Missing.exe"));
    assert!(pw.set_game_install("my-game", install).is_err());
}

#[test]
fn dll_overrides_are_saved_as_wine_writes_them() {
    let tmp = tempfile::tempdir().unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .deployer(Greeter)
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "greeter")).unwrap();
    let game = tmp.path().join("game");
    fs::create_dir_all(&game).unwrap();
    pw.set_game_path("my-game", &game).unwrap();

    let mut install = pw.game_install("my-game").unwrap().unwrap();
    install.dll_overrides = Some(" DXGI.dll=N,B; mscoree = ".to_owned());
    let saved = pw.set_game_install("my-game", install.clone()).unwrap();
    assert_eq!(saved.dll_overrides.as_deref(), Some("dxgi=n,b;mscoree="));
    let read = pw.game_install("my-game").unwrap().unwrap();
    assert_eq!(read.dll_overrides, saved.dll_overrides);

    install.dll_overrides = Some(" ; ".to_owned());
    let saved = pw.set_game_install("my-game", install.clone()).unwrap();
    assert_eq!(saved.dll_overrides, None);

    install.dll_overrides = Some("dxgi".to_owned());
    let err = pw.set_game_install("my-game", install).unwrap_err();
    assert!(
        err.to_string().contains("doesn't say how to load it"),
        "{err}"
    );
}

#[tokio::test]
async fn game_settings_override_the_definition() {
    let tmp = tempfile::tempdir().unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .deployer(Greeter)
        .open()
        .unwrap();
    let mut def = new_game("my-game", "greeter");
    def.deployer
        .config
        .insert("greeting".to_owned(), "hello".into());
    pw.add_game(def).unwrap();
    let game = tmp.path().join("game");
    fs::create_dir_all(&game).unwrap();
    pw.set_game_path("my-game", &game).unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    let hello = || fs::read_to_string(game.join("hello.txt")).unwrap();

    let settings = pw.deployer_settings("my-game").unwrap();
    assert_eq!(settings[0].default, Some("hello".into()));
    assert_eq!(settings[0].value, None);

    pw.apply(&pw.plan_deploy(&profile).await.unwrap()).unwrap();
    assert_eq!(hello(), "hello");

    let mut install = pw.game_install("my-game").unwrap().unwrap();
    install.deployer.insert("rules".to_owned(), "x".into());
    let err = pw.set_game_install("my-game", install.clone()).unwrap_err();
    assert!(err.to_string().contains("no setting `rules`"), "{err}");
    install.deployer.clear();
    install.deployer.insert("greeting".to_owned(), "hi".into());
    pw.set_game_install("my-game", install.clone()).unwrap();
    assert_eq!(pw.deploy_status(&profile).unwrap(), DeployStatus::Stale);
    pw.apply(&pw.plan_deploy(&profile).await.unwrap()).unwrap();
    assert_eq!(hello(), "hi");
    assert_eq!(pw.deploy_status(&profile).unwrap(), DeployStatus::Deployed);

    // setting the path again keeps the rest
    pw.set_game_path("my-game", &game).unwrap();
    assert_eq!(
        pw.deployer_settings("my-game").unwrap()[0].value,
        Some("hi".into())
    );

    // files already placed can't change how they're linked, but they can
    // be undeployed and deployed again
    install.link = Some(LinkMethod::Symlink);
    let err = pw.set_game_install("my-game", install.clone()).unwrap_err();
    let fixes = err.blocker().unwrap().fixes;
    assert!(
        matches!(
            fixes.as_slice(),
            [
                crate::fix::Fix::Redeploy { instance: None, profile: p, .. },
                crate::fix::Fix::Undeploy { instance: None, .. },
            ] if p.id == profile.to_string()
        ),
        "{fixes:?}"
    );
    pw.apply(
        &pw.plan_undeploy(&DeployTarget::Game("my-game".into()))
            .unwrap(),
    )
    .unwrap();
    pw.set_game_install("my-game", install).unwrap();
    assert_eq!(
        pw.plan_deploy(&profile).await.unwrap().link,
        LinkMethod::Symlink
    );
}

/// Builds the load order a game keeps in its AppData folder.
struct LoadOrder;

impl Deployer for LoadOrder {
    fn kind(&self) -> &str {
        "load-order"
    }

    fn plan(&self, _: &DeployContext<'_>, _: &[InstalledMod]) -> Result<deploy::DesiredState> {
        Ok(Default::default())
    }

    fn builds(&self, _: &DeployContext<'_>) -> bool {
        true
    }

    fn build(
        &self,
        _: &DeployContext<'_>,
        build: &BuildContext<'_>,
        _: &[InstalledMod],
    ) -> Result<deploy::DesiredState> {
        fs::write(build.out.join("plugins.txt"), "modded").unwrap();
        Ok(deploy::DesiredState {
            placements: vec![deploy::Placement {
                dst: "appdata:plugins.txt".parse().unwrap(),
                src: deploy::Src::Built(crate::relpath::RelPath::new("plugins.txt").unwrap()),
                mod_name: "built".to_owned(),
            }],
            warnings: Vec::new(),
        })
    }
}

#[tokio::test]
async fn games_deploy_to_their_other_roots() {
    let tmp = tempfile::tempdir().unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .deployer(LoadOrder)
        .open()
        .unwrap();
    let mut def = new_game("my-game", "load-order");
    def.detect.steam = vec![1];
    def.roots = toml::from_str(
        r#"
        [appdata]
        path = "{localappdata}/My Game"
        allow = ["plugins.txt"]
        "#,
    )
    .unwrap();
    pw.add_game(def).unwrap();
    let game = tmp.path().join("steamapps/common/My Game");
    fs::create_dir_all(&game).unwrap();
    pw.set_game_path("my-game", &game).unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    let appdata_id = RootId::new("appdata").unwrap();

    // nothing to deploy into until there's a Proton prefix
    #[cfg(target_os = "linux")]
    {
        let err = pw.plan_deploy(&profile).await.unwrap_err();
        assert!(err.to_string().contains("Wine prefix"), "{err}");
        // which Proton makes once Steam starts it
        let blocker = err.blocker().expect("a blocker");
        assert!(blocker.fixes.is_empty(), "{blocker:?}");

        // a Steam compatdata folder is taken to mean the prefix in it
        let compatdata = tmp.path().join("steamapps/compatdata/1");
        fs::create_dir_all(compatdata.join("pfx/drive_c/users/steamuser/AppData/Local/My Game"))
            .unwrap();
        let resolved = pw
            .resolve_roots(&DeployTarget::Game("my-game".into()))
            .unwrap()
            .unwrap();
        let (_, appdata) = resolved.iter().next().unwrap();
        assert_eq!(appdata.origin, deploy::RootOrigin::Prefix);
        assert!(
            appdata
                .path
                .as_ref()
                .unwrap()
                .ends_with("AppData/Local/My Game")
        );

        let mut install = pw.game_install("my-game").unwrap().unwrap();
        install.prefix = Some(compatdata.clone());
        let saved = pw.set_game_install("my-game", install).unwrap();
        assert_eq!(
            saved.prefix,
            Some(compatdata.canonicalize().unwrap().join("pfx"))
        );
    }

    let mut install = pw.game_install("my-game").unwrap().unwrap();
    install
        .roots
        .insert(RootId::new("elsewhere").unwrap(), tmp.path().to_owned());
    let err = pw.set_game_install("my-game", install.clone()).unwrap_err();
    assert!(
        err.to_string().contains("no folder called `elsewhere`"),
        "{err}"
    );
    install.roots.clear();
    install
        .roots
        .insert(appdata_id.clone(), tmp.path().join("missing"));
    assert!(pw.set_game_install("my-game", install.clone()).is_err());

    let appdata = tmp.path().join("appdata");
    fs::create_dir_all(&appdata).unwrap();
    fs::write(appdata.join("plugins.txt"), "original").unwrap();
    install.roots.insert(appdata_id.clone(), appdata.clone());
    install.link = Some(LinkMethod::Symlink);
    pw.set_game_install("my-game", install.clone()).unwrap();

    pw.apply(&pw.plan_deploy(&profile).await.unwrap()).unwrap();
    let plugins = appdata.canonicalize().unwrap().join("plugins.txt");
    assert_eq!(fs::read_to_string(&plugins).unwrap(), "modded");
    assert!(!plugins.symlink_metadata().unwrap().file_type().is_symlink());
    assert_eq!(pw.deploy_status(&profile).unwrap(), DeployStatus::Deployed);

    // it can't move while something's deployed there
    install
        .roots
        .insert(appdata_id.clone(), tmp.path().to_owned());
    let err = pw.set_game_install("my-game", install).unwrap_err();
    assert!(
        matches!(err.fix(), Some(crate::fix::Fix::Redeploy { profile: p, .. }) if p.id == profile.to_string()),
        "{err}"
    );

    pw.apply(
        &pw.plan_undeploy(&DeployTarget::Game("my-game".into()))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(fs::read_to_string(&plugins).unwrap(), "original");
}

#[tokio::test]
async fn synced_profiles_are_taken_as_they_are_and_keep_local_changes() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("mods/Cool.pak");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, "v1").unwrap();
    let a = with_local_files(&tmp.path().join("a"));
    let profile = a.create_profile("my-game", "default").unwrap();
    a.add_mod(&profile, local_spec(&file), None, true)
        .await
        .unwrap();
    a.lock(&profile, false).await.unwrap();
    let mut doc = a.start_sync(&profile).unwrap();
    assert!(a.unsynced_changes(&profile).unwrap().is_empty());

    let b = with_local_files(&tmp.path().join("b"));
    let mut changed = b.watch_profiles();
    let applied = b.apply_synced(&doc, true).unwrap();
    assert!(applied.created && applied.changed);
    assert_eq!(applied.profile, profile);
    assert_eq!(
        changed.try_recv().unwrap(),
        ProfileChange {
            profile: profile.clone(),
            synced: true
        }
    );
    // nothing was resolved: the lockfile is a's
    let lock = b.load_lock(&profile).unwrap().unwrap();
    assert_eq!(lock.mods[0].hash, ContentHash::of(b"v1"));

    // the local mod's file has to come from a
    let missing = b.missing_local_files(&profile).unwrap();
    assert_eq!(missing.len(), 1);
    assert!(a.missing_local_files(&profile).unwrap().is_empty());
    let on_another_pc = |pw: &Patchwork| {
        pw.issues(&profile)
            .unwrap()
            .into_iter()
            .any(|i| i.kind == crate::issue::IssueKind::OnAnotherPc)
    };
    // b hasn't the game, so the file isn't wanted there yet
    assert!(!on_another_pc(&b));
    // setting it up has sync catch up
    set_up_game(&b, &tmp.path().join("b"));
    assert_eq!(
        changed.try_recv().unwrap(),
        ProfileChange {
            profile: profile.clone(),
            synced: false
        }
    );
    assert!(on_another_pc(&b));
    assert!(!on_another_pc(&a));
    let from_a = a.stored_file(&missing[0]).unwrap();
    let wrong = tmp.path().join("wrong.pak");
    fs::write(&wrong, "v2").unwrap();
    let err = b.add_synced_file(&missing[0], &wrong).unwrap_err();
    assert!(err.to_string().contains("isn't the one"), "{err}");
    b.add_synced_file(&missing[0], &from_a).unwrap();
    assert!(b.missing_local_files(&profile).unwrap().is_empty());
    assert!(!on_another_pc(&b));
    b.download_locked(&profile).await.unwrap();

    // a change on each side: b's isn't published yet when a's arrives
    b.set_enabled(&profile, "Cool", false).unwrap();
    assert_eq!(
        changed.try_recv().unwrap(),
        ProfileChange {
            profile: profile.clone(),
            synced: false
        }
    );
    a.set_hidden_tags(&profile, &["library".to_owned()])
        .unwrap();
    doc.extend(a.unsynced_changes(&profile).unwrap());
    let applied = b.apply_synced(&doc, true).unwrap();
    assert_eq!(applied.unpublished.len(), 1);
    let loaded = b.load_profile(&profile).unwrap();
    assert_eq!(loaded.hidden_tags, ["library"]);
    assert!(!loaded.mods[0].enabled);
    // until it's been published, it's still to be
    assert_eq!(b.unsynced_changes(&profile).unwrap(), applied.unpublished);
    doc.extend(applied.unpublished);
    assert!(b.apply_synced(&doc, true).unwrap().unpublished.is_empty());

    // a follower's changes stay, unless the sharer changes the same thing
    b.set_enabled(&profile, "Cool", true).unwrap();
    b.set_hidden_tags(&profile, &["mine".to_owned()]).unwrap();
    a.apply_synced(&doc, true).unwrap();
    a.set_hidden_tags(&profile, &["theirs".to_owned()]).unwrap();
    doc.extend(a.unsynced_changes(&profile).unwrap());
    let applied = b.apply_synced(&doc, false).unwrap();
    assert_eq!(applied.unpublished.len(), 1);
    let loaded = b.load_profile(&profile).unwrap();
    assert!(loaded.mods[0].enabled);
    assert_eq!(loaded.hidden_tags, ["theirs"]);
}

#[tokio::test]
async fn a_follower_keeps_the_mods_it_adds_and_takes_the_rest() {
    let tmp = tempfile::tempdir().unwrap();
    let mods = tmp.path().join("mods");
    fs::create_dir_all(&mods).unwrap();
    for name in ["Shared.pak", "Mine.pak", "Later.pak"] {
        fs::write(mods.join(name), name).unwrap();
    }
    let a = with_local_files(&tmp.path().join("a"));
    let profile = a.create_profile("my-game", "default").unwrap();
    a.add_mod(&profile, local_spec(&mods.join("Shared.pak")), None, true)
        .await
        .unwrap();
    a.lock(&profile, false).await.unwrap();
    let mut doc = a.start_sync(&profile).unwrap();
    assert!(!a.is_followed(&profile).unwrap());

    let b = with_local_files(&tmp.path().join("b"));
    b.apply_synced(&doc, false).unwrap();
    assert!(b.is_followed(&profile).unwrap());
    for m in b.missing_local_files(&profile).unwrap() {
        b.add_synced_file(&m, &a.stored_file(&m).unwrap()).unwrap();
    }
    // what a follower adds goes in its personal layer, to its own
    // computers rather than nowhere
    b.add_mod(&profile, local_spec(&mods.join("Mine.pak")), None, true)
        .await
        .unwrap();
    b.lock(&profile, false).await.unwrap();
    let loaded = b.load_profile(&profile).unwrap();
    assert!(loaded.is_personal(loaded.find("Mine").unwrap()));
    assert!(!loaded.is_personal(loaded.find("Shared").unwrap()));
    assert!(b.unsynced_changes(&profile).unwrap().is_empty());
    assert_eq!(b.load_shared_lock(&profile).unwrap().unwrap().mods.len(), 1);
    assert!(b.personal_layer(&profile).unwrap().is_some());
    // and nothing moves in or out of it by hand
    let mine = ["Mine".to_owned()];
    assert!(b.set_personal(&profile, &mine, false).is_err());
    assert!(
        b.set_personal(&profile, &["Shared".to_owned()], true)
            .is_err()
    );

    // the sharer adds one too, which moves the load order
    a.add_mod(&profile, local_spec(&mods.join("Later.pak")), None, true)
        .await
        .unwrap();
    a.lock(&profile, false).await.unwrap();
    doc.extend(a.unsynced_changes(&profile).unwrap());
    b.apply_synced(&doc, false).unwrap();
    for m in b.missing_local_files(&profile).unwrap() {
        b.add_synced_file(&m, &a.stored_file(&m).unwrap()).unwrap();
    }
    let loaded = b.load_profile(&profile).unwrap();
    let names: Vec<&str> = loaded.mods.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["Shared", "Mine", "Later"]);
    assert!(loaded.is_personal(loaded.find("Mine").unwrap()));
    assert_eq!(b.load_lock(&profile).unwrap().unwrap().mods.len(), 3);
    assert_eq!(b.load_shared_lock(&profile).unwrap().unwrap().mods.len(), 2);
}

#[tokio::test]
async fn mods_a_follower_added_before_go_in_its_personal_layer() {
    let tmp = tempfile::tempdir().unwrap();
    let mods = tmp.path().join("mods");
    fs::create_dir_all(&mods).unwrap();
    for name in ["Shared.pak", "Mine.pak"] {
        fs::write(mods.join(name), name).unwrap();
    }
    let a = with_local_files(&tmp.path().join("a"));
    let profile = a.create_profile("my-game", "default").unwrap();
    a.add_mod(&profile, local_spec(&mods.join("Shared.pak")), None, true)
        .await
        .unwrap();
    a.lock(&profile, false).await.unwrap();
    let doc = a.start_sync(&profile).unwrap();

    let b = with_local_files(&tmp.path().join("b"));
    b.apply_synced(&doc, false).unwrap();
    for m in b.missing_local_files(&profile).unwrap() {
        b.add_synced_file(&m, &a.stored_file(&m).unwrap()).unwrap();
    }
    // as an older build left it: followed, but not known to be
    let base = b.sync_base_file(&profile);
    let mut value: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&base).unwrap()).unwrap();
    value.as_object_mut().unwrap().remove("followed").unwrap();
    fs::write(&base, value.to_string()).unwrap();
    assert!(!b.is_followed(&profile).unwrap());
    b.add_mod(&profile, local_spec(&mods.join("Mine.pak")), None, true)
        .await
        .unwrap();
    b.lock(&profile, false).await.unwrap();
    let loaded = b.load_profile(&profile).unwrap();
    assert!(!loaded.is_personal(loaded.find("Mine").unwrap()));

    // the next sync puts it there, and it's still kept
    let applied = b.apply_synced(&doc, false).unwrap();
    assert!(applied.unpublished.is_empty());
    assert!(b.is_followed(&profile).unwrap());
    let loaded = b.load_profile(&profile).unwrap();
    assert!(loaded.is_personal(loaded.find("Mine").unwrap()));
    assert_eq!(b.load_lock(&profile).unwrap().unwrap().mods.len(), 2);
    assert_eq!(b.load_shared_lock(&profile).unwrap().unwrap().mods.len(), 1);
    assert!(b.unsynced_changes(&profile).unwrap().is_empty());
}

/// Places mods' files in the game's folder as they are.
struct AsPacked;

impl Deployer for AsPacked {
    fn kind(&self) -> &str {
        "as-packed"
    }

    fn plan(&self, _: &DeployContext<'_>, mods: &[InstalledMod]) -> Result<deploy::DesiredState> {
        Ok(deploy::DesiredState {
            placements: mods
                .iter()
                .flat_map(|m| {
                    m.files.iter().map(|f| deploy::Placement {
                        dst: deploy::Dest::game(f.rel.clone()),
                        src: m.src(f),
                        mod_name: m.name.clone(),
                    })
                })
                .collect(),
            warnings: Vec::new(),
        })
    }
}

/// Mods with a `looks/` folder install just one of the folders in it: the
/// look picked, or `plain`. They also have a shine to set, from 0 to 10.
struct Looks;

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Look {
    look: Option<String>,
    shine: Option<i64>,
}

impl Looks {
    fn picked(
        ctx: &crate::options::ModContext<'_>,
        answers: Option<&[crate::options::Answer]>,
    ) -> String {
        match answers {
            Some(answers) => answers[0].items[0].clone(),
            None => ctx
                .state::<Look>()
                .unwrap()
                .look
                .unwrap_or("plain".to_owned()),
        }
    }

    fn shine(
        ctx: &crate::options::ModContext<'_>,
        answers: Option<&[crate::options::Answer]>,
    ) -> i64 {
        let set = answers
            .into_iter()
            .flatten()
            .filter(|a| a.group == "extras")
            .find_map(|a| a.values.get("shine"));
        match set {
            Some(crate::options::Value::Int(shine)) if (0..=10).contains(shine) => *shine,
            _ => ctx.state::<Look>().unwrap().shine.unwrap_or(3),
        }
    }
}

impl crate::options::ModTransform for Looks {
    fn applies(&self, _: &crate::options::ModContext<'_>, m: &crate::options::ModPeek<'_>) -> bool {
        m.has_near_top("looks/plain/look.txt")
    }

    fn transform(
        &self,
        ctx: &crate::options::ModContext<'_>,
        m: &InstalledMod,
    ) -> Result<crate::options::Transformed> {
        let prefix = format!("looks/{}/", Self::picked(ctx, None));
        let folder = ctx.config()["folder"].as_str().unwrap();
        Ok(crate::options::Transformed {
            files: m
                .files
                .iter()
                .filter_map(|f| {
                    let rest = f.rel.as_str().split_once(&prefix)?.1;
                    Some((
                        RelPath::new(&format!("{folder}/{rest}")).ok()?,
                        f.rel.clone(),
                    ))
                })
                // and one that isn't there, which is left out
                .chain([(RelPath::new("x").unwrap(), RelPath::new("nope").unwrap())])
                .collect(),
            warnings: vec![format!("`{}` looks {}", m.name, Self::picked(ctx, None))],
        })
    }
}

impl crate::options::ModOptions for Looks {
    fn title(&self) -> String {
        "Looks".to_owned()
    }

    fn applies(&self, _: &crate::options::ModContext<'_>, m: &crate::options::ModPeek<'_>) -> bool {
        m.has_near_top("looks/plain/look.txt")
    }

    fn form(
        &self,
        ctx: &crate::options::ModContext<'_>,
        m: &InstalledMod,
        answers: Option<&[crate::options::Answer]>,
    ) -> Result<crate::options::Form> {
        use crate::options::{
            Answer, Field, FieldKind, Form, Group, GroupKind, Item, ItemState, Page, Pick, Value,
        };
        let picked = Self::picked(ctx, answers);
        let image = m.files.iter().find(|f| f.rel.file_name() == "fancy.png");
        Ok(Form {
            title: "Pretty Things".to_owned(),
            pages: vec![Page {
                title: "Main".to_owned(),
                groups: vec![
                    Group {
                        id: "look".to_owned(),
                        title: "Look".to_owned(),
                        kind: GroupKind::Pick {
                            pick: Pick::ExactlyOne,
                            items: ["plain", "fancy"]
                                .map(|look| Item {
                                    id: look.to_owned(),
                                    title: look.to_owned(),
                                    description: None,
                                    image: (look == "fancy").then(|| image.unwrap().rel.clone()),
                                    state: ItemState::Optional,
                                    picked: picked == look,
                                })
                                .into(),
                        },
                        defaulted: !ctx.saved(),
                        within: Vec::new(),
                        section: None,
                    },
                    Group {
                        id: "extras".to_owned(),
                        title: "Extras".to_owned(),
                        kind: GroupKind::Fields {
                            fields: vec![Field {
                                id: "shine".to_owned(),
                                title: "Shine".to_owned(),
                                description: None,
                                kind: FieldKind::Int {
                                    min: Some(0),
                                    max: Some(10),
                                    step: None,
                                },
                                value: Value::Int(Self::shine(ctx, answers)),
                                default: Some(Value::Int(3)),
                            }],
                        },
                        defaulted: !ctx.saved(),
                        within: Vec::new(),
                        section: None,
                    },
                ],
            }],
            summary: None,
            // so the settings button has something to flag
            warnings: if picked == "fancy" {
                vec!["Fancy needs a big screen".to_owned()]
            } else {
                Vec::new()
            },
            answers: vec![
                Answer::picks("look", vec![picked]),
                Answer::values(
                    "extras",
                    [("shine".to_owned(), Value::Int(Self::shine(ctx, answers)))].into(),
                ),
            ],
        })
    }

    fn save(
        &self,
        ctx: &crate::options::ModContext<'_>,
        _: &InstalledMod,
        answers: &[crate::options::Answer],
    ) -> Result<toml::Table> {
        let look = Look {
            look: Some(Self::picked(ctx, Some(answers))),
            shine: Some(Self::shine(ctx, Some(answers))),
        };
        Ok(toml::Table::try_from(&look).unwrap())
    }
}

struct LooksExtension;

impl Extension for LooksExtension {
    fn id(&self) -> &'static str {
        "looks"
    }

    fn register(&self, ext: &mut crate::ext::Registrar<'_>) {
        ext.mod_transform("pick", Looks).mod_options("pick", Looks);
    }
}

#[tokio::test]
async fn mod_options_change_what_mods_install() {
    use crate::options::{Answer, Value};

    let tmp = tempfile::tempdir().unwrap();
    let packed = tmp.path().join("mods/Pretty");
    for (file, text) in [
        ("Pretty/looks/plain/look.txt", "plain"),
        ("Pretty/looks/fancy/look.txt", "fancy"),
        ("Pretty/fancy.png", "png"),
    ] {
        let path = packed.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let pw = Patchwork::builder(Paths::rooted(&tmp.path().join("pw")))
        .source(LocalFiles)
        .deployer(AsPacked)
        .extension(LooksExtension)
        .open()
        .unwrap();
    let mut def = new_game("my-game", "as-packed");
    let mut looks = toml::Table::new();
    looks.insert(
        "pick".to_owned(),
        toml::Value::Table(toml::from_str(r#"folder = "Data""#).unwrap()),
    );
    def.ext.insert("looks".to_owned(), looks);
    pw.add_game(def).unwrap();
    let game = tmp.path().join("game");
    fs::create_dir_all(&game).unwrap();
    pw.set_game_path("my-game", &game).unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    pw.add_mod(&profile, local_spec(&packed), None, true)
        .await
        .unwrap();
    let look = game.canonicalize().unwrap().join("Data/look.txt");

    // until something's picked, it gets the defaults
    let plan = pw.plan_deploy(&profile).await.unwrap();
    assert!(
        plan.warnings.iter().any(|w| w == "`Pretty` looks plain"),
        "{:?}",
        plan.warnings
    );
    assert!(
        plan.warnings.iter().any(|w| w.contains("hasn't got nope")),
        "{:?}",
        plan.warnings
    );
    pw.apply(&plan).unwrap();
    assert_eq!(fs::read_to_string(&look).unwrap(), "plain");
    let found = pw.mods_with_options(&profile).unwrap();
    assert_eq!(
        found["Pretty"],
        [crate::ModOptionsInfo {
            id: "looks.pick".to_owned(),
            title: "Looks".to_owned(),
            saved: false,
        }]
    );

    let view = pw.mod_options(&profile, "Pretty", None, None).unwrap();
    assert_eq!(view.id, "looks.pick");
    assert_eq!(view.form.title, "Pretty Things");
    assert!(!view.saved);
    assert!(view.form.pages[0].groups[0].defaulted);
    assert!(view.form.pages[0].groups[0].items()[0].picked);
    assert_eq!(view.images.len(), 1);
    assert!(view.images["Pretty/fancy.png"].ends_with("fancy.png"));

    // trying answers out doesn't save them
    let fancy = [Answer::picks("look", vec!["fancy".to_owned()])];
    let view = pw
        .mod_options(&profile, "Pretty", Some("looks.pick"), Some(&fancy))
        .unwrap();
    assert!(view.form.pages[0].groups[0].items()[1].picked);
    assert_eq!(pw.deploy_status(&profile).unwrap(), DeployStatus::Deployed);

    assert!(pw.options_warnings(&profile).unwrap().is_empty());
    pw.set_mod_options(&profile, "Pretty", None, Some(&view.form.answers))
        .unwrap();
    assert!(pw.mods_with_options(&profile).unwrap()["Pretty"][0].saved);
    // what the saved picks warn about is there before the form's opened
    assert_eq!(
        pw.options_warnings(&profile).unwrap()["Pretty"],
        [crate::ModOptionsWarnings {
            id: "looks.pick".to_owned(),
            title: "Looks".to_owned(),
            warnings: vec!["Fancy needs a big screen".to_owned()],
        }]
    );
    assert_eq!(pw.deploy_status(&profile).unwrap(), DeployStatus::Stale);
    pw.apply(&pw.plan_deploy(&profile).await.unwrap()).unwrap();
    assert_eq!(fs::read_to_string(&look).unwrap(), "fancy");

    // values are checked against their fields before the extension sees
    // them, with whole numbers taken for numbers and so on
    let mut answers = view.form.answers.clone();
    answers[1].values.insert("shine".to_owned(), Value::Int(11));
    let err = pw
        .set_mod_options(&profile, "Pretty", None, Some(&answers))
        .unwrap_err();
    assert!(err.to_string().contains("11 is more than 10"), "{err}");
    // and shown as warnings while trying them out
    let tried = pw
        .mod_options(&profile, "Pretty", None, Some(&answers))
        .unwrap();
    assert!(
        tried
            .form
            .warnings
            .iter()
            .any(|w| w.contains("11 is more than 10")),
        "{:?}",
        tried.form.warnings
    );
    answers[1]
        .values
        .insert("shine".to_owned(), Value::Text("lots".to_owned()));
    let err = pw
        .set_mod_options(&profile, "Pretty", None, Some(&answers))
        .unwrap_err();
    assert!(
        err.to_string().contains("a whole number from 0 to 10"),
        "{err}"
    );
    answers[1].values.insert("nope".to_owned(), Value::Int(1));
    answers[1].values.insert("shine".to_owned(), Value::Int(7));
    let err = pw
        .set_mod_options(&profile, "Pretty", None, Some(&answers))
        .unwrap_err();
    assert!(err.to_string().contains("no setting `nope`"), "{err}");
    answers[1].values.remove("nope");
    pw.set_mod_options(&profile, "Pretty", None, Some(&answers))
        .unwrap();
    let view = pw.mod_options(&profile, "Pretty", None, None).unwrap();
    assert_eq!(
        view.form.pages[0].groups[1].fields()[0].value,
        Value::Int(7)
    );
    assert!(view.form.pages[0].groups[0].items()[1].picked);

    // forgetting them goes back to the defaults
    pw.set_mod_options(&profile, "Pretty", None, None).unwrap();
    assert!(
        !pw.mod_options(&profile, "Pretty", None, None)
            .unwrap()
            .saved
    );
    pw.apply(&pw.plan_deploy(&profile).await.unwrap()).unwrap();
    assert_eq!(fs::read_to_string(&look).unwrap(), "plain");

    // and nothing's done for games that don't turn it on
    let err = pw
        .mod_options(&profile, "Pretty", Some("looks.other"), None)
        .unwrap_err();
    assert!(err.to_string().contains("`looks.other`"), "{err}");
}

#[tokio::test]
async fn what_tools_write_is_captured_as_a_mod() {
    let tmp = tempfile::tempdir().unwrap();
    let packed = tmp.path().join("mods/Body");
    fs::create_dir_all(packed.join("Data/meshes")).unwrap();
    fs::write(packed.join("Data/meshes/body.nif"), "base body").unwrap();
    let pw = Patchwork::builder(Paths::rooted(&tmp.path().join("pw")))
        .source(LocalFiles)
        .deployer(AsPacked)
        .open()
        .unwrap();
    let mut def = new_game("my-game", "as-packed");
    def.capture = Some(crate::game::CaptureDef {
        folders: vec![RelPath::new("Data").unwrap()],
        ignore: vec!["**/*.log".to_owned().try_into().unwrap()],
    });
    pw.add_game(def).unwrap();
    let game = tmp.path().join("game");
    fs::create_dir_all(game.join("Data")).unwrap();
    fs::write(game.join("Data/Game.esm"), "the game's own").unwrap();
    pw.set_game_path("my-game", &game).unwrap();
    let game = game.canonicalize().unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    pw.add_mod(&profile, local_spec(&packed), None, true)
        .await
        .unwrap();

    // nothing to capture from until it's deployed
    assert!(pw.tool_output(&profile).is_err());
    pw.apply(&pw.plan_deploy(&profile).await.unwrap()).unwrap();
    assert!(pw.tool_output(&profile).unwrap().is_empty());

    // a tool writes a plugin and rebuilds the body, and its log is left be
    fs::write(game.join("Data/Patch.esp"), "patch").unwrap();
    fs::remove_file(game.join("Data/meshes/body.nif")).unwrap();
    fs::write(game.join("Data/meshes/body.nif"), "built body").unwrap();
    fs::write(game.join("Data/tool.log"), "log").unwrap();
    // deploying again before capturing doesn't lose track of them
    pw.apply(&pw.plan_deploy(&profile).await.unwrap()).unwrap();
    let output = pw.tool_output(&profile).unwrap();
    assert_eq!(output.files.len(), 1, "{output:?}");
    assert_eq!(output.files[0].path.as_str(), "Data/Patch.esp");
    // ... though the body went back to the mod's
    assert_eq!(
        fs::read_to_string(game.join("Data/meshes/body.nif")).unwrap(),
        "base body"
    );
    fs::remove_file(game.join("Data/meshes/body.nif")).unwrap();
    fs::write(game.join("Data/meshes/body.nif"), "built body").unwrap();

    let captured = pw.capture(&profile, "Tool Output").await.unwrap();
    assert!(captured.added);
    assert_eq!(captured.output.files.len(), 2);
    assert_eq!(
        captured.output.files[1].replaces.as_deref(),
        Some("Body"),
        "{:?}",
        captured.output
    );
    assert!(!game.join("Data/Patch.esp").exists());
    let loaded = pw.load_profile(&profile).unwrap();
    assert_eq!(loaded.mods.last().unwrap().name, "Tool Output");

    // deploying puts them back, from the mod, which wins over the body's
    pw.apply(&pw.plan_deploy(&profile).await.unwrap()).unwrap();
    assert_eq!(
        fs::read_to_string(game.join("Data/Patch.esp")).unwrap(),
        "patch"
    );
    assert_eq!(
        fs::read_to_string(game.join("Data/meshes/body.nif")).unwrap(),
        "built body"
    );
    assert!(pw.tool_output(&profile).unwrap().is_empty());

    // running the tool again adds to the same mod
    fs::write(game.join("Data/Another.esp"), "another").unwrap();
    let captured = pw.capture(&profile, "Tool Output").await.unwrap();
    assert!(!captured.added);
    pw.apply(&pw.plan_deploy(&profile).await.unwrap()).unwrap();
    assert_eq!(
        fs::read_to_string(game.join("Data/Another.esp")).unwrap(),
        "another"
    );
    assert_eq!(pw.load_profile(&profile).unwrap().mods.len(), 2);

    // a mod that wasn't captured isn't added to
    fs::write(game.join("Data/Third.esp"), "third").unwrap();
    assert!(pw.capture(&profile, "Body").await.is_err());
    assert!(game.join("Data/Third.esp").exists());
}

#[cfg(unix)]
#[tokio::test]
async fn tools_run_through_patchwork_have_what_they_write_captured() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = tempfile::tempdir().unwrap();
    let packed = tmp.path().join("mods/Body");
    fs::create_dir_all(packed.join("Data/meshes")).unwrap();
    fs::write(packed.join("Data/meshes/body.nif"), "base body").unwrap();
    let pw = Patchwork::builder(Paths::rooted(&tmp.path().join("pw")))
        .source(LocalFiles)
        .deployer(AsPacked)
        .open()
        .unwrap();
    let mut def = new_game("my-game", "as-packed");
    def.link = crate::game::LinkMethod::Hardlink;
    def.capture = Some(crate::game::CaptureDef {
        folders: vec![RelPath::new("Data").unwrap()],
        ignore: Vec::new(),
    });
    pw.add_game(def).unwrap();
    let game = tmp.path().join("game");
    fs::create_dir_all(game.join("Data")).unwrap();
    pw.set_game_path("my-game", &game).unwrap();
    let game = game.canonicalize().unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    pw.add_mod(&profile, local_spec(&packed), None, true)
        .await
        .unwrap();
    pw.apply(&pw.plan_deploy(&profile).await.unwrap()).unwrap();
    // there before the tool ran, so not its
    fs::write(game.join("Data/Stray.esp"), "stray").unwrap();

    // writes a plugin, and notes whether the body was read-only meanwhile
    let tool = tmp.path().join("tool.sh");
    fs::write(
        &tool,
        "#!/bin/sh\necho patch > \"$1/Data/Patch.esp\"\nls -l \"$1/Data/meshes/body.nif\" > \"$2\"\nexit $3\n",
    )
    .unwrap();
    fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();
    let mode = tmp.path().join("mode");
    let args = |code: &str| {
        vec![
            game.to_string_lossy().into_owned(),
            mode.to_string_lossy().into_owned(),
            code.to_owned(),
        ]
    };

    // a tool that fails leaves what it wrote be
    let failing = pw.plan_tool(&profile, &tool, args("3")).unwrap();
    let ran = pw
        .run_tool(&profile, &failing, "Tool Output")
        .await
        .unwrap();
    assert!(!ran.success);
    assert!(ran.captured.is_none());
    assert!(game.join("Data/Patch.esp").exists());
    fs::remove_file(game.join("Data/Patch.esp")).unwrap();

    let launch = pw.plan_tool(&profile, &tool, args("0")).unwrap();
    // the name's checked before it runs
    assert!(pw.run_tool(&profile, &launch, "Body").await.is_err());
    let ran = pw.run_tool(&profile, &launch, "Tool Output").await.unwrap();
    assert!(ran.success, "{}", ran.status);
    assert_eq!(ran.protected, 1);
    assert!(
        fs::read_to_string(&mode).unwrap().starts_with("-r--r--r--"),
        "{}",
        fs::read_to_string(&mode).unwrap()
    );
    let captured = ran.captured.unwrap();
    assert!(captured.added);
    let paths: Vec<&str> = captured
        .output
        .files
        .iter()
        .map(|f| f.path.as_str())
        .collect();
    assert_eq!(paths, ["Data/Patch.esp"]);
    assert!(game.join("Data/Stray.esp").exists());
    // and the store's copy is writable again
    let body = game.join("Data/meshes/body.nif");
    assert!(!body.metadata().unwrap().permissions().readonly());
}

/// Resolves every mod to `<dir>/<loader>.jar` (which has to be there), at
/// a version naming the game version and loader it was told about. Every
/// mod says it's only for fabric.
struct ByLoader(PathBuf);

#[async_trait::async_trait]
impl Source for ByLoader {
    fn id(&self) -> &str {
        "by-loader"
    }

    async fn resolve(
        &self,
        ctx: &SourceContext<'_>,
        id: &str,
        _: Option<&str>,
    ) -> Result<crate::source::ResolvedMod> {
        let env = ctx.env.expect("the profile picks its env");
        let loader = env.get("loader").unwrap();
        Ok(crate::source::ResolvedMod {
            size: None,
            id: id.to_owned(),
            name: id.to_owned(),
            version: Some(format!("{}+{loader}", env.get("version").unwrap())),
            artifact: ArtifactLocation::Path {
                path: self.0.join(format!("{loader}.jar")),
            },
            format: ArtifactFormat::File,
            dependencies: Vec::new(),
            soft_dependencies: Vec::new(),
            incompatible: Default::default(),
            game_versions: None,
            env: compat::EnvSupport::default().with("loader", ["fabric"]),
            kind: None,
        })
    }
}

#[tokio::test]
async fn mods_are_locked_for_what_the_profile_picks_and_relocked_when_it_changes() {
    let tmp = tempfile::tempdir().unwrap();
    let jars = tmp.path().join("jars");
    fs::create_dir_all(&jars).unwrap();
    for loader in ["fabric", "quilt"] {
        fs::write(jars.join(format!("{loader}.jar")), loader).unwrap();
    }
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .source(ByLoader(jars))
        .deployer(NoDeployer)
        .open()
        .unwrap();
    let mut def = new_game("blocks", "none");
    def.env = toml::from_str(
        r#"
        version = { name = "Game version" }
        loader = { name = "Mod loader", choices = ["fabric", "quilt"], default = "fabric" }
        "#,
    )
    .unwrap();
    pw.add_game(def).unwrap();
    let profile = pw.create_profile("blocks", "default").unwrap();
    pw.set_env(&profile, "version", Some("1.21.1")).unwrap();

    // no install, but what the profile picks is enough to go on
    let env = pw.profile_env(&profile).unwrap().unwrap();
    assert_eq!(env.version.as_deref(), Some("1.21.1"));
    assert_eq!(env.get("loader"), Some("fabric"));

    let spec = ModSpec {
        source: "by-loader".to_owned(),
        id: "a".to_owned(),
        version: None,
    };
    pw.add_mod(&profile, spec, None, true).await.unwrap();
    let lock = pw.lock(&profile, false).await.unwrap();
    assert_eq!(lock.mods[0].version.as_deref(), Some("1.21.1+fabric"));
    assert_eq!(
        lock.game.env.get("loader").map(String::as_str),
        Some("fabric")
    );
    assert_eq!(pw.issues(&profile).unwrap(), []);

    // picks are checked against the game's choices, ignoring case
    pw.set_env(&profile, "loader", Some("Quilt")).unwrap();
    assert_eq!(pw.load_profile(&profile).unwrap().env["loader"], "quilt");
    assert!(pw.set_env(&profile, "loader", Some("forge")).is_err());
    assert!(pw.set_env(&profile, "shaders", Some("iris")).is_err());

    // a changed pick relocks without being asked to update
    let lock = pw.lock(&profile, false).await.unwrap();
    assert_eq!(lock.mods[0].version.as_deref(), Some("1.21.1+quilt"));
    let issues = pw.issues(&profile).unwrap();
    assert_eq!(issues.len(), 1);
    assert!(
        issues[0]
            .message
            .contains("is for Mod loader fabric, but the profile uses quilt"),
        "{}",
        issues[0].message
    );

    // and going back to the default is a change too
    pw.set_env(&profile, "loader", None).unwrap();
    let lock = pw.lock(&profile, false).await.unwrap();
    assert_eq!(lock.mods[0].version.as_deref(), Some("1.21.1+fabric"));
    assert_eq!(pw.issues(&profile).unwrap(), []);
}

#[test]
fn env_defaults_have_to_be_among_the_choices() {
    let bad: std::result::Result<crate::game::EnvDefs, _> =
        toml::from_str(r#"loader = { name = "Loader", choices = ["fabric"], default = "forge" }"#);
    assert!(
        bad.unwrap_err()
            .to_string()
            .contains("isn't one of its choices")
    );
    let bad: std::result::Result<crate::game::EnvDefs, _> =
        toml::from_str(r#"Loader = { name = "Loader" }"#);
    assert!(bad.unwrap_err().to_string().contains("valid env id"));
}

/// Builds `options.txt` into the game's folder.
struct Options;

impl Deployer for Options {
    fn kind(&self) -> &str {
        "options"
    }

    fn plan(&self, _: &DeployContext<'_>, _: &[InstalledMod]) -> Result<deploy::DesiredState> {
        Ok(Default::default())
    }

    fn builds(&self, _: &DeployContext<'_>) -> bool {
        true
    }

    fn build(
        &self,
        _: &DeployContext<'_>,
        build: &BuildContext<'_>,
        _: &[InstalledMod],
    ) -> Result<deploy::DesiredState> {
        fs::write(build.out.join("options.txt"), "modded").unwrap();
        let dst = crate::relpath::RelPath::new("options.txt").unwrap();
        Ok(deploy::DesiredState {
            placements: vec![deploy::Placement {
                dst: deploy::Dest::game(dst.clone()),
                src: deploy::Src::Built(dst),
                mod_name: "built".to_owned(),
            }],
            warnings: Vec::new(),
        })
    }
}

#[tokio::test]
async fn profiles_with_instances_are_each_deployed_to_their_own() {
    let tmp = tempfile::tempdir().unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .deployer(Options)
        .open()
        .unwrap();
    let mut def = new_game("my-game", "options");
    def.instances = Some(crate::game::InstancesDef { default: true });
    pw.add_game(def).unwrap();
    let a = pw.create_profile("my-game", "a").unwrap();
    let b = pw.create_profile("my-game", "b").unwrap();

    // no game folder needed, and deploying one leaves the other be
    pw.apply(&pw.plan_deploy(&a).await.unwrap()).unwrap();
    pw.apply(&pw.plan_deploy(&b).await.unwrap()).unwrap();
    for profile in [&a, &b] {
        let options = pw.instance_dir(profile).join("options.txt");
        assert_eq!(fs::read_to_string(options).unwrap(), "modded");
        assert_eq!(pw.deploy_status(profile).unwrap(), DeployStatus::Deployed);
    }

    // switching to the game's folder needs it undeployed first
    let err = pw.set_instance(&a, Some(false)).unwrap_err();
    assert_eq!(
        err.fix().unwrap().command(None),
        "patchwork --profile my-game/a undeploy",
        "{err}"
    );
    let a_loaded = pw.load_profile(&a).unwrap();
    let target = pw.deploy_target(&a_loaded).unwrap();
    pw.apply(&pw.plan_undeploy(&target).unwrap()).unwrap();
    assert!(!pw.instance_dir(&a).join("options.txt").exists());
    pw.set_instance(&a, Some(false)).unwrap();
    assert_eq!(
        pw.deploy_target(&a_loaded).unwrap(),
        DeployTarget::Game("my-game".into())
    );
    // which isn't set up
    assert!(pw.plan_deploy(&a).await.is_err());

    // copies use an instance if the original does, but not its files
    let c = pw.duplicate_profile(&a, "c").unwrap();
    assert!(!pw.uses_instance(&pw.load_profile(&c).unwrap()).unwrap());

    // deleting a profile deletes its instance, with what the game put
    // there, without undeploying first since everything goes with it
    let b_loaded = pw.load_profile(&b).unwrap();
    let target = pw.deploy_target(&b_loaded).unwrap();
    let saves = pw.instance_dir(&b).join("saves");
    fs::create_dir_all(&saves).unwrap();
    fs::write(saves.join("world.dat"), "world").unwrap();
    let contents = pw.instance_contents(&b).unwrap().unwrap();
    assert_eq!(contents.dir, pw.instance_dir(&b));
    assert!(contents.bytes >= "modded".len() as u64 + "world".len() as u64);
    pw.remove_profile(&b).unwrap();
    assert!(!pw.instance_dir(&b).exists());
    assert!(pw.instance_contents(&b).unwrap().is_none());
    assert!(
        !pw.paths
            .deployments()
            .join(format!("{}.json", target.key()))
            .exists()
    );
}

#[test]
fn only_games_with_instances_let_profiles_use_one() {
    let tmp = tempfile::tempdir().unwrap();
    let pw = with_local_files(tmp.path());
    let profile = pw.create_profile("my-game", "default").unwrap();
    let err = pw.set_instance(&profile, Some(true)).unwrap_err();
    assert!(err.to_string().contains("can't have instances"), "{err}");
    pw.set_instance(&profile, None).unwrap();
    let loaded = pw.load_profile(&profile).unwrap();
    assert!(!pw.uses_instance(&loaded).unwrap());
}

/// Keeps a list of names for a profile or a mod.
struct Names;

impl Extension for Names {
    fn id(&self) -> &'static str {
        "names"
    }

    fn register(&self, _: &mut crate::ext::Registrar<'_>) {}
}

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
struct NamesState {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    names: Vec<String>,
}

fn names(names: &[&str]) -> NamesState {
    NamesState {
        names: names.iter().map(|n| n.to_string()).collect(),
    }
}

#[tokio::test]
async fn extension_state_is_kept_and_makes_deploys_stale() {
    use crate::ext::StateOf;

    let tmp = tempfile::tempdir().unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .deployer(NoDeployer)
        .extension(Names)
        .open()
        .unwrap();
    let mut def = new_game("my-game", "none");
    def.ext.insert("names".to_owned(), toml::Table::new());
    pw.add_game(def).unwrap();
    let game = tmp.path().join("game");
    fs::create_dir_all(&game).unwrap();
    pw.set_game_path("my-game", &game).unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    pw.apply(&pw.plan_deploy(&profile).await.unwrap()).unwrap();
    assert_eq!(pw.deploy_status(&profile).unwrap(), DeployStatus::Deployed);

    let state: NamesState = pw.ext_state(&profile, "names", StateOf::Profile).unwrap();
    assert_eq!(state, NamesState::default());
    pw.set_ext_state(&profile, "names", StateOf::Profile, &names(&["a"]))
        .unwrap();
    let state: NamesState = pw.ext_state(&profile, "names", StateOf::Profile).unwrap();
    assert_eq!(state, names(&["a"]));
    assert_eq!(pw.deploy_status(&profile).unwrap(), DeployStatus::Stale);

    // what's deployed is kept in the history, so reverting brings back the
    // state as it was then
    pw.apply(&pw.plan_deploy(&profile).await.unwrap()).unwrap();
    assert_eq!(pw.deploy_status(&profile).unwrap(), DeployStatus::Deployed);
    pw.set_ext_state(&profile, "names", StateOf::Profile, &names(&["b"]))
        .unwrap();
    assert!(pw.has_changes(&profile).unwrap());
    let history = pw.history(&profile).unwrap();
    assert_eq!(
        history.last().unwrap().changes,
        [Change::Ext {
            id: "names".to_owned()
        }]
    );
    pw.revert(&profile).unwrap();
    let state: NamesState = pw.ext_state(&profile, "names", StateOf::Profile).unwrap();
    assert_eq!(state, names(&["a"]));
}

#[test]
fn extensions_are_only_on_for_games_that_ask_for_them() {
    use crate::ext::StateOf;

    let tmp = tempfile::tempdir().unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .deployer(NoDeployer)
        .extension(Names)
        .open()
        .unwrap();
    pw.add_game(new_game("plain", "none")).unwrap();
    let mut def = new_game("fancy", "none");
    def.ext.insert("names".to_owned(), toml::Table::new());
    def.ext.insert("elsewhere".to_owned(), toml::Table::new());
    pw.add_game(def).unwrap();

    let registry = pw.registry();
    let plain = &registry.game("plain").unwrap().value;
    let fancy = &registry.game("fancy").unwrap().value;
    assert!(pw.extensions_on(plain).is_empty());
    assert_eq!(pw.extensions_on(fancy), ["names"]);
    assert_eq!(pw.missing_extensions(fancy), ["elsewhere"]);

    let profile = pw.create_profile("plain", "default").unwrap();
    let err = pw
        .set_ext_state(&profile, "names", StateOf::Profile, &names(&["a"]))
        .unwrap_err();
    assert!(err.to_string().contains("isn't on for"), "{err}");

    // an extension this build lacks is an issue, and its state is left as
    // it was
    let profile = pw.create_profile("fancy", "default").unwrap();
    let issues = pw.issues(&profile).unwrap();
    assert_eq!(issues.len(), 1);
    assert_eq!(
        issues[0].kind,
        crate::issue::IssueKind::MissingExtension {
            id: "elsewhere".to_owned()
        }
    );
    let mut loaded = pw.load_profile(&profile).unwrap();
    let theirs: toml::Table = toml::from_str("v = 3\nwhatever = [1, 2]").unwrap();
    loaded.ext.insert("elsewhere".to_owned(), theirs.clone());
    pw.save_profile(&profile, &loaded).unwrap();
    pw.set_ext_state(&profile, "names", StateOf::Profile, &names(&["a"]))
        .unwrap();
    assert_eq!(pw.load_profile(&profile).unwrap().ext["elsewhere"], theirs);
}

#[test]
fn clashing_extensions_stop_patchwork_opening() {
    struct Again;

    impl Extension for Again {
        fn id(&self) -> &'static str {
            "again"
        }

        fn register(&self, ext: &mut crate::ext::Registrar<'_>) {
            ext.deployer(NoDeployer);
        }
    }

    let tmp = tempfile::tempdir().unwrap();
    let err = Patchwork::builder(Paths::rooted(tmp.path()))
        .deployer(NoDeployer)
        .extension(Again)
        .open()
        .err()
        .unwrap();
    assert!(
        err.to_string()
            .contains("deployer `none` is registered by both the builder and extension `again`"),
        "{err}"
    );
}

/// A list of whatever the game's `[ext.lists.letters]` says, with the ones
/// in capitals in a tier of their own before the rest.
struct Letters;

impl crate::list::OrderedList for Letters {
    fn title(&self) -> String {
        "Letters".to_owned()
    }

    fn items(
        &self,
        ctx: &crate::list::ListContext<'_>,
        _: &[InstalledMod],
    ) -> Result<crate::list::ListItems> {
        let items = ctx.config()["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| {
                let name = v.as_str().unwrap().to_owned();
                crate::list::ListItem {
                    tier: if name.chars().all(|c| c.is_ascii_uppercase()) {
                        0
                    } else {
                        1
                    },
                    name,
                    mod_name: "m".to_owned(),
                    badges: Vec::new(),
                    after: Vec::new(),
                    detail: None,
                    can_disable: true,
                }
            })
            .collect();
        Ok(crate::list::ListItems {
            items,
            ..Default::default()
        })
    }
}

struct Lists;

impl Extension for Lists {
    fn id(&self) -> &'static str {
        "lists"
    }

    fn register(&self, ext: &mut crate::ext::Registrar<'_>) {
        ext.deployer(Writer).ordered_list("letters", Letters);
    }
}

/// Writes the enabled letters into `order.txt`.
struct Writer;

impl Deployer for Writer {
    fn kind(&self) -> &str {
        "writer"
    }

    fn plan(&self, _: &DeployContext<'_>, _: &[InstalledMod]) -> Result<deploy::DesiredState> {
        Ok(Default::default())
    }

    fn builds(&self, _: &DeployContext<'_>) -> bool {
        true
    }

    fn build(
        &self,
        _: &DeployContext<'_>,
        build: &BuildContext<'_>,
        _: &[InstalledMod],
    ) -> Result<deploy::DesiredState> {
        let list = build.list("lists.letters").unwrap();
        let text: Vec<&str> = list
            .items
            .iter()
            .filter(|i| i.enabled)
            .map(|i| i.item.name.as_str())
            .collect();
        fs::write(build.out.join("order.txt"), text.join(" ")).unwrap();
        let dst = crate::relpath::RelPath::new("order.txt").unwrap();
        Ok(deploy::DesiredState {
            placements: vec![deploy::Placement {
                dst: deploy::Dest::game(dst.clone()),
                src: deploy::Src::Built(dst),
                mod_name: "built".to_owned(),
            }],
            warnings: Vec::new(),
        })
    }
}

fn lettered_game(off: &[&str]) -> GameDef {
    let mut def = new_game("my-game", "writer");
    let mut ext = toml::Table::new();
    ext.insert(
        "letters".to_owned(),
        toml::Value::Table(toml::from_str(r#"items = ["a", "b", "C", "d"]"#).unwrap()),
    );
    if !off.is_empty() {
        ext.insert(
            "off".to_owned(),
            toml::Value::Array(off.iter().map(|o| toml::Value::from(*o)).collect()),
        );
    }
    def.ext.insert("lists".to_owned(), ext);
    def
}

#[tokio::test]
async fn ordered_lists_are_saved_and_given_to_the_deployer() {
    use crate::list::ListEntry;

    let tmp = tempfile::tempdir().unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .extension(Lists)
        .open()
        .unwrap();
    pw.add_game(lettered_game(&[])).unwrap();
    let game = tmp.path().join("game");
    fs::create_dir_all(&game).unwrap();
    pw.set_game_path("my-game", &game).unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    let order = || -> Vec<String> {
        pw.list(&profile, "lists.letters")
            .unwrap()
            .items
            .into_iter()
            .map(|i| i.item.name)
            .collect()
    };

    assert_eq!(
        pw.lists(&profile).unwrap(),
        [ListInfo {
            id: "lists.letters".to_owned(),
            title: "Letters".to_owned()
        }]
    );
    assert_eq!(order(), ["C", "a", "b", "d"]);
    pw.apply(&pw.plan_deploy(&profile).await.unwrap()).unwrap();
    assert_eq!(
        fs::read_to_string(game.join("order.txt")).unwrap(),
        "C a b d"
    );

    // a move stays in its tier, and makes the deploy stale
    assert_eq!(
        pw.move_in_list(&profile, "lists.letters", "d", &Position::Top)
            .unwrap(),
        1
    );
    pw.set_list_enabled(&profile, "lists.letters", "b", false)
        .unwrap();
    assert_eq!(order(), ["C", "d", "a", "b"]);
    assert_eq!(pw.deploy_status(&profile).unwrap(), DeployStatus::Stale);
    pw.apply(&pw.plan_deploy(&profile).await.unwrap()).unwrap();
    assert_eq!(fs::read_to_string(game.join("order.txt")).unwrap(), "C d a");
    let history = pw.history(&profile).unwrap();
    assert_eq!(
        history.last().unwrap().changes,
        [Change::List {
            id: "lists.letters".to_owned(),
            title: "Letters".to_owned()
        }]
    );

    // it's kept in the extension's state, where typed state can sit next
    // to it without either disturbing the other
    let saved = &pw.load_profile(&profile).unwrap().ext["lists"];
    assert_eq!(saved["letters"].as_array().unwrap().len(), 4);
    pw.set_ext_state(
        &profile,
        "lists",
        crate::ext::StateOf::Profile,
        &names(&["x"]),
    )
    .unwrap();
    assert_eq!(order(), ["C", "d", "a", "b"]);

    // items left out of a save keep their places
    pw.set_list(
        &profile,
        "lists.letters",
        vec![ListEntry {
            name: "a".to_owned(),
            enabled: true,
        }],
    )
    .unwrap();
    assert_eq!(order(), ["C", "d", "a", "b"]);
    let err = pw
        .set_list(
            &profile,
            "lists.letters",
            vec![
                ListEntry {
                    name: "a".to_owned(),
                    enabled: true,
                },
                ListEntry {
                    name: "A".to_owned(),
                    enabled: true,
                },
            ],
        )
        .unwrap_err();
    assert!(err.to_string().contains("twice"), "{err}");
}

#[test]
fn lists_can_be_turned_off_by_name() {
    let tmp = tempfile::tempdir().unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .extension(Lists)
        .open()
        .unwrap();
    pw.add_game(lettered_game(&["letters", "lettters"]))
        .unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    assert!(pw.lists(&profile).unwrap().is_empty());
    assert!(pw.list(&profile, "lists.letters").is_err());
    let issues = pw.issues(&profile).unwrap();
    assert_eq!(
        issues.iter().map(|i| &i.kind).collect::<Vec<_>>(),
        [&crate::issue::IssueKind::UnknownHook {
            ext: "lists".to_owned(),
            name: "lettters".to_owned()
        }]
    );
}

/// Warns about each enabled vowel in its extension's `letters` list.
struct Vowels;

impl crate::check::Check for Vowels {
    fn check(
        &self,
        ctx: &crate::check::CheckContext<'_>,
        _: &[InstalledMod],
    ) -> Vec<crate::check::Problem> {
        let Some(list) = ctx.list("letters") else {
            return Vec::new();
        };
        list.items
            .iter()
            .filter(|i| i.enabled && "aeiou".contains(&i.item.name))
            .map(|i| {
                crate::check::Problem::warning(format!("{} is a vowel", i.item.name))
                    .about_mod(&i.item.mod_name)
                    .about_list("letters")
            })
            .collect()
    }
}

struct Checked;

impl Extension for Checked {
    fn id(&self) -> &'static str {
        "checked"
    }

    fn register(&self, ext: &mut crate::ext::Registrar<'_>) {
        ext.ordered_list("letters", Letters).check("vowels", Vowels);
    }
}

fn checked_game(off: &[&str]) -> GameDef {
    let mut def = lettered_game(&[]);
    let mut ext = def.ext["lists"].clone();
    if !off.is_empty() {
        ext.insert(
            "off".to_owned(),
            toml::Value::Array(off.iter().map(|o| toml::Value::from(*o)).collect()),
        );
    }
    def.ext.insert("checked".to_owned(), ext);
    def
}

#[tokio::test]
async fn checks_report_issues_and_problems_with_their_lists() {
    let tmp = tempfile::tempdir().unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .extension(Lists)
        .extension(Checked)
        .open()
        .unwrap();
    pw.add_game(checked_game(&[])).unwrap();
    let game = tmp.path().join("game");
    fs::create_dir_all(&game).unwrap();
    pw.set_game_path("my-game", &game).unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();

    let plan = pw.plan_deploy(&profile).await.unwrap();
    assert_eq!(plan.warnings, ["a is a vowel"]);
    let issues = pw.issues(&profile).unwrap();
    assert_eq!(issues.len(), 1, "{issues:?}");
    assert_eq!(issues[0].message, "a is a vowel");
    assert_eq!(issues[0].mods, ["m"]);
    assert_eq!(
        issues[0].kind,
        crate::issue::IssueKind::Check {
            id: "checked.vowels".to_owned(),
            list: Some("checked.letters".to_owned()),
        }
    );
    // it's shown with the list it's about, and goes when it's dealt with
    let problems = |pw: &Patchwork| -> Vec<String> {
        pw.list(&profile, "checked.letters")
            .unwrap()
            .problems
            .into_iter()
            .map(|p| p.message)
            .collect()
    };
    assert_eq!(problems(&pw), ["a is a vowel"]);
    assert!(
        pw.list(&profile, "lists.letters")
            .unwrap()
            .problems
            .is_empty()
    );
    pw.set_list_enabled(&profile, "checked.letters", "a", false)
        .unwrap();
    assert!(problems(&pw).is_empty());
    assert!(pw.issues(&profile).unwrap().is_empty());
}

#[tokio::test]
async fn checks_can_be_turned_off_by_name() {
    let tmp = tempfile::tempdir().unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .extension(Lists)
        .extension(Checked)
        .open()
        .unwrap();
    pw.add_game(checked_game(&["vowels"])).unwrap();
    let game = tmp.path().join("game");
    fs::create_dir_all(&game).unwrap();
    pw.set_game_path("my-game", &game).unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    assert!(pw.plan_deploy(&profile).await.unwrap().warnings.is_empty());
    assert!(pw.issues(&profile).unwrap().is_empty());
}

/// Warns about each mod it finds in the files to install.
struct Installed;

impl crate::check::Check for Installed {
    fn check(
        &self,
        _: &crate::check::CheckContext<'_>,
        mods: &[InstalledMod],
    ) -> Vec<crate::check::Problem> {
        mods.iter()
            .map(|m| crate::check::Problem::warning(format!("{} is here", m.name)))
            .collect()
    }
}

struct Seen;

impl Extension for Seen {
    fn id(&self) -> &'static str {
        "seen"
    }

    fn register(&self, ext: &mut crate::ext::Registrar<'_>) {
        ext.check("installed", Installed);
    }
}

#[tokio::test]
async fn mods_are_locked_ahead_so_checks_see_them() {
    let tmp = tempfile::tempdir().unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .source(OwnFiles {
            url: None,
            link_url: None,
            downloads: Default::default(),
            expect: None,
        })
        .deployer(NoDeployer)
        .extension(Seen)
        .open()
        .unwrap();
    let mut game = new_game("my-game", "none");
    game.sources.insert("own".to_owned(), toml::Table::new());
    game.ext.insert("seen".to_owned(), toml::Table::new());
    pw.add_game(game).unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    let add = |id: &str| {
        let spec = ModSpec {
            source: "own".to_owned(),
            id: id.to_owned(),
            version: None,
        };
        pw.add_mod(&profile, spec, None, true)
    };
    add("a").await.unwrap();
    let messages = |pw: &Patchwork| -> Vec<String> {
        pw.issues(&profile)
            .unwrap()
            .into_iter()
            .map(|i| i.message)
            .collect()
    };

    // nothing for a game that isn't set up here, whose mods aren't downloaded
    assert!(pw.to_lock_ahead(&profile).unwrap().is_empty());
    let game_dir = tmp.path().join("game");
    fs::create_dir_all(&game_dir).unwrap();
    pw.set_game_path("my-game", &game_dir).unwrap();
    assert_eq!(pw.to_lock_ahead(&profile).unwrap(), ["own:a"]);

    // a mod to download from the browser leaves it for deploying to ask for
    assert!(pw.lock_ahead(&profile).await.unwrap().is_none());
    assert!(pw.load_lock(&profile).unwrap().is_none());
    let wanted = pending(pw.lock(&profile, false).await.unwrap_err());
    let file = tmp.path().join("a.txt");
    fs::write(&file, "a").unwrap();
    pw.provide(&wanted[0], &file).unwrap();
    assert!(pw.lock_ahead(&profile).await.unwrap().is_some());
    assert!(pw.to_lock_ahead(&profile).unwrap().is_empty());
    assert_eq!(messages(&pw), ["a is here"]);

    // a mod added since isn't checked until it's locked, which waits on its
    // download without holding up the rest
    add("b").await.unwrap();
    assert_eq!(pw.to_lock_ahead(&profile).unwrap(), ["own:b"]);
    assert!(pw.lock_ahead(&profile).await.unwrap().is_none());
    let wanted = pending(pw.lock(&profile, false).await.unwrap_err());
    fs::write(&file, "b").unwrap();
    pw.provide(&wanted[0], &file).unwrap();
    pw.lock_ahead(&profile).await.unwrap().unwrap();
    assert_eq!(messages(&pw), ["a is here", "b is here"]);
    assert!(pw.lock_ahead(&profile).await.unwrap().is_none());
}

/// Config files of `[section]`s and `key = value` lines, where values are
/// whole numbers or text.
struct KeyValues;

impl crate::config::ConfigFormat for KeyValues {
    fn read(
        &self,
        _: &crate::config::ConfigContext<'_>,
        file: &[u8],
    ) -> Result<crate::config::Contents> {
        use crate::options::{Field, FieldKind, Group, GroupKind, Value};
        let mut groups: Vec<Group> = Vec::new();
        for line in std::str::from_utf8(file).unwrap().lines() {
            if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                groups.push(Group {
                    id: name.to_owned(),
                    title: name.to_owned(),
                    kind: GroupKind::Fields { fields: Vec::new() },
                    defaulted: true,
                    within: Vec::new(),
                    section: None,
                });
            } else if let Some((key, value)) = line.split_once(" = ")
                && let Some(Group {
                    kind: GroupKind::Fields { fields },
                    ..
                }) = groups.last_mut()
            {
                let (kind, value) = match value.parse() {
                    Ok(n) => (
                        FieldKind::Int {
                            min: Some(0),
                            max: Some(10),
                            step: None,
                        },
                        Value::Int(n),
                    ),
                    Err(_) => (
                        FieldKind::Text { multiline: false },
                        Value::Text(value.to_owned()),
                    ),
                };
                fields.push(Field {
                    id: key.to_owned(),
                    title: key.to_owned(),
                    description: None,
                    kind,
                    value,
                    default: None,
                });
            }
        }
        Ok(crate::config::Contents {
            title: None,
            groups,
            warnings: Vec::new(),
        })
    }

    fn write(
        &self,
        _: &crate::config::ConfigContext<'_>,
        file: &[u8],
        values: &[crate::options::Answer],
    ) -> Result<Vec<u8>> {
        let mut section = String::new();
        let mut out = String::new();
        for line in std::str::from_utf8(file).unwrap().lines() {
            let mut line = line.to_owned();
            if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                section = name.to_owned();
            } else if let Some((key, _)) = line.split_once(" = ")
                && let Some(value) = values
                    .iter()
                    .filter(|a| a.group == section)
                    .find_map(|a| a.values.get(key))
            {
                line = match value {
                    crate::options::Value::Text(text) => format!("{key} = {text}"),
                    other => format!("{key} = {other}"),
                };
            }
            out.push_str(&line);
            out.push('\n');
        }
        // Settings the file hasn't got go at the end, in a section of
        // their own.
        let had = self.read(
            &crate::config::ConfigContext::new(&"x".parse().unwrap(), &toml::Table::new()),
            file,
        )?;
        for answer in values {
            let group = had.groups.iter().find(|g| g.id == answer.group);
            let missing: Vec<_> = answer
                .values
                .iter()
                .filter(|(k, _)| group.is_none_or(|g| !g.fields().iter().any(|f| f.id == **k)))
                .collect();
            if missing.is_empty() {
                continue;
            }
            out.push_str(&format!("[{}]\n", answer.group));
            for (key, value) in missing {
                match value {
                    crate::options::Value::Text(text) => out.push_str(&format!("{key} = {text}\n")),
                    other => out.push_str(&format!("{key} = {other}\n")),
                }
            }
        }
        Ok(out.into_bytes())
    }

    fn new_file(&self) -> Option<Vec<u8>> {
        Some(Vec::new())
    }
}

struct KeyValuesExtension;

impl Extension for KeyValuesExtension {
    fn id(&self) -> &'static str {
        "test"
    }

    fn register(&self, ext: &mut crate::ext::Registrar<'_>) {
        ext.config_format("kv", KeyValues);
    }
}

#[tokio::test]
async fn games_set_settings_in_config_files_even_before_theyre_made() {
    use crate::deploy::Dest;
    use crate::options::{Answer, Value};

    let tmp = tempfile::tempdir().unwrap();
    let packed = tmp.path().join("mods/Fast");
    fs::create_dir_all(packed.join("Plugins")).unwrap();
    fs::write(packed.join("Plugins/fast.dll"), "dll").unwrap();
    let pw = Patchwork::builder(Paths::rooted(&tmp.path().join("pw")))
        .source(LocalFiles)
        .deployer(AsPacked)
        .extension(KeyValuesExtension)
        .open()
        .unwrap();
    let mut def = new_game("my-game", "as-packed");
    def.config = vec![
        toml::from_str(
            r#"files = "UserData/loader.cfg"
format = "test.kv"
set.loader = { yeet = "no", level = 2 }"#,
        )
        .unwrap(),
    ];
    pw.add_game(def).unwrap();
    let game = tmp.path().join("game");
    fs::create_dir_all(&game).unwrap();
    pw.set_game_path("my-game", &game).unwrap();
    let game = game.canonicalize().unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    pw.add_mod(&profile, local_spec(&packed), None, true)
        .await
        .unwrap();
    pw.lock(&profile, false).await.unwrap();
    let file = game.join("UserData/loader.cfg");

    // the game hasn't made it yet, so it's started with what's set
    let plan = pw.plan_deploy(&profile).await.unwrap();
    assert!(plan.warnings.is_empty(), "{:?}", plan.warnings);
    pw.apply(&plan).unwrap();
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        "[loader]\nlevel = 2\nyeet = no\n"
    );

    // the game fills in the rest, which deploying again keeps, along with
    // what the profile changes
    fs::write(&file, "[loader]\nyeet = no\nlevel = 2\nlogs = 1\n").unwrap();
    let path: Dest = "UserData/loader.cfg".parse().unwrap();
    let logs = vec![Answer::values(
        "loader",
        BTreeMap::from([("logs".to_owned(), Value::Int(4))]),
    )];
    pw.set_config(&profile, &path, Some(&logs), None).unwrap();
    let plan = pw.plan_deploy(&profile).await.unwrap();
    assert!(plan.warnings.is_empty(), "{:?}", plan.warnings);
    pw.apply(&plan).unwrap();
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        "[loader]\nyeet = no\nlevel = 2\nlogs = 4\n"
    );

    // the profile's own changes win over the game's
    let level = vec![Answer::values(
        "loader",
        BTreeMap::from([("level".to_owned(), Value::Int(7))]),
    )];
    pw.set_config(&profile, &path, Some(&level), None).unwrap();
    let plan = pw.plan_deploy(&profile).await.unwrap();
    pw.apply(&plan).unwrap();
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        "[loader]\nyeet = no\nlevel = 7\nlogs = 4\n"
    );

    // undeploying takes away the file patchwork started
    let target = pw
        .deploy_target(&pw.load_profile(&profile).unwrap())
        .unwrap();
    pw.apply(&pw.plan_undeploy(&target).unwrap()).unwrap();
    assert!(!file.exists());

    // one the game made is changed, and put back as it was after
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, "[loader]\nyeet = yes\nlevel = 1\n").unwrap();
    pw.set_config(&profile, &path, None, None).unwrap();
    let plan = pw.plan_deploy(&profile).await.unwrap();
    assert!(plan.warnings.is_empty(), "{:?}", plan.warnings);
    pw.apply(&plan).unwrap();
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        "[loader]\nyeet = no\nlevel = 2\n"
    );
    pw.apply(&pw.plan_undeploy(&target).unwrap()).unwrap();
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        "[loader]\nyeet = yes\nlevel = 1\n"
    );
}

#[tokio::test]
async fn setting_config_needs_one_file() {
    let err = toml::from_str::<crate::config::ConfigDef>(
        "files = \"UserData/*.cfg\"\nformat = \"test.kv\"\nset.a = { b = 1 }",
    )
    .unwrap_err();
    assert!(
        err.to_string().contains("one file with no wildcards"),
        "{err}"
    );
}

#[tokio::test]
async fn what_mods_first_wrote_stands_in_for_their_defaults() {
    use crate::deploy::Dest;
    use crate::options::{Answer, Value};

    let tmp = tempfile::tempdir().unwrap();
    let packed = tmp.path().join("mods/Fast");
    fs::create_dir_all(packed.join("config")).unwrap();
    fs::write(packed.join("config/fast.cfg"), "[speed]\nlevel = 1\n").unwrap();
    let pw = Patchwork::builder(Paths::rooted(&tmp.path().join("pw")))
        .source(LocalFiles)
        .deployer(AsPacked)
        .extension(KeyValuesExtension)
        .open()
        .unwrap();
    let mut def = new_game("my-game", "as-packed");
    def.config = vec![
        toml::from_str(
            r#"files = "config/**/*.cfg"
format = "test.kv""#,
        )
        .unwrap(),
    ];
    pw.add_game(def).unwrap();
    let game = tmp.path().join("game");
    fs::create_dir_all(game.join("config")).unwrap();
    fs::write(game.join("config/game.cfg"), "[video]\nfov = 5\n").unwrap();
    fs::write(
        game.join("config/pack.cfg"),
        "[video]\nfov = 3\nshadows = 2\n",
    )
    .unwrap();
    pw.set_game_path("my-game", &game).unwrap();
    let game = game.canonicalize().unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    pw.add_mod(&profile, local_spec(&packed), None, true)
        .await
        .unwrap();
    pw.lock(&profile, false).await.unwrap();
    // a pack's starting files set the pack's fov
    let start = tmp.path().join("start");
    fs::create_dir_all(start.join("config")).unwrap();
    fs::write(start.join("config/pack.cfg"), "[video]\nfov = 3\n").unwrap();
    let hash = pw.store.ingest_path(&start, ArtifactFormat::Dir).unwrap();
    pw.set_starting_files(&profile, Some(hash)).unwrap();

    let fast: Dest = "config/fast.cfg".parse().unwrap();
    let own: Dest = "config/game.cfg".parse().unwrap();
    let pack: Dest = "config/pack.cfg".parse().unwrap();
    let default_of = |path: &Dest, group: &str, field: &str| {
        let view = pw.config_form(&profile, path, None).unwrap();
        let first = view
            .first_seen
            .get(group)
            .and_then(|g| g.get(field))
            .cloned();
        let found = view.form.pages[0]
            .groups
            .iter()
            .filter(|g| g.id == group)
            .flat_map(|g| g.fields())
            .find(|f| f.id == field)
            .unwrap()
            .default
            .clone();
        assert_eq!(found, first, "{path} {group}.{field}");
        found
    };

    // a mod's own copy says what it first wrote
    assert_eq!(default_of(&fast, "speed", "level"), Some(Value::Int(1)));
    // and the game's files what they had when first seen
    assert_eq!(default_of(&own, "video", "fov"), Some(Value::Int(5)));
    // but not what the pack's starting files set
    assert_eq!(default_of(&pack, "video", "fov"), None);
    assert_eq!(default_of(&pack, "video", "shadows"), Some(Value::Int(2)));

    // the game changing it doesn't change what was first seen, but what
    // it adds is seen when it's new
    fs::write(
        game.join("config/game.cfg"),
        "[video]\nfov = 7\nvsync = 1\n",
    )
    .unwrap();
    pw.note_config_defaults(&profile).unwrap();
    assert_eq!(default_of(&own, "video", "fov"), Some(Value::Int(5)));
    assert_eq!(default_of(&own, "video", "vsync"), Some(Value::Int(1)));

    // what patchwork deploys into it isn't seen as the mod's: it goes by
    // the file as it was before
    let fov = vec![Answer::values(
        "video",
        BTreeMap::from([("fov".to_owned(), Value::Int(9))]),
    )];
    pw.set_config(&profile, &own, Some(&fov), None).unwrap();
    let plan = pw.plan_deploy(&profile).await.unwrap();
    pw.apply(&plan).unwrap();
    fs::remove_dir_all(pw.paths.first_seen()).unwrap();
    assert_eq!(default_of(&own, "video", "fov"), Some(Value::Int(7)));
}

#[tokio::test]
async fn config_files_change_settings_and_keep_what_the_game_changes() {
    use crate::deploy::Dest;
    use crate::options::{Answer, Value};

    let tmp = tempfile::tempdir().unwrap();
    let packed = tmp.path().join("mods/Fast");
    fs::create_dir_all(packed.join("config")).unwrap();
    fs::write(
        packed.join("config/fast.cfg"),
        "[speed]\nlevel = 1\nname = quick\n",
    )
    .unwrap();
    let pw = Patchwork::builder(Paths::rooted(&tmp.path().join("pw")))
        .source(LocalFiles)
        .deployer(AsPacked)
        .extension(KeyValuesExtension)
        .open()
        .unwrap();
    let mut def = new_game("my-game", "as-packed");
    def.config = vec![
        toml::from_str(
            r#"files = "config/**/*.cfg"
format = "test.kv""#,
        )
        .unwrap(),
    ];
    pw.add_game(def).unwrap();
    let game = tmp.path().join("game");
    fs::create_dir_all(game.join("config")).unwrap();
    // one the game made itself
    fs::write(game.join("config/game.cfg"), "[video]\nfov = 5\n").unwrap();
    fs::write(game.join("config/notes.txt"), "not config").unwrap();
    pw.set_game_path("my-game", &game).unwrap();
    let game = game.canonicalize().unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    pw.add_mod(&profile, local_spec(&packed), None, true)
        .await
        .unwrap();
    let fast: Dest = "config/fast.cfg".parse().unwrap();
    let own: Dest = "config/game.cfg".parse().unwrap();

    // only locked mods' files are known
    assert_eq!(pw.config_files(&profile).unwrap().len(), 1);
    pw.lock(&profile, false).await.unwrap();
    let files = pw.config_files(&profile).unwrap();
    let listed: Vec<_> = files
        .iter()
        .map(|f| (f.path.to_string(), f.from.clone(), f.edited))
        .collect();
    assert_eq!(
        listed,
        [
            ("config/fast.cfg".to_owned(), Some("Fast".to_owned()), false),
            ("config/game.cfg".to_owned(), None, false),
        ]
    );

    let view = pw.config_form(&profile, &fast, None).unwrap();
    assert!(!view.saved);
    let fields = view.form.pages[0].groups[0].fields();
    assert_eq!(fields[0].value, Value::Int(1));

    // only what's different from the file is kept, and values are checked
    let set = |level: i64| {
        vec![Answer::values(
            "speed",
            BTreeMap::from([
                ("level".to_owned(), Value::Int(level)),
                ("name".to_owned(), Value::Text("quick".to_owned())),
            ]),
        )]
    };
    assert!(
        pw.set_config(&profile, &fast, Some(&set(11)), None)
            .is_err()
    );
    pw.set_config(&profile, &fast, Some(&set(5)), None).unwrap();
    let saved = &pw.load_profile(&profile).unwrap().config;
    assert_eq!(saved.len(), 1);
    assert_eq!(
        saved[&fast]["speed"],
        BTreeMap::from([("level".to_owned(), Value::Int(5))])
    );
    let view = pw.config_form(&profile, &fast, None).unwrap();
    assert!(view.saved);
    assert_eq!(
        view.form.pages[0].groups[0].fields()[0].value,
        Value::Int(5)
    );
    // answers being changed are shown, with what's wrong with them
    let view = pw.config_form(&profile, &fast, Some(&set(12))).unwrap();
    assert_eq!(
        view.form.pages[0].groups[0].fields()[0].value,
        Value::Int(1)
    );
    assert!(!view.form.warnings.is_empty());

    let fov = |n: i64| {
        vec![Answer::values(
            "video",
            BTreeMap::from([("fov".to_owned(), Value::Int(n))]),
        )]
    };
    pw.set_config(&profile, &own, Some(&fov(9)), None).unwrap();
    // spelled another way, it's the same file
    let shouting: Dest = "CONFIG/GAME.CFG".parse().unwrap();
    pw.set_config(&profile, &shouting, Some(&fov(8)), None)
        .unwrap();
    assert_eq!(pw.load_profile(&profile).unwrap().config.len(), 2);

    let plan = pw.plan_deploy(&profile).await.unwrap();
    assert!(plan.warnings.is_empty(), "{:?}", plan.warnings);
    pw.apply(&plan).unwrap();
    assert_eq!(pw.deploy_status(&profile).unwrap(), DeployStatus::Deployed);
    assert_eq!(
        fs::read_to_string(game.join("config/fast.cfg")).unwrap(),
        "[speed]\nlevel = 5\nname = quick\n"
    );
    assert_eq!(
        fs::read_to_string(game.join("config/game.cfg")).unwrap(),
        "[video]\nfov = 8\n"
    );

    // the game changes them, which isn't a stale deploy; deploying again
    // keeps what it changed, and doesn't write into the store's copy;
    // settings it added aren't kept, since they can't be put back
    fs::write(
        game.join("config/fast.cfg"),
        "[speed]\nlevel = 7\nname = quick\n",
    )
    .unwrap();
    fs::write(game.join("config/game.cfg"), "[video]\nfov = 8\nnew = 3\n").unwrap();
    assert_eq!(
        fs::read_to_string(packed.join("config/fast.cfg")).unwrap(),
        "[speed]\nlevel = 1\nname = quick\n"
    );
    assert_eq!(pw.deploy_status(&profile).unwrap(), DeployStatus::Deployed);
    let view = pw.config_form(&profile, &fast, None).unwrap();
    assert_eq!(
        view.form.pages[0].groups[0].fields()[0].value,
        Value::Int(7)
    );
    let saved = pw.load_profile(&profile).unwrap().config;
    assert!(!saved[&own]["video"].contains_key("new"), "{saved:?}");
    let plan = pw.plan_deploy(&profile).await.unwrap();
    assert!(plan.warnings.is_empty(), "{:?}", plan.warnings);
    pw.apply(&plan).unwrap();
    assert_eq!(
        fs::read_to_string(game.join("config/fast.cfg")).unwrap(),
        "[speed]\nlevel = 7\nname = quick\n"
    );

    // forgetting a file's settings puts the file back as it was, and
    // what the game had changed in it isn't read back again
    fs::write(game.join("config/game.cfg"), "[video]\nfov = 2\n").unwrap();
    pw.set_config(&profile, &own, None, None).unwrap();
    assert_eq!(pw.load_profile(&profile).unwrap().config.len(), 1);
    pw.apply(&pw.plan_deploy(&profile).await.unwrap()).unwrap();
    assert_eq!(
        fs::read_to_string(game.join("config/game.cfg")).unwrap(),
        "[video]\nfov = 5\n"
    );
    assert_eq!(pw.load_profile(&profile).unwrap().config.len(), 1);

    // undeploying keeps what the game changed, and removes the mod's copy
    fs::write(
        game.join("config/fast.cfg"),
        "[speed]\nlevel = 2\nname = quick\n",
    )
    .unwrap();
    let target = pw
        .deploy_target(&pw.load_profile(&profile).unwrap())
        .unwrap();
    pw.apply(&pw.plan_undeploy(&target).unwrap()).unwrap();
    assert!(!game.join("config/fast.cfg").exists());
    let saved = pw.load_profile(&profile).unwrap().config;
    assert_eq!(saved[&fast]["speed"]["level"], Value::Int(2));
}

/// Like [`Versioned`], but `app` needs `lib` (2.0 or newer), which needs
/// `base`.
struct WithDependencies(std::sync::Arc<Versioned>);

#[async_trait::async_trait]
impl Source for WithDependencies {
    fn id(&self) -> &str {
        "deps"
    }

    async fn resolve(
        &self,
        ctx: &SourceContext<'_>,
        id: &str,
        requested: Option<&str>,
    ) -> Result<crate::source::ResolvedMod> {
        let mut resolved = self.0.resolve(ctx, id, requested).await?;
        let dependency = |id: &str, req| crate::source::Dependency {
            source: "deps".to_owned(),
            id: id.to_owned(),
            req,
        };
        resolved.dependencies = match id {
            "app" => vec![dependency(
                "lib",
                crate::source::VersionReq::AtLeast("2.0".to_owned()),
            )],
            "lib" => vec![dependency("base", crate::source::VersionReq::Any)],
            _ => Vec::new(),
        };
        Ok(resolved)
    }
}

/// Names `app`'s dependency `lib/main` (and offers `extra/main`), but
/// locks each by its id alone, as GameBanana can when its catalog and its
/// site count a mod's files differently.
struct Aliased(std::sync::Arc<Versioned>);

#[async_trait::async_trait]
impl Source for Aliased {
    fn id(&self) -> &str {
        "aliased"
    }

    async fn resolve(
        &self,
        ctx: &SourceContext<'_>,
        id: &str,
        requested: Option<&str>,
    ) -> Result<crate::source::ResolvedMod> {
        let id = id.split_once('/').map_or(id, |(id, _)| id);
        let mut resolved = self.0.resolve(ctx, id, requested).await?;
        if id == "app" {
            resolved.dependencies = vec![crate::source::Dependency {
                source: "aliased".to_owned(),
                id: "lib/main".to_owned(),
                req: crate::source::VersionReq::AtLeast("1.0".to_owned()),
            }];
            resolved.soft_dependencies = ["lib", "extra"]
                .into_iter()
                .map(|id| crate::source::SoftDependency {
                    key: Some(format!("aliased:{id}/main")),
                    name: Some(id.to_owned()),
                    need: crate::source::Need::Optional,
                    notes: None,
                    note: None,
                    url: None,
                })
                .collect();
        }
        Ok(resolved)
    }
}

#[tokio::test]
async fn dependencies_locked_under_another_key_are_deployed_and_synced() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("mods");
    fs::create_dir_all(&dir).unwrap();
    let source = std::sync::Arc::new(Versioned {
        dir,
        version: std::sync::Mutex::new("1.0".to_owned()),
    });
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .source(Aliased(source))
        .deployer(NoDeployer)
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "none")).unwrap();
    set_up_game(&pw, tmp.path());
    let profile = pw.create_profile("my-game", "default").unwrap();
    let spec = |id: &str| ModSpec {
        source: "aliased".to_owned(),
        id: id.to_owned(),
        version: None,
    };
    pw.add_mod(&profile, spec("app"), None, true).await.unwrap();

    let lock = pw.lock(&profile, false).await.unwrap();
    let keys: Vec<String> = lock.mods.iter().map(LockedMod::key).collect();
    assert_eq!(keys, ["aliased:app", "aliased:lib"]);
    let app = &lock.mods[0];
    assert_eq!(app.dependencies, ["aliased:lib"]);
    assert_eq!(
        app.requires.keys().collect::<Vec<_>>(),
        ["aliased:lib"],
        "so its requirement is checked against what was locked"
    );
    let soft: Vec<_> = app
        .soft_dependencies
        .iter()
        .map(|s| s.key.as_deref().unwrap())
        .collect();
    // only what was locked is renamed
    assert_eq!(soft, ["aliased:lib", "aliased:extra/main"]);

    // both are deployed, and deploying leaves it deployed
    let plan = pw.plan_deploy(&profile).await.unwrap();
    pw.apply(&plan).unwrap();
    assert_eq!(pw.deploy_status(&profile).unwrap(), DeployStatus::Deployed);
    let loaded = pw.load_profile(&profile).unwrap();
    assert_eq!(deploy_order(&loaded, &lock).len(), 2);
    assert!(!pw.has_changes(&profile).unwrap());

    // and syncing it keeps the dependency
    let entries = crate::sync::to_entries(&loaded, Some(&lock));
    let synced = crate::sync::from_entries(&entries).unwrap();
    assert_eq!(synced.lock.unwrap().mods.len(), 2);

    // added by its own key too, it's still only locked once
    pw.add_mod(&profile, spec("lib"), None, true).await.unwrap();
    let lock = pw.lock(&profile, true).await.unwrap();
    let keys: Vec<String> = lock.mods.iter().map(LockedMod::key).collect();
    assert_eq!(keys, ["aliased:app", "aliased:lib"]);
}

#[tokio::test]
async fn replaced_dependencies_give_way_to_the_mod_replacing_them() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("mods");
    fs::create_dir_all(&dir).unwrap();
    let source = std::sync::Arc::new(Versioned {
        dir,
        version: std::sync::Mutex::new("1.0".to_owned()),
    });
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .source(WithDependencies(source.clone()))
        .deployer(NoDeployer)
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "none")).unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    for id in ["app", "fork"] {
        let spec = ModSpec {
            source: "deps".to_owned(),
            id: id.to_owned(),
            version: None,
        };
        pw.add_mod(&profile, spec, None, true).await.unwrap();
    }
    let keys = |lock: &Lockfile| {
        let mut keys: Vec<String> = lock.mods.iter().map(LockedMod::key).collect();
        keys.sort();
        keys
    };
    let app = |lock: &Lockfile| lock.mods.iter().find(|m| m.id == "app").unwrap().clone();

    let lock = pw.lock(&profile, false).await.unwrap();
    assert_eq!(
        keys(&lock),
        ["deps:app", "deps:base", "deps:fork", "deps:lib"]
    );
    let loaded = pw.load_profile(&profile).unwrap();
    let unmet = pw.unmet_requirements(&loaded, &lock);
    assert_eq!(unmet.len(), 1, "lib 1.0 is too old");
    let issue = Issue::from(unmet[0].clone());
    let Some(Fix::AcceptRequirement {
        key,
        dependency_key,
        req,
        ..
    }) = issue.fix
    else {
        panic!("no fix to accept it: {:?}", issue.fix);
    };
    assert_eq!(
        (key.as_str(), dependency_key.as_str()),
        ("deps:app", "deps:lib")
    );

    // the user says lib 1.0 will do, which only quiets that requirement
    pw.set_accepted(&profile, &key, &dependency_key, Some(req.clone()))
        .unwrap();
    let loaded = pw.load_profile(&profile).unwrap();
    assert!(pw.unmet_requirements(&loaded, &lock).is_empty());
    let mut other = loaded.clone();
    other.accepts.get_mut("deps:app").unwrap().insert(
        "deps:lib".to_owned(),
        crate::source::VersionReq::AtLeast("3.0".to_owned()),
    );
    assert_eq!(
        pw.unmet_requirements(&other, &lock).len(),
        1,
        "it needs more now"
    );
    pw.set_accepted(&profile, &key, &dependency_key, None)
        .unwrap();
    let loaded = pw.load_profile(&profile).unwrap();
    assert!(loaded.accepts.is_empty());
    assert_eq!(pw.unmet_requirements(&loaded, &lock).len(), 1);

    // a profile mod, itself, or a name nothing's locked as can't be replaced
    for bad in ["app", "fork", "nothing"] {
        let err = pw
            .set_replaces(&profile, "fork", &[bad.to_owned()])
            .unwrap_err();
        assert!(matches!(err, Error::Invalid(_)), "{bad}: {err}");
    }

    // by the name it's locked as; a newer app is out by now, but only the
    // replacement changed, so it stays where it was
    *source.version.lock().unwrap() = "2.0".to_owned();
    pw.set_replaces(&profile, "fork", &["lib".to_owned()])
        .unwrap();
    let lock = pw.lock(&profile, false).await.unwrap();
    assert_eq!(keys(&lock), ["deps:app", "deps:fork"]);
    let locked = app(&lock);
    assert_eq!(locked.version.as_deref(), Some("1.0"));
    assert_eq!(locked.dependencies, ["deps:fork"]);
    assert_eq!(
        locked.replaced,
        BTreeMap::from([("deps:lib".to_owned(), "deps:fork".to_owned())])
    );
    assert!(
        pw.unmet_requirements(&pw.load_profile(&profile).unwrap(), &lock)
            .is_empty()
    );
    let order: Vec<String> = deploy_order(&pw.load_profile(&profile).unwrap(), &lock)
        .iter()
        .map(|m| m.key())
        .collect();
    assert_eq!(order, ["deps:fork", "deps:app"]);
    let info = lock.dependency_info(&pw.load_profile(&profile).unwrap());
    let about = |key: &str| info.iter().find(|i| i.key == key).unwrap();
    assert!(about("deps:fork").in_profile);
    assert_eq!(about("deps:fork").needed_by, ["app"]);
    assert_eq!(about("deps:lib").replaced_by.as_deref(), Some("fork"));
    assert_eq!(about("deps:lib").needed_by, ["app"]);
    assert!(!about("deps:lib").in_profile);
    assert!(about("deps:app").needed_by.is_empty());
    assert!(info.iter().all(|i| i.in_use));

    // with what needs them turned off, the dependencies aren't in use
    pw.set_enabled(&profile, "app", false).unwrap();
    let info = lock.dependency_info(&pw.load_profile(&profile).unwrap());
    let about = |key: &str| info.iter().find(|i| i.key == key).unwrap();
    assert!(!about("deps:app").in_use);
    assert!(!about("deps:lib").in_use);
    assert!(
        about("deps:fork").in_use,
        "fork is a profile mod of its own"
    );
    pw.set_enabled(&profile, "app", true).unwrap();

    pw.set_replaces(&profile, "fork", &[]).unwrap();
    let lock = pw.lock(&profile, false).await.unwrap();
    assert_eq!(
        keys(&lock),
        ["deps:app", "deps:base", "deps:fork", "deps:lib"]
    );
    assert_eq!(app(&lock).dependencies, ["deps:lib"]);
    assert!(app(&lock).replaced.is_empty());
}

/// Resolves every mod to the same download, listing an unsure soft
/// dependency, an optional one, one on another site and one that's only a
/// link to one of its own mods (`https://soft.example/<id>`).
/// The one on another site has a note for [`Patchwork::soft_dependencies`]
/// to word.
struct WithSoft(String);

/// [`WithSoft`]'s messages.
static SOFT_MESSAGES: crate::i18n::Catalog = &[(
    crate::i18n::DEFAULT,
    "soft-elsewhere = Get it from { $site }.",
)];

#[async_trait::async_trait]
impl Source for WithSoft {
    fn id(&self) -> &str {
        "soft"
    }

    fn messages(&self) -> Option<crate::i18n::Catalog> {
        Some(SOFT_MESSAGES)
    }

    async fn resolve(
        &self,
        _: &SourceContext<'_>,
        id: &str,
        _: Option<&str>,
    ) -> Result<crate::source::ResolvedMod> {
        let soft = |key: Option<&str>, name: &str, need, url: Option<&str>| SoftDependency {
            key: key.map(str::to_owned),
            name: Some(name.to_owned()),
            need,
            notes: None,
            note: None,
            url: url.map(str::to_owned),
        };
        Ok(crate::source::ResolvedMod {
            size: None,
            id: id.to_owned(),
            name: id.to_owned(),
            version: Some("1.0".to_owned()),
            artifact: ArtifactLocation::Url {
                url: self.0.clone(),
            },
            format: ArtifactFormat::File,
            dependencies: Vec::new(),
            soft_dependencies: vec![
                soft(Some("soft:lib"), "Lib", Need::Unknown, None),
                soft(Some("soft:extra"), "Extra", Need::Optional, None),
                SoftDependency {
                    note: Some(
                        crate::i18n::Message::new("soft-elsewhere").arg("site", "example.com"),
                    ),
                    ..soft(
                        None,
                        "Elsewhere",
                        Need::Unknown,
                        Some("https://example.com"),
                    )
                },
                soft(
                    None,
                    "Linked",
                    Need::Unknown,
                    Some("https://soft.example/linked"),
                ),
            ],
            incompatible: Vec::new(),
            game_versions: None,
            env: Default::default(),
            kind: None,
        })
    }

    fn parse_url(&self, _: &SourceContext<'_>, url: &str) -> Result<Option<ModSpec>> {
        Ok(url.strip_prefix("https://soft.example/").map(|id| ModSpec {
            source: "soft".to_owned(),
            id: id.to_owned(),
            version: None,
        }))
    }
}

/// A mod, and what it was said to maybe need.
type MaybeNeeded = (String, Vec<String>);

/// Keeps what mods are said to maybe need.
#[derive(Clone, Default)]
struct Notices(Arc<std::sync::Mutex<Vec<MaybeNeeded>>>);

impl crate::event::Reporter for Notices {
    fn report(&self, event: Event) {
        if let Event::MaybeNeeded { name, missing, .. } = event {
            self.0.lock().unwrap().push((name, missing));
        }
    }
}

#[tokio::test]
async fn soft_dependencies_are_shown_not_installed() {
    let tmp = tempfile::tempdir().unwrap();
    let notices = Notices::default();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .source(WithSoft(serve_once("200 OK", b"mod bytes")))
        .deployer(NoDeployer)
        .reporter(notices.clone())
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "none")).unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    let spec = ModSpec {
        source: "soft".to_owned(),
        id: "app".to_owned(),
        version: None,
    };
    pw.add_mod(&profile, spec, None, true).await.unwrap();

    let lock = pw.lock(&profile, false).await.unwrap();
    assert_eq!(lock.mods.len(), 1, "soft dependencies aren't locked");
    let said = notices.0.lock().unwrap().clone();
    assert_eq!(said.len(), 1, "{said:?}");
    // optional ones (Extra) aren't mentioned
    assert_eq!(said[0].1, ["Lib", "Elsewhere", "Linked"], "{said:?}");

    // only the first time it's locked
    pw.lock(&profile, false).await.unwrap();
    assert_eq!(notices.0.lock().unwrap().len(), 1);

    pw.set_ignored(&profile, "app", "soft:lib", true).unwrap();
    let loaded = pw.load_profile(&profile).unwrap();
    assert_eq!(loaded.mods[0].ignores, ["soft:lib"]);
    let soft = lock.soft_dependencies(&loaded, "soft:app", &Default::default());
    let missing: Vec<&str> = soft
        .iter()
        .filter(|d| d.missing())
        .map(|d| d.ident.as_str())
        .collect();
    // a link to a source's mod gets that mod's key
    assert_eq!(
        missing,
        ["soft:extra", "https://example.com", "soft:linked"]
    );
    // the source's note is worded as it's read
    let notes = |soft: &[crate::lock::SoftDependencyInfo]| {
        soft.iter()
            .map(|d| d.dependency.notes.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(notes(&soft), [None, None, None, None]);
    let worded = pw.soft_dependencies(&lock, &loaded, "soft:app", &Default::default());
    assert_eq!(
        notes(&worded),
        [
            None,
            None,
            Some("Get it from example.com.".to_owned()),
            None
        ]
    );

    pw.set_ignored(&profile, "app", "soft:lib", false).unwrap();
    assert!(
        pw.load_profile(&profile).unwrap().mods[0]
            .ignores
            .is_empty()
    );
}

#[test]
fn game_edits_go_in_the_users_file_over_the_definition() {
    let tmp = tempfile::tempdir().unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .deployer(NoDeployer)
        .deployer(FakeRules)
        .open()
        .unwrap();
    let game = "lethal-company";
    let before = pw.registry().game(game).unwrap().clone();
    let text = |s: &str| Some(FieldValue::Text(s.to_owned()));

    let fields = pw.game_fields(game).unwrap();
    let name = fields.iter().find(|f| f.id == "name").unwrap();
    assert_eq!(name.source, text(&before.value.name));
    assert_eq!(name.edited, None);

    pw.set_game_edits(
        game,
        BTreeMap::from([
            ("name".to_owned(), text("LC")),
            ("color".to_owned(), text("#ff0000")),
        ]),
    )
    .unwrap();
    let after = pw.registry().game(game).unwrap().clone();
    assert_eq!(after.value.name, "LC");
    assert_eq!(after.value.accent.unwrap().as_str(), "#ff0000");
    assert_eq!(after.overlays, [crate::registry::Origin::User]);
    // only how it's shown changed, so nothing needs deploying again
    assert_eq!(after.hash, before.hash);
    let fields = pw.game_fields(game).unwrap();
    let name = fields.iter().find(|f| f.id == "name").unwrap();
    assert_eq!(name.source, text(&before.value.name));
    assert_eq!(name.edited, text("LC"));

    // a bad value saves nothing
    let bad = pw.set_game_edits(
        game,
        BTreeMap::from([("name".to_owned(), None), ("color".to_owned(), text("red"))]),
    );
    assert!(bad.is_err());
    assert_eq!(pw.registry().game(game).unwrap().value.name, "LC");
    assert!(
        pw.set_game_edits(game, BTreeMap::from([("nope".to_owned(), None)]))
            .is_err()
    );

    // put back, the file goes
    pw.set_game_edits(
        game,
        BTreeMap::from([("name".to_owned(), None), ("color".to_owned(), None)]),
    )
    .unwrap();
    let file = pw
        .paths()
        .user_registry()
        .join(format!("games/{game}.toml"));
    assert!(!file.exists());
    let reverted = pw.registry().game(game).unwrap().clone();
    assert_eq!(reverted.value.name, before.value.name);
    assert!(reverted.overlays.is_empty());
}

#[test]
fn added_games_keep_their_name() {
    let tmp = tempfile::tempdir().unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .deployer(NoDeployer)
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "none")).unwrap();

    let fields = pw.game_fields("my-game").unwrap();
    assert!(fields.iter().all(|f| f.source.is_none()));
    let err = pw
        .set_game_edits("my-game", BTreeMap::from([("name".to_owned(), None)]))
        .unwrap_err();
    assert!(err.to_string().contains("name"), "{err}");

    pw.set_game_edits(
        "my-game",
        BTreeMap::from([("name".to_owned(), Some(FieldValue::Text("Renamed".into())))]),
    )
    .unwrap();
    let entry = pw.registry().game("my-game").unwrap().clone();
    assert_eq!(entry.value.name, "Renamed");
    // still the whole definition
    assert_eq!(entry.value.deployer.kind, "none");
}

/// Puts Steam app `app` in the library at `library`, as Steam would.
fn steam_install(library: &Path, app: u32, dir: &str) -> PathBuf {
    let steamapps = library.join("steamapps");
    let path = steamapps.join("common").join(dir);
    fs::create_dir_all(&path).unwrap();
    fs::write(
        steamapps.join(format!("appmanifest_{app}.acf")),
        format!("\"AppState\"\n{{\n\t\"appid\"\t\t\"{app}\"\n\t\"installdir\"\t\t\"{dir}\"\n}}\n"),
    )
    .unwrap();
    path.canonicalize().unwrap()
}

#[test]
fn detecting_games_sets_up_found_ones_and_moves_gone_ones() {
    let tmp = tempfile::tempdir().unwrap();
    let pw = Patchwork::builder(Paths::rooted(&tmp.path().join("pw")))
        .deployer(NoDeployer)
        .open()
        .unwrap();
    let steam = tmp.path().join("steam");
    let other = tmp.path().join("other");
    for (id, app) in [
        ("new", 1),
        ("kept", 2),
        ("moved", 3),
        ("gone", 4),
        ("twice", 5),
    ] {
        let mut def = new_game(id, "none");
        def.detect.steam = vec![app];
        pw.add_game(def).unwrap();
    }
    let new = steam_install(&steam, 1, "New");
    // set up somewhere of the user's own, which is left alone
    steam_install(&steam, 2, "Kept");
    let kept = tmp.path().join("my games/Kept");
    fs::create_dir_all(&kept).unwrap();
    pw.set_game_path("kept", &kept).unwrap();
    // set up, then its folder went and it turned up in another library
    let old = tmp.path().join("old/Moved");
    fs::create_dir_all(&old).unwrap();
    pw.set_game_path("moved", &old).unwrap();
    fs::remove_dir_all(&old).unwrap();
    let moved = steam_install(&steam, 3, "Moved");
    // set up, then its folder went for good
    let gone = tmp.path().join("old/Gone");
    fs::create_dir_all(&gone).unwrap();
    pw.set_game_path("gone", &gone).unwrap();
    fs::remove_dir_all(&gone).unwrap();
    steam_install(&steam, 5, "Twice");
    steam_install(&other, 5, "Twice");

    let detected = pw.detect_games(&Locator::steam([steam, other]));
    assert_eq!(detected.added, ["new"]);
    assert_eq!(detected.moved, ["moved"]);
    assert_eq!(detected.missing, ["gone"]);
    assert_eq!(detected.ambiguous, ["twice"]);
    assert!(detected.failed.is_empty(), "{:?}", detected.failed);
    let path = |id| pw.game_install(id).unwrap().map(|i| i.path);
    assert_eq!(path("new"), Some(new));
    assert_eq!(path("kept"), Some(kept.canonicalize().unwrap()));
    assert_eq!(path("moved"), Some(moved));
    assert!(path("gone").is_some());
    assert_eq!(path("twice"), None);

    // nothing more to do the second time
    let again = pw.detect_games(&Locator::default());
    assert!(again.added.is_empty() && again.moved.is_empty());
    assert_eq!(again.missing, ["gone"]);
}

#[test]
fn folders_keep_their_mods_together() {
    let tmp = tempfile::tempdir().unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .deployer(NoDeployer)
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "none")).unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    let mut loaded = pw.load_profile(&profile).unwrap();
    for name in ["a", "b", "c", "d", "e"] {
        loaded.mods.push(ProfileMod {
            kind: None,
            name: name.to_owned(),
            source: "local".to_owned(),
            id: name.to_owned(),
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
        });
    }
    pw.save_profile(&profile, &loaded).unwrap();
    let names = || -> Vec<String> {
        let loaded = pw.load_profile(&profile).unwrap();
        loaded.mods.iter().map(|m| m.name.clone()).collect()
    };

    // a new folder goes where the first of its mods is
    let qol = pw
        .add_folder(&profile, " QOL ", &["b".to_owned(), "d".to_owned()])
        .unwrap();
    assert_eq!(qol.name, "QOL");
    assert_eq!(names(), ["a", "b", "d", "c", "e"]);
    let taken = pw.add_folder(&profile, "qol", &[]).unwrap_err();
    assert!(taken.to_string().contains("already has"), "{taken}");
    assert!(pw.add_folder(&profile, "  ", &[]).is_err());

    // moved in, a mod goes to the folder's end
    pw.set_mod_folder(&profile, "e", Some("qol")).unwrap();
    assert_eq!(names(), ["a", "b", "d", "e", "c"]);
    // taken out, to just after it
    pw.set_mod_folder(&profile, "b", None).unwrap();
    assert_eq!(names(), ["a", "d", "e", "b", "c"]);
    // several at once keep their order, going in or coming out
    let many = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
    pw.set_mods_folder(&profile, &many(&["c", "a"]), Some("qol"))
        .unwrap();
    assert_eq!(names(), ["d", "e", "a", "c", "b"]);
    pw.set_mods_folder(&profile, &many(&["a", "c"]), None)
        .unwrap();
    assert_eq!(names(), ["d", "e", "a", "c", "b"]);
    let loaded = pw.load_profile(&profile).unwrap();
    assert!(loaded.find("a").unwrap().folder.is_none());
    assert!(loaded.find("c").unwrap().folder.is_none());

    // a reorder that takes a folder apart is put back together
    let order = ["d", "a", "b", "c", "e"].map(str::to_owned);
    pw.reorder_mods(&profile, &order).unwrap();
    assert_eq!(names(), ["d", "e", "a", "b", "c"]);

    pw.set_folder_enabled(&profile, "QOL", false).unwrap();
    let loaded = pw.load_profile(&profile).unwrap();
    let off: Vec<&str> = loaded
        .mods
        .iter()
        .filter(|m| !m.enabled)
        .map(|m| m.name.as_str())
        .collect();
    assert_eq!(off, ["d", "e"]);

    pw.rename_folder(&profile, &qol.id.to_string(), "Client QOL")
        .unwrap();
    // renaming to its own name, in another case, is fine
    pw.rename_folder(&profile, "client qol", "Client qol")
        .unwrap();
    pw.remove_folder(&profile, "Client qol").unwrap();
    let loaded = pw.load_profile(&profile).unwrap();
    assert!(loaded.folders.is_empty());
    assert!(loaded.mods.iter().all(|m| m.folder.is_none()));
    assert_eq!(names(), ["d", "e", "a", "b", "c"]);
    assert!(pw.remove_folder(&profile, "Client qol").is_err());
}

/// A [`Versioned`] game with two profiles, `a` with mods `a`, `b` and `c`,
/// and `b` with mod `d`.
async fn two_profiles(tmp: &Path) -> (Patchwork, ProfileRef, ProfileRef) {
    let dir = tmp.join("mods");
    fs::create_dir_all(&dir).unwrap();
    let source = std::sync::Arc::new(Versioned {
        dir,
        version: std::sync::Mutex::new("1.0".to_owned()),
    });
    let pw = Patchwork::builder(Paths::rooted(tmp))
        .source(SharedSource(source))
        .deployer(NoDeployer)
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "none")).unwrap();
    let spec = |id: &str| ModSpec {
        source: "versioned".to_owned(),
        id: id.to_owned(),
        version: None,
    };
    let a = pw.create_profile("my-game", "a").unwrap();
    for id in ["a", "b", "c"] {
        pw.add_mod(&a, spec(id), None, true).await.unwrap();
    }
    let b = pw.create_profile("my-game", "b").unwrap();
    pw.add_mod(&b, spec("d"), None, true).await.unwrap();
    (pw, a, b)
}

fn mod_names(pw: &Patchwork, profile: &ProfileRef) -> Vec<String> {
    let loaded = pw.load_profile(profile).unwrap();
    loaded.mods.iter().map(|m| m.name.clone()).collect()
}

#[tokio::test]
async fn a_shared_folder_is_one_set_for_every_profile_that_includes_it() {
    let tmp = tempfile::tempdir().unwrap();
    let (pw, a, b) = two_profiles(tmp.path()).await;
    pw.add_folder(&a, "QOL", &["b".to_owned(), "c".to_owned()])
        .unwrap();
    pw.set_enabled(&a, "b", false).unwrap();
    // saved as before there were sets until one's included
    let file = || fs::read_to_string(pw.profile_file(&a)).unwrap();
    assert!(file().contains("schema = 3"), "{}", file());

    let set = pw.share_folder(&a, "qol").unwrap();
    assert_eq!(set.name, "QOL");
    assert!(file().contains("schema = 4"), "{}", file());
    assert!(file().contains("[[include]]"), "{}", file());
    let loaded = pw.load_profile(&a).unwrap();
    assert_eq!(mod_names(&pw, &a), ["a", "b", "c"]);
    assert!(loaded.folders.is_empty());
    let b_mod = loaded.find("b").unwrap();
    assert_eq!(loaded.folder_of(b_mod).unwrap().name, "QOL");
    assert!(loaded.is_linked(b_mod));
    assert!(!b_mod.enabled, "still off in the profile that had it off");
    assert_eq!(pw.find_set("my-game", "qol").unwrap().mods.len(), 2);

    pw.include_set(&b, set.id, None, false).unwrap();
    assert_eq!(mod_names(&pw, &b), ["d", "b", "c"]);
    assert!(pw.load_profile(&b).unwrap().find("b").unwrap().enabled);
    assert_eq!(pw.profiles_including(set.id).unwrap().len(), 2);
    let mut labels: Vec<String> = pw.includers().unwrap()[&set.id]
        .iter()
        .map(|(_, label)| label.clone())
        .collect();
    labels.sort();
    assert_eq!(
        labels,
        [
            pw.load_profile(&a).unwrap().label(),
            pw.load_profile(&b).unwrap().label()
        ]
    );
    // locked with the set's mods
    let lock = pw.lock(&b, false).await.unwrap();
    let mut locked: Vec<&str> = lock.mods.iter().map(|m| m.name.as_str()).collect();
    locked.sort();
    assert_eq!(locked, ["b", "c", "d"]);

    // turning one off is only for that profile; anything else is the set's
    pw.set_enabled(&b, "c", false).unwrap();
    pw.set_priority(&b, "c", 3).unwrap();
    let in_a = pw.load_profile(&a).unwrap();
    assert!(in_a.find("c").unwrap().enabled);
    assert_eq!(in_a.find("c").unwrap().priority, 3);

    // filing a mod in the linked folder puts it in the set, for both
    pw.set_mod_folder(&b, "d", Some("QOL")).unwrap();
    assert_eq!(mod_names(&pw, &a), ["a", "b", "c", "d"]);
    assert_eq!(mod_names(&pw, &b), ["b", "c", "d"]);

    // renaming the linked folder renames the set; removing it isn't how
    pw.rename_folder(&b, "QOL", "Client QOL").unwrap();
    let in_a = pw.load_profile(&a).unwrap();
    assert_eq!(
        in_a.folder_of(in_a.find("b").unwrap()).unwrap().name,
        "Client QOL"
    );
    assert!(pw.remove_folder(&b, "Client QOL").is_err());
}

#[tokio::test]
async fn shared_folders_carry_their_mods_config_edits() {
    use crate::deploy::Dest;
    use crate::options::{Answer, Value};

    let tmp = tempfile::tempdir().unwrap();
    let packed = tmp.path().join("mods/Fast");
    fs::create_dir_all(packed.join("config")).unwrap();
    fs::write(packed.join("config/fast.cfg"), "[speed]\nlevel = 1\n").unwrap();
    let pw = Patchwork::builder(Paths::rooted(&tmp.path().join("pw")))
        .source(LocalFiles)
        .deployer(AsPacked)
        .extension(KeyValuesExtension)
        .open()
        .unwrap();
    let mut def = new_game("my-game", "as-packed");
    def.config = vec![toml::from_str("files = \"config/**/*.cfg\"\nformat = \"test.kv\"").unwrap()];
    pw.add_game(def).unwrap();
    let game = tmp.path().join("game");
    fs::create_dir_all(game.join("config")).unwrap();
    fs::write(game.join("config/game.cfg"), "[video]\nfov = 5\n").unwrap();
    pw.set_game_path("my-game", &game).unwrap();
    let game = game.canonicalize().unwrap();
    let fast: Dest = "config/fast.cfg".parse().unwrap();
    let own: Dest = "config/game.cfg".parse().unwrap();
    let level = |n: i64| {
        vec![Answer::values(
            "speed",
            BTreeMap::from([("level".to_owned(), Value::Int(n))]),
        )]
    };
    let fov = |n: i64| {
        vec![Answer::values(
            "video",
            BTreeMap::from([("fov".to_owned(), Value::Int(n))]),
        )]
    };
    let shown = |p: &ProfileRef| match pw.config_form(p, &fast, None).unwrap().form.pages[0].groups
        [0]
    .fields()[0]
        .value
    {
        Value::Int(n) => n,
        ref other => panic!("{other:?}"),
    };

    let a = pw.create_profile("my-game", "a").unwrap();
    pw.add_mod(&a, local_spec(&packed), None, true)
        .await
        .unwrap();
    pw.lock(&a, false).await.unwrap();
    pw.set_config(&a, &fast, Some(&level(5)), None).unwrap();
    pw.set_config(&a, &own, Some(&fov(7)), None).unwrap();
    pw.add_folder(&a, "QOL", &["Fast".to_owned()]).unwrap();

    // sharing the folder takes its mod's settings with it, not the rest
    let set = pw.share_folder(&a, "QOL").unwrap();
    assert_eq!(set.config.len(), 1, "{:?}", set.config);
    let set_file = pw.paths.sets().join(set.id.to_string()).join("set.toml");
    assert!(fs::read_to_string(set_file).unwrap().contains("schema = 2"));
    let stored = fs::read_to_string(pw.profile_file(&a)).unwrap();
    assert!(!stored.contains("speed"), "{stored}");
    assert!(stored.contains("video"), "{stored}");
    assert_eq!(shown(&a), 5);

    let b = pw.create_profile("my-game", "b").unwrap();
    pw.include_set(&b, set.id, None, false).unwrap();
    pw.lock(&b, false).await.unwrap();
    let view = pw.config_form(&b, &fast, None).unwrap();
    assert_eq!(view.save_to, SaveTo::Set(set.id));
    assert_eq!(view.shared.len(), 1);
    assert!(!view.own);
    assert_eq!(shown(&b), 5);
    let files = pw.config_files(&b).unwrap();
    assert_eq!(files.iter().find(|f| f.path == fast).unwrap().sets, ["QOL"]);

    // in the profile alone, it's only that profile's
    pw.set_config(&b, &fast, Some(&level(6)), Some(SaveTo::Profile))
        .unwrap();
    assert_eq!((shown(&a), shown(&b)), (5, 6));
    assert!(pw.config_form(&b, &fast, None).unwrap().shared[0].overridden);
    // back to the file's own value is still the profile's
    pw.set_config(&b, &fast, Some(&level(1)), Some(SaveTo::Profile))
        .unwrap();
    assert_eq!((shown(&a), shown(&b)), (5, 1));
    // forgetting it goes back to the set's
    pw.set_config(&b, &fast, None, Some(SaveTo::Profile))
        .unwrap();
    assert_eq!(shown(&b), 5);

    // by default it goes to the set, for both, and the profile's own
    // change to the file goes with it
    pw.set_config(&b, &fast, Some(&level(6)), Some(SaveTo::Profile))
        .unwrap();
    pw.set_config(&b, &fast, Some(&level(3)), None).unwrap();
    assert_eq!((shown(&a), shown(&b)), (3, 3));
    assert!(!pw.config_form(&b, &fast, None).unwrap().own);

    pw.apply(&pw.plan_deploy(&a).await.unwrap()).unwrap();
    assert_eq!(
        fs::read_to_string(game.join("config/fast.cfg")).unwrap(),
        "[speed]\nlevel = 3\n"
    );
    // settings changed in game are the profile's own
    fs::write(game.join("config/fast.cfg"), "[speed]\nlevel = 8\n").unwrap();
    assert_eq!((shown(&a), shown(&b)), (8, 3));
    assert_eq!(
        pw.load_set(set.id).unwrap().unwrap().config[&fast]["speed"]["level"],
        Value::Int(3)
    );

    // going back keeps config edits as they are: the set's aren't copied
    // into the profile, and the profile's own stay its own
    pw.set_config(&a, &fast, Some(&level(4)), None).unwrap();
    pw.revert(&a).unwrap();
    assert_eq!(shown(&a), 4);
    let stored = fs::read_to_string(pw.profile_file(&a)).unwrap();
    assert!(!stored.contains("speed"), "{stored}");
    assert!(stored.contains("video"), "{stored}");

    // with its mod off, the set's settings are no reason to warn
    pw.set_enabled(&b, "Fast", false).unwrap();
    pw.lock(&b, false).await.unwrap();
    let plan = pw.plan_deploy(&b).await.unwrap();
    assert!(plan.warnings.is_empty(), "{:?}", plan.warnings);

    // unlinked without its mods, its settings go; and with only `a` left,
    // the set's its own folder again, its settings with it
    pw.unlink_set(&b, set.id, false).unwrap();
    assert!(pw.load_profile(&b).unwrap().config.is_empty());
    let in_a = pw.load_profile(&a).unwrap();
    assert!(in_a.includes.is_empty());
    assert_eq!(in_a.config[&fast]["speed"]["level"], Value::Int(4));
    assert_eq!(in_a.config[&own]["video"]["fov"], Value::Int(7));

    // copied in, they're the profile's own, under what it has
    let folder = in_a.find_folder("QOL").unwrap().id;
    let from = FolderSource::Folder {
        profile: a.uuid,
        folder,
    };
    pw.use_folder(&b, &from, false, false).unwrap();
    assert_eq!(
        pw.load_profile(&b).unwrap().config[&fast]["speed"]["level"],
        Value::Int(4)
    );
}

#[tokio::test]
async fn synced_settings_are_the_profiles_over_each_persons_own() {
    use crate::deploy::Dest;
    use crate::options::{Answer, Value};
    use crate::synced::{Spot, SyncRule};

    let tmp = tempfile::tempdir().unwrap();
    let packed = tmp.path().join("mods/Fast");
    fs::create_dir_all(packed.join("config")).unwrap();
    fs::write(
        packed.join("config/fast.cfg"),
        "[speed]\nlevel = 1\nmax = 1\n",
    )
    .unwrap();
    let pw = Patchwork::builder(Paths::rooted(&tmp.path().join("pw")))
        .source(LocalFiles)
        .deployer(AsPacked)
        .extension(KeyValuesExtension)
        .open()
        .unwrap();
    let mut def = new_game("my-game", "as-packed");
    def.config = vec![toml::from_str("files = \"config/**/*.cfg\"\nformat = \"test.kv\"").unwrap()];
    pw.add_game(def).unwrap();
    let game = tmp.path().join("game");
    fs::create_dir_all(&game).unwrap();
    pw.set_game_path("my-game", &game).unwrap();
    let game = game.canonicalize().unwrap();
    let fast: Dest = "config/fast.cfg".parse().unwrap();
    let speed = |level: i64, max: i64| {
        vec![Answer::values(
            "speed",
            BTreeMap::from([
                ("level".to_owned(), Value::Int(level)),
                ("max".to_owned(), Value::Int(max)),
            ]),
        )]
    };
    let shown = |p: &ProfileRef| {
        let view = pw.config_form(p, &fast, None).unwrap();
        let fields = view.form.pages[0].groups[0].fields();
        let n = |i: usize| match fields[i].value {
            Value::Int(n) => n,
            ref other => panic!("{other:?}"),
        };
        (n(0), n(1))
    };
    let level = Spot::setting("speed", "level");
    let a = pw.create_profile("my-game", "a").unwrap();
    pw.add_mod(&a, local_spec(&packed), None, true)
        .await
        .unwrap();
    pw.lock(&a, false).await.unwrap();
    pw.set_config(&a, &fast, Some(&speed(4, 1)), None).unwrap();
    // only a synced profile can sync settings
    assert!(pw.sync_settings(&a, &fast, &level, true).is_err());
    assert!(!pw.config_form(&a, &fast, None).unwrap().can_sync);

    pw.start_sync(&a).unwrap();
    let mine = SaveTo::Set(a.uuid);
    pw.set_config(&a, &fast, Some(&speed(9, 2)), Some(mine))
        .unwrap();
    assert_eq!(shown(&a), (9, 2));
    let view = pw.config_form(&a, &fast, None).unwrap();
    assert!(view.can_sync && view.synced.is_empty());

    // syncing pins the value seen here, the person's own, as the
    // profile's, and a new schema keeps older builds from letting the
    // person's own win over it
    let bad = Spot::setting("speed", "nope");
    assert!(pw.sync_settings(&a, &fast, &bad, true).is_err());
    pw.sync_settings(&a, &fast, &level, true).unwrap();
    assert_eq!(shown(&a), (9, 2));
    let stored = fs::read_to_string(pw.profile_file(&a)).unwrap();
    assert!(
        stored.contains("schema = 7")
            && stored.contains("[[synced]]")
            && stored.contains("level = 9"),
        "{stored}"
    );
    let view = pw.config_form(&a, &fast, None).unwrap();
    assert_eq!(view.synced, [SyncRule::new(fast.clone(), level.clone())]);
    let state = |view: &crate::ConfigView, field: &str| {
        view.settings
            .iter()
            .find(|s| s.field == field)
            .cloned()
            .unwrap()
    };
    let now = state(&view, "level");
    assert!(now.synced);
    assert_eq!(
        (now.profile, now.yours),
        (Some(Value::Int(9)), Some(Value::Int(9)))
    );
    let max = state(&view, "max");
    assert!(!max.synced);
    assert_eq!(max.yours, Some(Value::Int(2)));
    assert!(!view.shared.iter().any(|s| s.field == "level"));

    // the person's own value for it is kept, but not used (as one from
    // another computer of theirs would be)
    let mut layer = pw.personal_layer(&a).unwrap().unwrap();
    layer
        .personal
        .config
        .get_mut(&fast)
        .and_then(|f| f.get_mut("speed"))
        .unwrap()
        .insert("level".into(), Value::Int(6));
    pw.apply_personal(&a, Some(&layer)).unwrap();
    assert_eq!(shown(&a), (9, 2));
    // and what's published has the rule and the value
    let loaded = pw.load_profile(&a).unwrap();
    let shared = crate::personal::without(&loaded);
    assert_eq!(shared.config[&fast]["speed"]["level"], Value::Int(9));
    let entries = crate::sync::to_entries(&shared, None);
    assert!(entries.keys().any(|k| k.starts_with(crate::sync::SYNCED)));
    let back = crate::sync::from_entries(&entries).unwrap().profile;
    assert_eq!(back.synced, shared.synced);

    // deployed with the profile's value; changed in game, it isn't taken
    // up, while a setting that's the person's own is
    pw.apply(&pw.plan_deploy(&a).await.unwrap()).unwrap();
    assert_eq!(
        fs::read_to_string(game.join("config/fast.cfg")).unwrap(),
        "[speed]\nlevel = 9\nmax = 2\n"
    );
    fs::write(
        game.join("config/fast.cfg"),
        "[speed]\nlevel = 7\nmax = 5\n",
    )
    .unwrap();
    assert_eq!(shown(&a), (9, 5));
    let stored = fs::read_to_string(pw.profile_file(&a)).unwrap();
    assert!(!stored.contains("level = 7"), "{stored}");

    // syncing the whole file but one setting pins the rest too
    pw.sync_settings(&a, &fast, &Spot::file(), true).unwrap();
    pw.sync_settings(&a, &fast, &level, false).unwrap();
    let view = pw.config_form(&a, &fast, None).unwrap();
    assert_eq!(view.synced.len(), 1);
    assert_eq!(view.synced[0].except, std::slice::from_ref(&level));
    // the person's own level is used again, and max is everyone's
    assert_eq!(shown(&a), (6, 5));
    let stored = fs::read_to_string(pw.profile_file(&a)).unwrap();
    assert!(stored.contains("max = 5"), "{stored}");
    // a change to a synced one, saved as the person's own, is everyone's,
    // and theirs stays as it was
    pw.set_config(&a, &fast, Some(&speed(6, 8)), Some(mine))
        .unwrap();
    assert_eq!(shown(&a), (6, 8));
    let stored = fs::read_to_string(pw.profile_file(&a)).unwrap();
    assert!(stored.contains("max = 8"), "{stored}");

    // stopping, the profile's values stay as its defaults, under the
    // person's own, and the schema goes back
    pw.sync_settings(&a, &fast, &Spot::file(), false).unwrap();
    assert_eq!(shown(&a), (6, 5));
    let stored = fs::read_to_string(pw.profile_file(&a)).unwrap();
    assert!(
        !stored.contains("[[synced]]") && !stored.contains("schema = 7"),
        "{stored}"
    );
    let loaded = pw.load_profile(&a).unwrap();
    let shared = crate::personal::without(&loaded);
    assert_eq!(shared.config[&fast]["speed"]["level"], Value::Int(9));
    assert_eq!(shared.config[&fast]["speed"]["max"], Value::Int(8));
}

#[tokio::test]
async fn a_persons_own_settings_can_become_the_profiles_defaults() {
    use crate::deploy::Dest;
    use crate::options::{Answer, Value};
    use crate::synced::Spot;

    let tmp = tempfile::tempdir().unwrap();
    let packed = tmp.path().join("mods/Fast");
    fs::create_dir_all(packed.join("config")).unwrap();
    fs::write(
        packed.join("config/fast.cfg"),
        "[speed]\nlevel = 1\nmax = 1\n",
    )
    .unwrap();
    let pw = Patchwork::builder(Paths::rooted(&tmp.path().join("pw")))
        .source(LocalFiles)
        .deployer(AsPacked)
        .extension(KeyValuesExtension)
        .open()
        .unwrap();
    let mut def = new_game("my-game", "as-packed");
    def.config = vec![toml::from_str("files = \"config/**/*.cfg\"\nformat = \"test.kv\"").unwrap()];
    pw.add_game(def).unwrap();
    let game = tmp.path().join("game");
    fs::create_dir_all(&game).unwrap();
    pw.set_game_path("my-game", &game).unwrap();
    let fast: Dest = "config/fast.cfg".parse().unwrap();
    let speed = |level: i64, max: i64| {
        vec![Answer::values(
            "speed",
            BTreeMap::from([
                ("level".to_owned(), Value::Int(level)),
                ("max".to_owned(), Value::Int(max)),
            ]),
        )]
    };
    let level = Spot::setting("speed", "level");
    let a = pw.create_profile("my-game", "a").unwrap();
    pw.add_mod(&a, local_spec(&packed), None, true)
        .await
        .unwrap();
    pw.lock(&a, false).await.unwrap();
    // a profile that isn't synced has no defaults apart from its own
    assert!(pw.make_settings_default(&a, &fast, &level).is_err());
    assert!(pw.config_form(&a, &fast, None).unwrap().defaults.is_empty());

    pw.start_sync(&a).unwrap();
    pw.set_config(&a, &fast, Some(&speed(9, 2)), Some(SaveTo::Set(a.uuid)))
        .unwrap();
    let view = |p: &ProfileRef| pw.config_form(p, &fast, None).unwrap();
    let state = |view: &crate::ConfigView, field: &str| {
        view.settings.iter().find(|s| s.field == field).cloned()
    };
    let default = |view: &crate::ConfigView, field: &str| view.defaults["speed"][field].clone();
    let v = view(&a);
    assert_eq!(default(&v, "level"), Value::Int(1));
    assert_eq!(state(&v, "level").unwrap().yours, Some(Value::Int(9)));

    // the person's own becomes the profile's, and isn't theirs any more
    pw.make_settings_default(&a, &fast, &level).unwrap();
    let v = view(&a);
    assert_eq!(default(&v, "level"), Value::Int(9));
    let now = state(&v, "level").unwrap();
    assert_eq!((now.profile, now.yours), (Some(Value::Int(9)), None));
    assert_eq!(state(&v, "max").unwrap().yours, Some(Value::Int(2)));
    let loaded = pw.load_profile(&a).unwrap();
    let shared = crate::personal::without(&loaded);
    assert_eq!(shared.config[&fast]["speed"]["level"], Value::Int(9));

    // one that's what the file has anyway isn't kept as a default
    pw.set_config(&a, &fast, Some(&speed(1, 2)), None).unwrap();
    assert_eq!(
        state(&view(&a), "level").unwrap().yours,
        Some(Value::Int(1))
    );
    pw.make_settings_default(&a, &fast, &Spot::file()).unwrap();
    let v = view(&a);
    assert_eq!(default(&v, "level"), Value::Int(1));
    assert_eq!(default(&v, "max"), Value::Int(2));
    assert!(state(&v, "level").is_none());
    assert!(v.settings.iter().all(|s| s.yours.is_none()));
    let loaded = pw.load_profile(&a).unwrap();
    let shared = crate::personal::without(&loaded);
    assert!(!shared.config[&fast]["speed"].contains_key("level"));
    assert_eq!(shared.config[&fast]["speed"]["max"], Value::Int(2));

    // a synced setting's value is the profile's already, and is left as
    // it is
    pw.sync_settings(&a, &fast, &Spot::setting("speed", "max"), true)
        .unwrap();
    pw.set_config(&a, &fast, Some(&speed(5, 2)), None).unwrap();
    pw.make_settings_default(&a, &fast, &Spot::file()).unwrap();
    let v = view(&a);
    assert_eq!(default(&v, "level"), Value::Int(5));
    assert_eq!(default(&v, "max"), Value::Int(2));
}

#[tokio::test]
async fn settings_sent_as_a_code_are_taken_as_the_takers_own() {
    use crate::deploy::Dest;
    use crate::options::{Answer, Value};
    use crate::sent::SentSettings;
    use crate::synced::Spot;

    let tmp = tempfile::tempdir().unwrap();
    let packed = tmp.path().join("mods/Fast");
    fs::create_dir_all(packed.join("config")).unwrap();
    fs::write(
        packed.join("config/fast.cfg"),
        "[speed]\nlevel = 1\nmax = 1\nname = x\n",
    )
    .unwrap();
    let pw = Patchwork::builder(Paths::rooted(&tmp.path().join("pw")))
        .source(LocalFiles)
        .deployer(AsPacked)
        .extension(KeyValuesExtension)
        .open()
        .unwrap();
    for id in ["my-game", "other-game"] {
        let mut def = new_game(id, "as-packed");
        def.config =
            vec![toml::from_str("files = \"config/**/*.cfg\"\nformat = \"test.kv\"").unwrap()];
        pw.add_game(def).unwrap();
        let game = tmp.path().join(id);
        fs::create_dir_all(&game).unwrap();
        pw.set_game_path(id, &game).unwrap();
    }
    let fast: Dest = "config/fast.cfg".parse().unwrap();
    let values = |p: &ProfileRef| {
        let view = pw.config_form(p, &fast, None).unwrap();
        view.form.pages[0].groups[0]
            .fields()
            .iter()
            .map(|f| (f.id.clone(), f.value.clone()))
            .collect::<BTreeMap<_, _>>()
    };
    let new_profile = async |game: &str, name: &str| {
        let p = pw.create_profile(game, name).unwrap();
        pw.add_mod(&p, local_spec(&packed), None, true)
            .await
            .unwrap();
        pw.lock(&p, false).await.unwrap();
        p
    };
    let a = new_profile("my-game", "a").await;
    let b = new_profile("my-game", "b").await;
    let other = new_profile("other-game", "c").await;
    let owner = pw.config_files(&a).unwrap()[0].owner.clone().unwrap();

    // what's sent is what the sender has: their changes for theirs, or
    // what was picked
    pw.set_config(
        &a,
        &fast,
        Some(&[Answer::values(
            "speed",
            BTreeMap::from([
                ("level".to_owned(), Value::Int(4)),
                ("max".to_owned(), Value::Int(3)),
            ]),
        )]),
        None,
    )
    .unwrap();
    let mine = pw.my_settings(&a, &owner).unwrap();
    assert_eq!(mine.count(), 2);
    assert_eq!(mine.files[0].from.as_deref(), Some(owner.as_str()));
    let picked = pw
        .send_settings(&a, &[(fast.clone(), Spot::setting("speed", "name"))])
        .unwrap();
    assert_eq!(
        picked.files[0].settings["speed"]["name"],
        Value::Text("x".into())
    );
    assert_eq!(picked.count(), 1);

    // as a code, and back, with a setting the taker hasn't, and one that
    // doesn't fit
    let mut sent = SentSettings::decode(&mine.encode()).unwrap();
    assert_eq!(sent, mine);
    let speed = sent.files[0].settings.get_mut("speed").unwrap();
    speed.insert("nope".into(), Value::Int(1));
    speed.insert("name".into(), Value::Int(50));
    speed.insert("max".into(), Value::Int(1));

    // b syncs max, so it's everyone's, not the taker's to change
    pw.start_sync(&b).unwrap();
    pw.sync_settings(&b, &fast, &Spot::setting("speed", "max"), true)
        .unwrap();
    let view = pw.look_at_sent(&b, &sent).unwrap();
    let state = |id: &str| {
        view.files[0]
            .settings
            .iter()
            .find(|s| s.setting == id)
            .unwrap()
            .state
            .clone()
    };
    assert_eq!(state("level"), crate::SentState::New);
    assert_eq!(state("max"), crate::SentState::Synced);
    assert_eq!(state("nope"), crate::SentState::Missing);
    assert!(matches!(state("name"), crate::SentState::Unfit { .. }));

    // taken, it's b's person's own; the rest are left
    assert_eq!(pw.take_sent(&b, &sent, false).unwrap(), 1);
    let now = values(&b);
    assert_eq!(now["level"], Value::Int(4));
    assert_eq!(now["max"], Value::Int(1));
    let view = pw.config_form(&b, &fast, None).unwrap();
    let level = view.settings.iter().find(|s| s.field == "level").unwrap();
    assert_eq!(
        (level.yours.clone(), level.profile.clone()),
        (Some(Value::Int(4)), None)
    );
    // taken again, it's the same already
    assert_eq!(pw.take_sent(&b, &sent, false).unwrap(), 0);

    // another game's settings aren't taken
    assert!(pw.look_at_sent(&other, &sent).is_err());
    assert!(pw.take_sent(&other, &sent, false).is_err());

    // a suggestion, taken for everyone: synced, pinned to what was sent,
    // including max, which was synced already
    let mut suggested = sent.clone();
    let speed = suggested.files[0].settings.get_mut("speed").unwrap();
    speed.insert("level".into(), Value::Int(2));
    speed.insert("max".into(), Value::Int(3));
    assert_eq!(pw.take_sent(&b, &suggested, true).unwrap(), 2);
    let view = pw.config_form(&b, &fast, None).unwrap();
    let synced_now =
        |id: &str| crate::synced::is_setting_synced(&view.synced, &view.path, "speed", id);
    assert!(synced_now("level") && synced_now("max"));
    let now = values(&b);
    assert_eq!(
        (now["level"].clone(), now["max"].clone()),
        (Value::Int(2), Value::Int(3))
    );
}

#[tokio::test]
async fn settings_sent_over_sync_wait_until_done_with() {
    use crate::fix::Fix;
    use crate::issue::IssueKind;
    use crate::options::Value;
    use crate::sent::{SentFile, SentSettings};

    let tmp = tempfile::tempdir().unwrap();
    let pw = Patchwork::builder(Paths::rooted(&tmp.path().join("pw")))
        .source(LocalFiles)
        .deployer(AsPacked)
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "as-packed")).unwrap();
    let p = pw.create_profile("my-game", "a").unwrap();
    let mut sent = SentSettings::new("my-game");
    sent.from = Some("Alex".into());
    sent.add(SentFile {
        path: "config/fast.toml".parse().unwrap(),
        from: Some("Fast".into()),
        version: None,
        settings: crate::config::Edits::from([(
            "speed".into(),
            [("level".to_owned(), Value::Int(4))].into(),
        )]),
    });
    let received = crate::Received {
        id: uuid::Uuid::new_v4(),
        suggestion: false,
        at: jiff::Timestamp::now(),
        sent: sent.clone(),
    };
    assert!(pw.receive_sent(&p, received.clone()).unwrap());
    // the same one again (the next sync reading it) isn't
    assert!(!pw.receive_sent(&p, received.clone()).unwrap());
    // nor another game's
    let mut other = received.clone();
    other.id = uuid::Uuid::new_v4();
    other.sent.game = "other-game".into();
    assert!(!pw.receive_sent(&p, other).unwrap());

    let issue = pw
        .issues(&p)
        .unwrap()
        .into_iter()
        .find(|i| matches!(i.kind, IssueKind::SentSettings { .. }))
        .unwrap();
    assert_eq!(issue.message, "Alex sent you a setting for Fast");
    assert_eq!(issue.fix, Some(Fix::LookAtSent { id: received.id }));
    assert_eq!(
        issue.other_fixes,
        vec![Fix::DismissSent { id: received.id }]
    );
    assert_eq!(pw.received(&p, received.id).unwrap().sent, sent);

    // dismissed, it's gone, and doesn't come back
    pw.sent_done(&p, received.id).unwrap();
    assert!(pw.received_sent(&p).unwrap().is_empty());
    assert!(!pw.receive_sent(&p, received.clone()).unwrap());
    assert_eq!(pw.done_sent(&p).unwrap(), vec![received.id]);
    assert!(pw.received(&p, received.id).is_err());
    // done with on another computer before it arrived here
    let later = uuid::Uuid::new_v4();
    pw.sent_done(&p, later).unwrap();
    assert!(
        !pw.receive_sent(
            &p,
            crate::Received {
                id: later,
                ..received
            }
        )
        .unwrap()
    );
}

#[tokio::test]
async fn synced_settings_changed_in_game_are_asked_about() {
    use crate::deploy::Dest;
    use crate::fix::Fix;
    use crate::issue::IssueKind;
    use crate::options::{Answer, Value};
    use crate::synced::Spot;

    let tmp = tempfile::tempdir().unwrap();
    let packed = tmp.path().join("mods/Fast");
    fs::create_dir_all(packed.join("config")).unwrap();
    fs::write(
        packed.join("config/fast.cfg"),
        "[speed]\nlevel = 1\nmax = 1\n",
    )
    .unwrap();
    let pw = Patchwork::builder(Paths::rooted(&tmp.path().join("pw")))
        .source(LocalFiles)
        .deployer(AsPacked)
        .extension(KeyValuesExtension)
        .open()
        .unwrap();
    let mut def = new_game("my-game", "as-packed");
    def.config = vec![toml::from_str("files = \"config/**/*.cfg\"\nformat = \"test.kv\"").unwrap()];
    pw.add_game(def).unwrap();
    let game = tmp.path().join("game");
    fs::create_dir_all(&game).unwrap();
    pw.set_game_path("my-game", &game).unwrap();
    let game = game.canonicalize().unwrap();
    let fast: Dest = "config/fast.cfg".parse().unwrap();
    let deployed = || fs::read_to_string(game.join("config/fast.cfg")).unwrap();
    let play = |level: i64, max: i64| {
        fs::write(
            game.join("config/fast.cfg"),
            format!("[speed]\nlevel = {level}\nmax = {max}\n"),
        )
        .unwrap()
    };
    let a = pw.create_profile("my-game", "a").unwrap();
    pw.add_mod(&a, local_spec(&packed), None, true)
        .await
        .unwrap();
    pw.lock(&a, false).await.unwrap();
    pw.start_sync(&a).unwrap();
    let speed = vec![Answer::values(
        "speed",
        BTreeMap::from([
            ("level".to_owned(), Value::Int(4)),
            ("max".to_owned(), Value::Int(2)),
        ]),
    )];
    pw.set_config(&a, &fast, Some(&speed), None).unwrap();
    pw.sync_settings(&a, &fast, &Spot::setting("speed", "max"), true)
        .unwrap();
    pw.apply(&pw.plan_deploy(&a).await.unwrap()).unwrap();
    assert_eq!(deployed(), "[speed]\nlevel = 4\nmax = 2\n");
    assert_eq!(pw.deploy_status(&a).unwrap(), DeployStatus::Deployed);

    // the game changes both: the one that's the person's own is taken
    // up, the synced one is kept aside, and the profile needs deploying
    play(6, 9);
    pw.read_back_for(&a).unwrap();
    let changed = pw.changed_in_game(&a).unwrap();
    assert_eq!(changed.len(), 1);
    assert_eq!(
        (
            changed[0].setting.as_str(),
            &changed[0].value,
            &changed[0].profile
        ),
        ("max", &Value::Int(9), &Some(Value::Int(2)))
    );
    assert_eq!(pw.deploy_status(&a).unwrap(), DeployStatus::Stale);
    let issue = pw
        .issues(&a)
        .unwrap()
        .into_iter()
        .find(|i| matches!(i.kind, IssueKind::SyncedInGame { count: 1 }))
        .expect("an issue about it");
    assert_eq!(issue.fix, Some(Fix::ShareInGame));
    assert_eq!(issue.other_fixes, [Fix::PutBack { deploy: true }]);
    let view = pw.config_form(&a, &fast, None).unwrap();
    let max = view.settings.iter().find(|s| s.field == "max").unwrap();
    assert_eq!(max.in_game, Some(Value::Int(9)));

    // deploying asks first, and asks again until it's answered
    for _ in 0..2 {
        let err = pw.plan_deploy(&a).await.unwrap_err();
        let blocker = err.blocker().expect("a blocker");
        assert_eq!(
            blocker.fixes,
            [Fix::ShareInGame, Fix::PutBack { deploy: false }]
        );
    }

    // putting it back, the deploy puts the profile's value back
    pw.put_back_in_game(&a, None).unwrap();
    pw.apply(&pw.plan_deploy(&a).await.unwrap()).unwrap();
    assert_eq!(deployed(), "[speed]\nlevel = 6\nmax = 2\n");
    assert!(pw.changed_in_game(&a).unwrap().is_empty());

    // made everyone's, it's the profile's value, and nothing's asked
    play(6, 7);
    pw.read_back_for(&a).unwrap();
    pw.share_in_game(&a, Some((&fast, &Spot::setting("speed", "max"))))
        .unwrap();
    assert!(pw.changed_in_game(&a).unwrap().is_empty());
    let stored = fs::read_to_string(pw.profile_file(&a)).unwrap();
    assert!(stored.contains("max = 7"), "{stored}");
    pw.apply(&pw.plan_deploy(&a).await.unwrap()).unwrap();
    assert_eq!(deployed(), "[speed]\nlevel = 6\nmax = 7\n");

    // only following it, deploying just puts it back, and the issue's
    // fix is deploying
    let base = pw.sync_base_file(&a);
    let mut value: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&base).unwrap()).unwrap();
    value["followed"] = true.into();
    fs::write(&base, value.to_string()).unwrap();
    play(6, 1);
    pw.read_back_for(&a).unwrap();
    let issue = pw
        .issues(&a)
        .unwrap()
        .into_iter()
        .find(|i| matches!(i.kind, IssueKind::SyncedInGame { .. }))
        .expect("an issue about it");
    assert_eq!(issue.fix, Some(Fix::Deploy));
    assert!(pw.share_in_game(&a, None).is_err());
    pw.apply(&pw.plan_deploy(&a).await.unwrap()).unwrap();
    assert_eq!(deployed(), "[speed]\nlevel = 6\nmax = 7\n");
    assert!(pw.changed_in_game(&a).unwrap().is_empty());
    assert_eq!(pw.deploy_status(&a).unwrap(), DeployStatus::Deployed);
}

#[tokio::test]
async fn synced_profiles_keep_personal_settings_over_the_shared_ones() {
    use crate::deploy::Dest;
    use crate::options::{Answer, Value};
    use crate::synced::Spot;

    let tmp = tempfile::tempdir().unwrap();
    let packed = tmp.path().join("mods/Fast");
    fs::create_dir_all(packed.join("config")).unwrap();
    fs::write(
        packed.join("config/fast.cfg"),
        "[speed]\nlevel = 1\nmax = 1\n",
    )
    .unwrap();
    let pw = Patchwork::builder(Paths::rooted(&tmp.path().join("pw")))
        .source(LocalFiles)
        .deployer(AsPacked)
        .extension(KeyValuesExtension)
        .open()
        .unwrap();
    let mut def = new_game("my-game", "as-packed");
    def.config = vec![toml::from_str("files = \"config/**/*.cfg\"\nformat = \"test.kv\"").unwrap()];
    pw.add_game(def).unwrap();
    let game = tmp.path().join("game");
    fs::create_dir_all(&game).unwrap();
    pw.set_game_path("my-game", &game).unwrap();
    let game = game.canonicalize().unwrap();
    let fast: Dest = "config/fast.cfg".parse().unwrap();
    let speed = |level: i64, max: i64| {
        vec![Answer::values(
            "speed",
            BTreeMap::from([
                ("level".to_owned(), Value::Int(level)),
                ("max".to_owned(), Value::Int(max)),
            ]),
        )]
    };
    let shown = |p: &ProfileRef| {
        let view = pw.config_form(p, &fast, None).unwrap();
        let fields = view.form.pages[0].groups[0].fields();
        let n = |i: usize| match fields[i].value {
            Value::Int(n) => n,
            ref other => panic!("{other:?}"),
        };
        (n(0), n(1))
    };
    let a = pw.create_profile("my-game", "a").unwrap();
    pw.add_mod(&a, local_spec(&packed), None, true)
        .await
        .unwrap();
    pw.lock(&a, false).await.unwrap();
    pw.set_config(&a, &fast, Some(&speed(4, 1)), None).unwrap();
    let mine = SaveTo::Set(a.uuid);
    // not synced, there's nowhere personal to save them
    assert!(pw.config_form(&a, &fast, None).unwrap().sets.is_empty());
    assert!(
        pw.set_config(&a, &fast, Some(&speed(9, 1)), Some(mine))
            .is_err()
    );

    pw.start_sync(&a).unwrap();
    let view = pw.config_form(&a, &fast, None).unwrap();
    // the person's own, now it's synced
    assert_eq!(view.save_to, mine);
    assert_eq!(view.sets.len(), 1);
    assert!(view.sets[0].personal && view.sets[0].id == a.uuid);

    // saved personally, it wins over the profile's own, which stays, so
    // there's nothing to publish
    pw.set_config(&a, &fast, Some(&speed(9, 1)), Some(mine))
        .unwrap();
    assert_eq!(shown(&a), (9, 1));
    assert!(pw.unsynced_changes(&a).unwrap().is_empty());
    let stored = fs::read_to_string(pw.profile_file(&a)).unwrap();
    assert!(stored.contains("level = 4"), "{stored}");
    let file = pw.profile_state_dir(&a).join("personal.toml");
    let kept = fs::read_to_string(&file).unwrap();
    assert!(
        kept.contains("schema = 3") && kept.contains("level = 9"),
        "{kept}"
    );
    let layer = pw.personal_layer(&a).unwrap().unwrap();
    assert_eq!(
        layer.personal.config[&fast]["speed"]["level"],
        Value::Int(9)
    );
    // with no mods, it's no folder
    let loaded = pw.load_profile(&a).unwrap();
    assert!(loaded.mods.iter().all(|m| !loaded.is_personal(m)));
    assert_eq!(
        crate::personal::without(&loaded).config[&fast]["speed"]["level"],
        Value::Int(4)
    );
    let view = pw.config_form(&a, &fast, None).unwrap();
    assert_eq!(view.save_to, mine);
    let level = view.shared.iter().find(|s| s.field == "level").unwrap();
    assert!(level.personal && level.overridden && level.id == a.uuid);

    // saved for everyone, what's personal stays as it was in the profile
    pw.set_config(&a, &fast, Some(&speed(9, 3)), Some(SaveTo::Profile))
        .unwrap();
    assert_eq!(shown(&a), (9, 3));
    let stored = fs::read_to_string(pw.profile_file(&a)).unwrap();
    assert!(
        stored.contains("level = 4") && stored.contains("max = 3"),
        "{stored}"
    );
    // and other changes keep it
    pw.set_priority(&a, "Fast", 2).unwrap();
    assert_eq!(shown(&a), (9, 3));
    let stored = fs::read_to_string(pw.profile_file(&a)).unwrap();
    assert!(stored.contains("level = 4"), "{stored}");

    // deployed with it, and what the game changes is the person's own,
    // since none of it's synced, so nothing's published
    pw.apply(&pw.plan_deploy(&a).await.unwrap()).unwrap();
    assert_eq!(
        fs::read_to_string(game.join("config/fast.cfg")).unwrap(),
        "[speed]\nlevel = 9\nmax = 3\n"
    );
    fs::write(
        game.join("config/fast.cfg"),
        "[speed]\nlevel = 7\nmax = 5\n",
    )
    .unwrap();
    assert_eq!(shown(&a), (7, 5));
    let kept = fs::read_to_string(&file).unwrap();
    assert!(
        kept.contains("level = 7") && kept.contains("max = 5"),
        "{kept}"
    );
    let stored = fs::read_to_string(pw.profile_file(&a)).unwrap();
    assert!(
        stored.contains("level = 4") && stored.contains("max = 3"),
        "{stored}"
    );
    let overview = pw.sync_overview(&a).unwrap();
    assert!(overview.synced && !overview.following);
    assert!(overview.settings.is_empty(), "nothing's synced yet");
    assert_eq!((overview.everyone, overview.mine), (1, 0));

    // synced, `max` is pinned at what the person had, for everyone
    pw.sync_settings(&a, &fast, &Spot::setting("speed", "max"), true)
        .unwrap();
    assert_eq!(shown(&a), (7, 5));
    let stored = fs::read_to_string(pw.profile_file(&a)).unwrap();
    assert!(stored.contains("max = 5"), "{stored}");
    let overview = pw.sync_overview(&a).unwrap();
    assert_eq!(overview.settings.len(), 1);
    assert_eq!(overview.settings[0].name.as_deref(), Some("Fast"));
    let synced = &overview.settings[0].files[0];
    assert_eq!(
        (synced.whole, synced.groups, synced.settings, synced.except),
        (false, 0, 1, 0)
    );

    // saving the form, the synced setting is the profile's and the other
    // the person's own; theirs for the synced one is kept, unused
    pw.set_config(&a, &fast, Some(&speed(8, 2)), None).unwrap();
    assert_eq!(shown(&a), (8, 2));
    let stored = fs::read_to_string(pw.profile_file(&a)).unwrap();
    assert!(
        stored.contains("level = 4") && stored.contains("max = 2"),
        "{stored}"
    );
    let kept = fs::read_to_string(&file).unwrap();
    assert!(
        kept.contains("level = 8") && kept.contains("max = 5"),
        "{kept}"
    );
    let view = pw.config_form(&a, &fast, None).unwrap();
    let max = view.settings.iter().find(|s| s.field == "max").unwrap();
    assert!(max.synced);
    assert_eq!(max.profile, Some(Value::Int(2)));
    assert_eq!(max.yours, Some(Value::Int(5)));

    // changed in game, the synced one isn't taken up
    pw.apply(&pw.plan_deploy(&a).await.unwrap()).unwrap();
    fs::write(
        game.join("config/fast.cfg"),
        "[speed]\nlevel = 6\nmax = 9\n",
    )
    .unwrap();
    assert_eq!(shown(&a), (6, 2));
    let stored = fs::read_to_string(pw.profile_file(&a)).unwrap();
    assert!(stored.contains("max = 2"), "{stored}");

    // only following it, a synced setting can't be changed, but the rest
    // can
    let base = pw.sync_base_file(&a);
    let mut value: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&base).unwrap()).unwrap();
    value["followed"] = true.into();
    fs::write(&base, value.to_string()).unwrap();
    assert!(pw.is_followed(&a).unwrap());
    assert!(!pw.config_form(&a, &fast, None).unwrap().can_sync);
    assert!(pw.set_config(&a, &fast, Some(&speed(6, 3)), None).is_err());
    pw.set_config(&a, &fast, Some(&speed(5, 2)), None).unwrap();
    assert_eq!(shown(&a), (5, 2));
    value["followed"] = false.into();
    fs::write(&base, value.to_string()).unwrap();

    // forgotten, the person's own go, and the profile's are used
    pw.set_config(&a, &fast, None, None).unwrap();
    assert_eq!(shown(&a), (4, 2));
    assert!(!file.exists() || !fs::read_to_string(&file).unwrap().contains("[config"));
    // and not syncing it, it stays the profile's default
    pw.sync_settings(&a, &fast, &Spot::setting("speed", "max"), false)
        .unwrap();
    assert_eq!(shown(&a), (4, 2));
    assert!(pw.sync_overview(&a).unwrap().settings.is_empty());
}

#[tokio::test]
async fn a_profile_uses_another_profiles_folder_as_the_same_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let (pw, a, b) = two_profiles(tmp.path()).await;
    let qol = pw
        .add_folder(&a, "QOL", &["b".to_owned(), "c".to_owned()])
        .unwrap();
    let others = pw.other_folders(&b).unwrap();
    let from = FolderSource::Folder {
        profile: a.uuid,
        folder: qol.id,
    };
    assert_eq!(others.len(), 1, "{others:?}");
    assert_eq!(others[0].source, from);
    assert_eq!(others[0].mods, ["b", "c"]);
    assert_eq!(others[0].profiles, ["a"]);
    assert!(others[0].already.is_empty());
    // none of its own
    assert!(pw.other_folders(&a).unwrap().is_empty());

    pw.use_folder(&b, &from, true, false).unwrap();
    let set = pw.find_set("my-game", "QOL").unwrap();
    for p in [&a, &b] {
        let loaded = pw.load_profile(p).unwrap();
        assert!(loaded.is_linked(loaded.find("c").unwrap()), "{p}");
    }
    assert_eq!(mod_names(&pw, &b), ["d", "b", "c"]);
    // in it already, so there's nothing more to use
    assert!(pw.other_folders(&b).unwrap().is_empty());

    // a third profile sees the set once, with both that have it, and
    // which of its mods it has already
    let c = pw.create_profile("my-game", "c").unwrap();
    let b_mod = ModSpec {
        source: "versioned".to_owned(),
        id: "b".to_owned(),
        version: None,
    };
    pw.add_mod(&c, b_mod, None, true).await.unwrap();
    let others = pw.other_folders(&c).unwrap();
    assert_eq!(others.len(), 1, "{others:?}");
    assert_eq!(others[0].source, FolderSource::Set { set: set.id });
    assert_eq!(others[0].profiles, ["a", "b"]);
    assert_eq!(others[0].already, ["b"]);

    // or copies it in, which leaves it as it is
    pw.use_folder(&c, &others[0].source, false, false).unwrap();
    let loaded = pw.load_profile(&c).unwrap();
    assert!(loaded.includes.is_empty());
    assert_eq!(
        loaded.folder_of(loaded.find("c").unwrap()).unwrap().name,
        "QOL"
    );
    assert_eq!(pw.profiles_including(set.id).unwrap().len(), 2);
}

#[tokio::test]
async fn synced_profiles_use_other_profiles_folders_for_everyone() {
    let tmp = tempfile::tempdir().unwrap();
    let (pw, a, b) = two_profiles(tmp.path()).await;
    let qol = pw.add_folder(&a, "QOL", &["b".to_owned()]).unwrap();
    pw.start_sync(&b).unwrap();
    let others = pw.other_folders(&b).unwrap();
    assert!(!others[0].personal, "{others:?}");
    let from = FolderSource::Folder {
        profile: a.uuid,
        folder: qol.id,
    };
    pw.use_folder(&b, &from, true, false).unwrap();
    // the set keeps the folder's id
    let set = pw.find_set("my-game", "QOL").unwrap();
    assert_eq!(set.id, qol.id);
    let loaded = pw.load_profile(&b).unwrap();
    assert!(loaded.include(set.id).is_some_and(|i| !i.personal));
    assert_eq!(mod_names(&pw, &b), ["d", "b"]);
    // and everyone gets it as an ordinary folder
    let changes: BTreeMap<String, Vec<u8>> = pw.unsynced_changes(&b).unwrap().into_iter().collect();
    let folder = format!("folder/{}", set.id);
    assert!(changes.contains_key(&folder), "{changes:?}");
    assert!(changes.contains_key("mod/versioned:b"), "{changes:?}");
    let entries = pw.sync_entries(&b).unwrap();
    let synced = crate::sync::from_entries(&entries).unwrap();
    assert!(synced.profile.includes.is_empty());
    assert_eq!(synced.profile.folders[0].name, "QOL");
    // with its mods locked with everyone else's
    pw.lock(&b, false).await.unwrap();
    let shared = pw.load_shared_lock(&b).unwrap().unwrap();
    assert!(shared.mods.iter().any(|m| m.id == "b"));
    assert!(
        pw.sync_entries(&b)
            .unwrap()
            .contains_key("lock/versioned:b")
    );

    // stopping sharing it as the only one left keeps the same folder, so
    // nothing changes for everyone else
    pw.start_sync(&b).unwrap();
    pw.unlink_set(&a, set.id, false).unwrap();
    assert!(pw.load_set(set.id).unwrap().is_none());
    let loaded = pw.load_profile(&b).unwrap();
    assert!(loaded.includes.is_empty());
    assert_eq!(loaded.folders[0].id, set.id);
    assert!(pw.unsynced_changes(&b).unwrap().is_empty());

    // a synced profile's own folders can be used in other profiles, as
    // the same folder, and it publishes the same as before
    let c = pw.create_profile("my-game", "c").unwrap();
    let theirs = loaded.folders[0].id;
    let from = FolderSource::Folder {
        profile: b.uuid,
        folder: theirs,
    };
    pw.use_folder(&c, &from, true, false).unwrap();
    assert!(pw.load_profile(&b).unwrap().include(theirs).is_some());
    assert_eq!(mod_names(&pw, &c), ["b"]);
    assert!(pw.unsynced_changes(&b).unwrap().is_empty());

    // or included just for this person
    let d = pw.create_profile("my-game", "d").unwrap();
    pw.start_sync(&d).unwrap();
    pw.use_folder(&d, &FolderSource::Set { set: theirs }, true, true)
        .unwrap();
    let loaded = pw.load_profile(&d).unwrap();
    assert!(loaded.include(theirs).is_some_and(|i| i.personal));
    assert!(pw.unsynced_changes(&d).unwrap().is_empty());
}

/// `pw`'s profile `profile` as someone it's synced with has it: on a
/// computer of their own, with the same mods.
async fn a_friend(tmp: &Path, doc: &crate::sync::Entries) -> Patchwork {
    let friend = another_computer(tmp, "friend");
    friend.apply_synced(doc, true).unwrap();
    friend
}

/// Another computer, in `tmp`'s folder `name`, using the same mods as
/// [`two_profiles`]'s.
fn another_computer(tmp: &Path, name: &str) -> Patchwork {
    let dir = tmp.join("mods");
    let source = std::sync::Arc::new(Versioned {
        dir,
        version: std::sync::Mutex::new("1.0".to_owned()),
    });
    let other = Patchwork::builder(Paths::rooted(&tmp.join(name)))
        .source(SharedSource(source))
        .deployer(NoDeployer)
        .open()
        .unwrap();
    other.add_game(new_game("my-game", "none")).unwrap();
    other
}

/// The keys of `changes`, as made on one of the person's own computers.
fn keys_of(changes: &[(String, Vec<u8>)]) -> std::collections::HashSet<String> {
    changes.iter().map(|(k, _)| k.clone()).collect()
}

#[tokio::test]
async fn linked_computers_link_the_same_folders() {
    let tmp = tempfile::tempdir().unwrap();
    let (pw, a, b) = two_profiles(tmp.path()).await;
    let qol = pw
        .add_folder(&a, "QOL", &["b".to_owned(), "c".to_owned()])
        .unwrap();
    let set = pw.share_folder(&a, "QOL").unwrap();
    pw.include_set(&b, set.id, None, false).unwrap();
    pw.set_enabled(&b, "c", false).unwrap();
    pw.lock(&a, false).await.unwrap();
    pw.lock(&b, false).await.unwrap();
    let mut doc_a = pw.start_sync(&a).unwrap();
    let mut doc_b = pw.start_sync(&b).unwrap();
    let includes = |pw: &Patchwork, p: &ProfileRef, id: uuid::Uuid| {
        pw.load_profile(p).unwrap().include(id).is_some()
    };

    // the profiles first: their folders are ordinary ones until the set
    // arrives, then they're linked, and nothing changes for anyone
    let mine = another_computer(tmp.path(), "mine");
    mine.apply_synced(&doc_a, true).unwrap();
    mine.apply_synced(&doc_b, true).unwrap();
    assert!(!includes(&mine, &a, set.id));
    assert!(mine.apply_set(set.id, Some(&set)).unwrap());
    assert!(includes(&mine, &a, set.id) && includes(&mine, &b, set.id));
    assert_eq!(mod_names(&mine, &b), mod_names(&pw, &b));
    assert!(!mine.load_profile(&b).unwrap().find("c").unwrap().enabled);
    assert!(mine.unsynced_changes(&a).unwrap().is_empty());
    assert!(mine.unsynced_changes(&b).unwrap().is_empty());
    assert!(!mine.apply_set(set.id, Some(&set)).unwrap());

    // or the set first, and the profiles are linked as they arrive
    let other = another_computer(tmp.path(), "other");
    other.apply_set(set.id, Some(&set)).unwrap();
    other.apply_synced(&doc_a, true).unwrap();
    assert!(includes(&other, &a, set.id));
    assert!(other.unsynced_changes(&a).unwrap().is_empty());

    // changed on one of them, it's the set there, and here it's not a
    // friend's change: the folder's only the profile's own until the set's
    // change arrives too, then it's linked again
    mine.set_mod_folder(&b, "d", Some("QOL")).unwrap();
    let changes = mine.unsynced_changes(&a).unwrap();
    let ours = keys_of(&changes);
    doc_a.extend(changes);
    pw.apply_synced_from(&doc_a, true, &ours).unwrap();
    assert_eq!(pw.find_set("my-game", "QOL").unwrap().id, qol.id);
    assert!(!includes(&pw, &a, set.id) && includes(&pw, &b, set.id));
    assert!(
        pw.issues(&a)
            .unwrap()
            .iter()
            .all(|i| !matches!(i.kind, crate::issue::IssueKind::FolderChanged { .. }))
    );
    let theirs = mine.load_set(set.id).unwrap().unwrap();
    pw.apply_set(set.id, Some(&theirs)).unwrap();
    assert!(includes(&pw, &a, set.id) && includes(&pw, &b, set.id));
    assert_eq!(mod_names(&pw, &a), ["a", "b", "c", "d"]);
    assert!(pw.unsynced_changes(&a).unwrap().is_empty());
    let changes = mine.unsynced_changes(&b).unwrap();
    let ours = keys_of(&changes);
    doc_b.extend(changes);
    pw.apply_synced_from(&doc_b, true, &ours).unwrap();
    assert!(includes(&pw, &b, set.id));
    assert!(pw.unsynced_changes(&b).unwrap().is_empty());

    // a friend's change splits it off the same way on each computer
    let friend = a_friend(tmp.path(), &doc_a).await;
    friend.set_mod_folder(&a, "b", None).unwrap();
    doc_a.extend(friend.unsynced_changes(&a).unwrap());
    for pw in [&pw, &mine] {
        pw.apply_synced_from(&doc_a, true, &std::collections::HashSet::new())
            .unwrap();
        assert!(!includes(pw, &a, set.id));
    }
    let moved = pw.find_set("my-game", "QOL").unwrap();
    assert_ne!(moved.id, set.id);
    assert_eq!(mine.find_set("my-game", "QOL").unwrap().id, moved.id);

    // and once a set's gone on another computer, the profiles that had it
    // keep its mods in a folder with its id, so nothing changes for anyone
    assert!(pw.apply_set(moved.id, None).unwrap());
    assert!(pw.load_set(moved.id).unwrap().is_none());
    let loaded = pw.load_profile(&b).unwrap();
    assert!(loaded.includes.is_empty());
    assert_eq!(loaded.folders[0].id, moved.id);
    assert_eq!(mod_names(&pw, &b), ["b", "c", "d"]);
    assert!(!loaded.find("c").unwrap().enabled);
}

#[tokio::test]
async fn a_friends_change_to_a_linked_folder_is_this_profiles_until_asked() {
    let tmp = tempfile::tempdir().unwrap();
    let (pw, a, b) = two_profiles(tmp.path()).await;
    let qol = pw
        .add_folder(&a, "QOL", &["b".to_owned(), "c".to_owned()])
        .unwrap();
    let set = pw.share_folder(&a, "QOL").unwrap();
    pw.include_set(&b, set.id, None, false).unwrap();
    pw.lock(&a, false).await.unwrap();
    let mut doc = pw.start_sync(&a).unwrap();
    // what this computer published coming back changes nothing
    assert!(!pw.apply_synced(&doc, true).unwrap().changed);

    // a friend has it as an ordinary folder
    let friend = a_friend(tmp.path(), &doc).await;
    let theirs = friend.load_profile(&a).unwrap();
    assert!(theirs.includes.is_empty());
    assert_eq!(theirs.folders[0].id, qol.id);

    // turning one of its mods off is only this profile's
    friend.set_enabled(&a, "c", false).unwrap();
    doc.extend(friend.unsynced_changes(&a).unwrap());
    pw.apply_synced(&doc, true).unwrap();
    let loaded = pw.load_profile(&a).unwrap();
    assert!(loaded.include(set.id).is_some());
    assert!(!loaded.find("c").unwrap().enabled);
    assert!(pw.load_profile(&b).unwrap().find("c").unwrap().enabled);
    assert!(
        pw.issues(&a)
            .unwrap()
            .iter()
            .all(|i| !matches!(i.kind, crate::issue::IssueKind::FolderChanged { .. }))
    );
    // and changing it here goes to them
    pw.set_enabled(&a, "c", true).unwrap();
    pw.set_mod_folder(&b, "d", Some("QOL")).unwrap();
    let changes = pw.unsynced_changes(&a).unwrap();
    assert!(
        changes.iter().any(|(k, _)| k == "mod/versioned:d"),
        "{changes:?}"
    );
    doc.extend(changes);
    friend.apply_synced(&doc, true).unwrap();
    assert_eq!(mod_names(&friend, &a), ["a", "b", "c", "d"]);
    assert!(!pw.apply_synced(&doc, true).unwrap().changed);

    // but taking a mod out of it doesn't reach the other profiles
    friend.set_mod_folder(&a, "b", None).unwrap();
    doc.extend(friend.unsynced_changes(&a).unwrap());
    pw.apply_synced(&doc, true).unwrap();
    let loaded = pw.load_profile(&a).unwrap();
    assert!(loaded.includes.is_empty());
    assert_eq!(loaded.folders[0].id, qol.id);
    assert!(!loaded.is_linked(loaded.find("c").unwrap()));
    assert_eq!(loaded.folder_of(loaded.find("b").unwrap()), None);
    assert!(pw.unsynced_changes(&a).unwrap().is_empty());
    // the set's as it was, under a new id
    let moved = pw.find_set("my-game", "QOL").unwrap();
    assert_ne!(moved.id, qol.id);
    assert_eq!(moved.mods.len(), 3);
    assert_eq!(mod_names(&pw, &b), ["b", "c", "d"]);
    assert!(pw.load_profile(&b).unwrap().include(moved.id).is_some());

    let issues = pw.issues(&a).unwrap();
    let issue = issues
        .iter()
        .find(|i| matches!(i.kind, crate::issue::IssueKind::FolderChanged { .. }))
        .expect("an issue");
    let crate::issue::IssueKind::FolderChanged {
        profiles, removed, ..
    } = &issue.kind
    else {
        unreachable!()
    };
    assert_eq!(
        (profiles, removed),
        (&vec!["b".to_owned()], &vec!["b".to_owned()])
    );
    assert!(matches!(
        issue.fix,
        Some(crate::fix::Fix::UseEverywhere { .. })
    ));
    assert!(matches!(
        issue.other_fixes[..],
        [crate::fix::Fix::KeepHere { .. }]
    ));

    // used in every profile, it's the set again, with its id back
    pw.use_folder_everywhere(&a, "QOL").unwrap();
    let set = pw.find_set("my-game", "QOL").unwrap();
    assert_eq!(set.id, qol.id);
    let names: Vec<&str> = set.mods.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["c", "d"]);
    assert!(pw.load_profile(&a).unwrap().include(qol.id).is_some());
    assert!(pw.load_profile(&b).unwrap().include(qol.id).is_some());
    assert!(pw.unsynced_changes(&a).unwrap().is_empty());
    assert!(
        pw.issues(&a)
            .unwrap()
            .iter()
            .all(|i| !matches!(i.kind, crate::issue::IssueKind::FolderChanged { .. }))
    );

    // or kept only here, which leaves the set to the other profile
    friend.apply_synced(&doc, true).unwrap();
    friend.rename_folder(&a, "QOL", "Ours").unwrap();
    doc.extend(friend.unsynced_changes(&a).unwrap());
    pw.apply_synced(&doc, true).unwrap();
    let moved = pw.find_set("my-game", "QOL").unwrap();
    assert_ne!(moved.id, qol.id);
    pw.keep_folder_here(&a, "Ours").unwrap();
    assert!(pw.sets("my-game").unwrap().is_empty());
    let loaded = pw.load_profile(&b).unwrap();
    assert!(loaded.includes.is_empty());
    assert_eq!(loaded.folders[0].name, "QOL");
    assert_eq!(pw.load_profile(&a).unwrap().folders[0].name, "Ours");

    // and a friend removing the folder stops it being included
    pw.add_folder(&b, "More", &["d".to_owned()]).unwrap();
    let more = pw.load_profile(&b).unwrap().find_folder("More").unwrap().id;
    pw.use_folder(
        &a,
        &FolderSource::Folder {
            profile: b.uuid,
            folder: more,
        },
        true,
        false,
    )
    .unwrap();
    doc.extend(pw.unsynced_changes(&a).unwrap());
    pw.apply_synced(&doc, true).unwrap();
    friend.apply_synced(&doc, true).unwrap();
    friend.remove_folder(&a, "More").unwrap();
    doc.extend(friend.unsynced_changes(&a).unwrap());
    pw.apply_synced(&doc, true).unwrap();
    assert!(pw.load_profile(&a).unwrap().include(more).is_none());
    // which leaves it b's own folder
    assert!(pw.sets("my-game").unwrap().is_empty());
    assert!(
        pw.load_profile(&b)
            .unwrap()
            .folders
            .iter()
            .any(|f| f.id == more)
    );
}

#[tokio::test]
async fn a_set_only_one_profile_includes_is_its_own_folder_again() {
    let tmp = tempfile::tempdir().unwrap();
    let (pw, a, b) = two_profiles(tmp.path()).await;
    pw.add_folder(&a, "QOL", &["b".to_owned()]).unwrap();
    let set = pw.share_folder(&a, "QOL").unwrap();
    pw.include_set(&b, set.id, None, false).unwrap();
    pw.set_enabled(&b, "b", false).unwrap();
    assert!(pw.remove_set(set.id).is_err());
    // unlinked from `a`, keeping a copy as its own folder
    pw.unlink_set(&a, set.id, true).unwrap();
    let own = |p: &ProfileRef| {
        let loaded = pw.load_profile(p).unwrap();
        let m = loaded.find("b").unwrap();
        assert!(!loaded.is_linked(m));
        assert!(loaded.includes.is_empty());
        (loaded.folder_of(m).unwrap().name.clone(), m.enabled)
    };
    assert_eq!(mod_names(&pw, &a), ["a", "b", "c"]);
    assert_eq!(own(&a), ("QOL".to_owned(), true));
    assert!(
        fs::read_to_string(pw.profile_file(&a))
            .unwrap()
            .contains("schema = 3")
    );
    // and `b`, the only one left, has it as its own too, as it was there
    assert_eq!(own(&b), ("QOL".to_owned(), false));
    assert!(pw.sets("my-game").unwrap().is_empty());

    // as when the profile's deleted instead
    let set = pw.share_folder(&a, "QOL").unwrap();
    pw.include_set(&b, set.id, None, false).unwrap();
    pw.remove_profile(&a).unwrap();
    assert_eq!(own(&b).0, "QOL");
    assert!(pw.sets("my-game").unwrap().is_empty());

    // and taken out of the last profile that has it, it's gone
    let set = pw.share_folder(&b, "QOL").unwrap();
    pw.unlink_set(&b, set.id, false).unwrap();
    assert!(pw.sets("my-game").unwrap().is_empty());
}

#[tokio::test]
async fn a_set_and_a_profile_with_the_same_mod_lock_it_once() {
    let tmp = tempfile::tempdir().unwrap();
    let (pw, a, b) = two_profiles(tmp.path()).await;
    pw.add_folder(&a, "QOL", &["a".to_owned(), "b".to_owned()])
        .unwrap();
    let set = pw.share_folder(&a, "QOL").unwrap();
    pw.add_mod(
        &b,
        ModSpec {
            source: "versioned".to_owned(),
            id: "a".to_owned(),
            version: None,
        },
        None,
        true,
    )
    .await
    .unwrap();
    pw.include_set(&b, set.id, Some("d"), false).unwrap();
    // the profile's own `a` wins
    assert_eq!(mod_names(&pw, &b), ["d", "b", "a"]);
    let loaded = pw.load_profile(&b).unwrap();
    assert!(!loaded.is_linked(loaded.find("a").unwrap()));
    let lock = pw.lock(&b, false).await.unwrap();
    assert_eq!(lock.mods.len(), 3);
    // and the set keeps its own
    pw.set_enabled(&b, "b", false).unwrap();
    assert_eq!(pw.find_set("my-game", "QOL").unwrap().mods.len(), 2);
}

#[tokio::test]
async fn synced_profiles_include_sets_personally() {
    let tmp = tempfile::tempdir().unwrap();
    let (pw, a, b) = two_profiles(tmp.path()).await;
    pw.add_folder(&a, "QOL", &["b".to_owned()]).unwrap();
    let set = pw.share_folder(&a, "QOL").unwrap();

    // a synced one includes it in its personal layer, if asked
    pw.start_sync(&b).unwrap();
    pw.include_set(&b, set.id, None, true).unwrap();
    let loaded = pw.load_profile(&b).unwrap();
    assert!(loaded.include(set.id).is_some_and(|i| i.personal));
    assert!(loaded.personal().is_none());
    let m = loaded.find("b").unwrap();
    assert!(loaded.is_linked(m) && loaded.is_personal(m));
    assert_eq!(loaded.folder_of(m).unwrap().name, "QOL");
    let stored = fs::read_to_string(pw.profile_file(&b)).unwrap();
    assert!(!stored.contains("[[include]]"), "{stored}");
    let personal = pw.profile_state_dir(&b).join("personal.toml");
    let kept = fs::read_to_string(&personal).unwrap();
    assert!(kept.contains("schema = 2"), "{kept}");
    assert!(kept.contains(&set.id.to_string()), "{kept}");
    assert!(pw.unsynced_changes(&b).unwrap().is_empty());

    // its mods are locked apart from what's synced
    pw.lock(&b, false).await.unwrap();
    let shared = pw.load_shared_lock(&b).unwrap().unwrap();
    assert!(!shared.mods.iter().any(|m| m.id == "b"));
    assert!(
        pw.load_lock(&b)
            .unwrap()
            .unwrap()
            .mods
            .iter()
            .any(|m| m.id == "b")
    );
    let layer = pw.personal_layer(&b).unwrap().unwrap();
    assert!(layer.personal.mods.is_empty());
    assert_eq!(layer.personal.includes.len(), 1);
    assert!(layer.locked.iter().any(|m| m.id == "b"));

    // with personal mods of its own too, both keep their places
    pw.set_personal(&b, &["d".to_owned()], true).unwrap();
    assert_eq!(mod_names(&pw, &b), ["d", "b"]);
    let loaded = pw.load_profile(&b).unwrap();
    assert!(loaded.personal().is_some() && loaded.is_personal(loaded.find("d").unwrap()));
    assert_eq!(
        pw.personal_layer(&b)
            .unwrap()
            .unwrap()
            .personal
            .includes
            .len(),
        2
    );

    // a copy isn't synced, so it includes the set as its own
    let copy = pw.duplicate_profile(&b, "copy").unwrap();
    let loaded = pw.load_profile(&copy).unwrap();
    assert!(loaded.include(set.id).is_some_and(|i| !i.personal));
    assert!(!loaded.has_personal());
    assert_eq!(pw.profiles_including(set.id).unwrap().len(), 3);

    // and taking it out leaves just the personal mods
    pw.unlink_set(&b, set.id, false).unwrap();
    assert_eq!(mod_names(&pw, &b), ["d"]);
    let kept = fs::read_to_string(&personal).unwrap();
    assert!(kept.contains("schema = 1"), "{kept}");

    // kept, its mods and settings go to the personal layer, under its own
    let path: crate::deploy::Dest = "config/b.cfg".parse().unwrap();
    let setting = |n: i64| {
        BTreeMap::from([(
            "g".to_owned(),
            BTreeMap::from([("n".to_owned(), crate::options::Value::Int(n))]),
        )])
    };
    let mut layer = pw.load_personal(&b).unwrap().unwrap();
    layer.config.insert(path.clone(), setting(1));
    pw.save_personal(&b, &layer).unwrap();
    let mut with = pw.load_set(set.id).unwrap().unwrap();
    with.config.insert(path.clone(), setting(2));
    with.config
        .insert("config/c.cfg".parse().unwrap(), setting(3));
    pw.save_set(&with).unwrap();
    pw.include_set(&b, set.id, None, true).unwrap();
    pw.unlink_set(&b, set.id, true).unwrap();
    let loaded = pw.load_profile(&b).unwrap();
    assert!(loaded.is_personal(loaded.find("b").unwrap()));
    let layer = pw.load_personal(&b).unwrap().unwrap();
    assert_eq!(layer.config.len(), 2);
    assert_eq!(layer.config[&path], setting(1));
    let stored = fs::read_to_string(pw.profile_file(&b)).unwrap();
    assert!(!stored.contains("config"), "{stored}");
}

#[tokio::test]
async fn sets_included_for_everyone_can_be_kept_just_for_you() {
    let tmp = tempfile::tempdir().unwrap();
    let (pw, a, _) = two_profiles(tmp.path()).await;
    pw.add_folder(&a, "QOL", &["b".to_owned()]).unwrap();
    let set = pw.share_folder(&a, "QOL").unwrap();
    pw.lock(&a, false).await.unwrap();

    pw.include_personally(&a, set.id).unwrap();
    let loaded = pw.load_profile(&a).unwrap();
    assert!(loaded.is_personal(loaded.find("b").unwrap()));
    let stored = fs::read_to_string(pw.profile_file(&a)).unwrap();
    assert!(!stored.contains("[[include]]"), "{stored}");
    // what only it needs locked is kept apart already
    let shared = pw.load_shared_lock(&a).unwrap().unwrap();
    assert!(!shared.mods.iter().any(|m| m.id == "b"));
    assert!(
        pw.load_lock(&a)
            .unwrap()
            .unwrap()
            .mods
            .iter()
            .any(|m| m.id == "b")
    );

    let entries = pw.start_sync(&a).unwrap();
    let keys: Vec<&str> = entries.keys().map(String::as_str).collect();
    assert!(keys.contains(&"mod/versioned:a"), "{keys:?}");
    assert!(
        !keys.contains(&"mod/versioned:b") && !keys.contains(&"lock/versioned:b"),
        "{keys:?}"
    );
    // it's still the set, for other profiles to share
    assert_eq!(
        pw.profiles_including(set.id).unwrap(),
        std::slice::from_ref(&a)
    );
}

#[tokio::test]
async fn going_back_asks_what_to_do_with_sets_changed_since() {
    let tmp = tempfile::tempdir().unwrap();
    let (pw, a, b) = two_profiles(tmp.path()).await;
    let game = tmp.path().join("game");
    fs::create_dir_all(&game).unwrap();
    pw.set_game_path("my-game", &game).unwrap();
    pw.add_folder(&a, "QOL", &["b".to_owned()]).unwrap();
    let set = pw.share_folder(&a, "QOL").unwrap();
    pw.include_set(&b, set.id, None, false).unwrap();
    pw.apply(&pw.plan_deploy(&a).await.unwrap()).unwrap();
    assert!(!pw.has_changes(&a).unwrap());

    // changed from the other profile
    pw.set_priority(&b, "b", 3).unwrap();
    assert!(pw.has_changes(&a).unwrap());
    let err = pw.revert(&a).unwrap_err();
    let blocker = err.blocker().unwrap();
    assert!(
        blocker.detail.contains("back as it was") && blocker.detail.contains("an ordinary folder"),
        "{}",
        blocker.detail
    );
    let fixes = blocker.fixes;
    assert_eq!(fixes.len(), 3, "{fixes:?}");
    assert_eq!(
        fixes[0],
        crate::fix::Fix::GoBack {
            number: None,
            sets: crate::fix::SetsThen::Restore
        }
    );
    let priority = |p: &ProfileRef| {
        let loaded = pw.load_profile(p).unwrap();
        let m = loaded.find("b").unwrap();
        (m.priority, loaded.is_linked(m))
    };

    // keeping it as it is
    pw.set_enabled(&a, "c", false).unwrap();
    pw.go_back(&a, None, Some(crate::fix::SetsThen::Keep))
        .unwrap();
    assert!(pw.load_profile(&a).unwrap().find("c").unwrap().enabled);
    assert_eq!(priority(&a), (3, true));

    // putting it back, for both
    pw.go_back(&a, None, Some(crate::fix::SetsThen::Restore))
        .unwrap();
    assert_eq!(priority(&a), (0, true));
    assert_eq!(priority(&b), (0, true));
    assert!(!pw.has_changes(&a).unwrap());

    // copying it in as it was
    pw.set_priority(&b, "b", 5).unwrap();
    pw.go_back(&a, None, Some(crate::fix::SetsThen::Copy))
        .unwrap();
    assert_eq!(priority(&a), (0, false));
    // which leaves the set only in `b`, so it's `b`'s own folder now
    assert_eq!(priority(&b), (5, false));
    assert!(pw.load_profile(&a).unwrap().includes.is_empty());
    assert!(pw.profiles_including(set.id).unwrap().is_empty());
    assert!(pw.sets("my-game").unwrap().is_empty());
}

#[tokio::test]
async fn a_missing_set_is_an_issue_until_its_include_goes() {
    let tmp = tempfile::tempdir().unwrap();
    let (pw, a, _) = two_profiles(tmp.path()).await;
    pw.add_folder(&a, "QOL", &["b".to_owned()]).unwrap();
    let set = pw.share_folder(&a, "QOL").unwrap();
    fs::remove_dir_all(pw.paths().sets().join(set.id.to_string())).unwrap();
    assert_eq!(mod_names(&pw, &a), ["a", "c"]);
    let issues = pw.issues(&a).unwrap();
    let missing = issues
        .iter()
        .find(|i| matches!(i.kind, crate::issue::IssueKind::MissingSet { .. }))
        .unwrap();
    let Some(crate::fix::Fix::ForgetSet { set: id }) = &missing.fix else {
        panic!("{missing:?}");
    };
    // kept until then, in case it comes back
    pw.set_enabled(&a, "c", false).unwrap();
    assert_eq!(pw.load_profile(&a).unwrap().includes.len(), 1);
    pw.unlink_set(&a, id.parse().unwrap(), false).unwrap();
    assert!(pw.load_profile(&a).unwrap().includes.is_empty());
}

/// A [`WithDependencies`] game, at version 1.0 until it's changed, with a
/// profile that has `lib` and `other`.
async fn with_dependencies(tmp: &Path) -> (Patchwork, std::sync::Arc<Versioned>, ProfileRef) {
    let (pw, source) = dependencies_game(tmp);
    let profile = pw.create_profile("my-game", "default").unwrap();
    for id in ["lib", "other"] {
        pw.add_mod(&profile, deps_spec(id), None, true)
            .await
            .unwrap();
    }
    (pw, source, profile)
}

/// A [`WithDependencies`] game, at version 1.0 until it's changed.
fn dependencies_game(tmp: &Path) -> (Patchwork, std::sync::Arc<Versioned>) {
    let dir = tmp.join("mods");
    fs::create_dir_all(&dir).unwrap();
    let source = std::sync::Arc::new(Versioned {
        dir,
        version: std::sync::Mutex::new("1.0".to_owned()),
    });
    let pw = Patchwork::builder(Paths::rooted(&tmp.join("pw")))
        .source(WithDependencies(source.clone()))
        .deployer(NoDeployer)
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "none")).unwrap();
    (pw, source)
}

fn deps_spec(id: &str) -> ModSpec {
    ModSpec {
        source: "deps".to_owned(),
        id: id.to_owned(),
        version: None,
    }
}

#[tokio::test]
async fn personal_mods_stay_here_and_lock_on_top_of_whats_shared() {
    let tmp = tempfile::tempdir().unwrap();
    let (pw, source, profile) = with_dependencies(tmp.path()).await;
    let mine = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
    // a profile that isn't synced has nothing to keep apart
    assert!(pw.set_personal(&profile, &mine(&["lib"]), true).is_err());
    pw.lock(&profile, false).await.unwrap();
    pw.start_sync(&profile).unwrap();

    pw.add_mod(&profile, deps_spec("mine"), None, false)
        .await
        .unwrap();
    pw.set_personal(&profile, &mine(&["mine"]), true).unwrap();
    let loaded = pw.load_profile(&profile).unwrap();
    let m = loaded.find("mine").unwrap();
    assert!(loaded.is_personal(m) && !m.enabled);
    assert_eq!(loaded.folder_of(m).unwrap().name, "Personal");
    assert!(!loaded.is_personal(loaded.find("lib").unwrap()));
    // it's in its own file, not the profile's
    let stored = fs::read_to_string(pw.profile_file(&profile)).unwrap();
    assert!(!stored.contains("mine"), "{stored}");
    assert!(stored.contains("schema = 3"), "{stored}");
    // and it can't be renamed or removed like a folder
    assert!(pw.rename_folder(&profile, "Personal", "Mine").is_err());
    assert!(pw.remove_folder(&profile, "Personal").is_err());

    // so there's nothing to publish
    assert!(pw.unsynced_changes(&profile).unwrap().is_empty());
    let lock = pw.lock(&profile, false).await.unwrap();
    assert_eq!(lock.mods.len(), 4);
    assert!(pw.unsynced_changes(&profile).unwrap().is_empty());
    let stored = fs::read_to_string(pw.lock_file(&profile)).unwrap();
    assert!(!stored.contains("mine"), "{stored}");
    let entries = pw.sync_entries(&profile).unwrap();
    assert!(!entries.keys().any(|k| k.contains("mine")));

    // what arrives from elsewhere leaves it be
    let mut doc = entries;
    let other = dependencies_game(&tmp.path().join("other")).0;
    other.apply_synced(&doc, true).unwrap();
    other
        .set_hidden_tags(&profile, &["library".to_owned()])
        .unwrap();
    doc.extend(other.unsynced_changes(&profile).unwrap());
    pw.apply_synced(&doc, true).unwrap();
    let loaded = pw.load_profile(&profile).unwrap();
    assert_eq!(loaded.hidden_tags, ["library"]);
    assert!(loaded.is_personal(loaded.find("mine").unwrap()));
    let lock = pw.load_lock(&profile).unwrap().unwrap();
    assert!(lock.mods.iter().any(|m| m.id == "mine"));

    // a personal mod can't move what's shared to a newer version
    *source.version.lock().unwrap() = "2.0".to_owned();
    pw.add_mod(&profile, deps_spec("app"), None, true)
        .await
        .unwrap();
    pw.set_personal(&profile, &mine(&["app"]), true).unwrap();
    let names = |pw: &Patchwork| mod_names(pw, &profile);
    assert_eq!(names(&pw), ["lib", "other", "mine", "app"]);
    let err = pw.lock(&profile, false).await.unwrap_err();
    let Some(crate::fix::Fix::RemoveMods { names }) = err.fix() else {
        panic!("{err:?}");
    };
    assert_eq!(names, ["app"]);
    let lib = |pw: &Patchwork| {
        let lock = pw.load_lock(&profile).unwrap().unwrap();
        let lib = lock.mods.iter().find(|m| m.id == "lib").unwrap();
        lib.version.clone().unwrap()
    };
    assert_eq!(lib(&pw), "1.0");

    // shared, it can
    pw.set_personal(&profile, &mine(&["app"]), false).unwrap();
    pw.lock(&profile, false).await.unwrap();
    assert_eq!(lib(&pw), "2.0");
    assert!(
        pw.unsynced_changes(&profile)
            .unwrap()
            .iter()
            .any(|(k, _)| k == "mod/deps:app")
    );

    // a copy isn't synced, so they're its own
    let copy = pw.duplicate_profile(&profile, "copy").unwrap();
    let loaded = pw.load_profile(&copy).unwrap();
    let m = loaded.find("mine").unwrap();
    assert!(!loaded.is_linked(m));
    assert_eq!(loaded.folder_of(m).unwrap().name, "Personal");
    assert_eq!(pw.load_lock(&copy).unwrap().unwrap().mods.len(), 5);

    // and taking the last one out leaves no personal layer
    pw.set_personal(&profile, &mine(&["mine"]), false).unwrap();
    let loaded = pw.load_profile(&profile).unwrap();
    assert!(loaded.personal().is_none());
    assert!(
        !pw.profile_state_dir(&profile)
            .join("personal.toml")
            .exists()
    );
    pw.lock(&profile, false).await.unwrap();
    assert!(
        !pw.profile_state_dir(&profile)
            .join("personal.lock")
            .exists()
    );
    assert!(
        fs::read_to_string(pw.lock_file(&profile))
            .unwrap()
            .contains("mine")
    );
}

#[tokio::test]
async fn going_back_puts_the_personal_layer_back_without_asking() {
    let tmp = tempfile::tempdir().unwrap();
    let (pw, _source, profile) = with_dependencies(tmp.path()).await;
    let game = tmp.path().join("game");
    fs::create_dir_all(&game).unwrap();
    pw.set_game_path("my-game", &game).unwrap();
    pw.lock(&profile, false).await.unwrap();
    pw.start_sync(&profile).unwrap();
    let mine = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
    pw.add_mod(&profile, deps_spec("mine"), None, true)
        .await
        .unwrap();
    pw.set_personal(&profile, &mine(&["mine"]), true).unwrap();
    pw.lock(&profile, false).await.unwrap();
    pw.apply(&pw.plan_deploy(&profile).await.unwrap()).unwrap();
    let personal = |pw: &Patchwork| {
        let loaded = pw.load_profile(&profile).unwrap();
        loaded
            .mods
            .iter()
            .filter(|m| loaded.is_personal(m))
            .map(|m| m.name.clone())
            .collect::<Vec<_>>()
    };

    // a mod added to it since
    pw.add_mod(&profile, deps_spec("extra"), None, true)
        .await
        .unwrap();
    pw.set_personal(&profile, &mine(&["extra"]), true).unwrap();
    pw.set_enabled(&profile, "other", false).unwrap();
    pw.revert(&profile).unwrap();
    assert_eq!(personal(&pw), ["mine"]);
    assert_eq!(mod_names(&pw, &profile), ["lib", "other", "mine"]);
    assert!(!pw.has_changes(&profile).unwrap());
    // and nothing of it is published
    assert!(pw.unsynced_changes(&profile).unwrap().is_empty());

    // gone since, published
    pw.set_personal(&profile, &mine(&["mine"]), false).unwrap();
    assert!(pw.load_profile(&profile).unwrap().personal().is_none());
    pw.revert(&profile).unwrap();
    assert_eq!(personal(&pw), ["mine"]);
    assert!(!pw.has_changes(&profile).unwrap());
    assert!(pw.unsynced_changes(&profile).unwrap().is_empty());
}

#[tokio::test]
async fn optional_folders_go_to_everyone_and_each_person_opts_in() {
    let tmp = tempfile::tempdir().unwrap();
    let mods = tmp.path().join("mods");
    fs::create_dir_all(&mods).unwrap();
    for name in ["Shared.pak", "Shaders.pak", "Extra.pak", "Later.pak"] {
        fs::write(mods.join(name), name).unwrap();
    }
    let a = with_local_files(&tmp.path().join("a"));
    let profile = a.create_profile("my-game", "default").unwrap();
    for name in ["Shared.pak", "Shaders.pak", "Extra.pak"] {
        a.add_mod(&profile, local_spec(&mods.join(name)), None, true)
            .await
            .unwrap();
    }
    let folder = a
        .add_folder(
            &profile,
            "Looks",
            &["Shaders".to_owned(), "Extra".to_owned()],
        )
        .unwrap();
    a.lock(&profile, false).await.unwrap();
    // only a synced profile's folders can be optional
    assert!(a.set_folder_optional(&profile, "Looks", true).is_err());
    let mut doc = a.start_sync(&profile).unwrap();
    assert_eq!(doc["format"], br#"{"format":2}"#);

    a.set_folder_optional(&profile, "Looks", true).unwrap();
    // still on for whoever made it optional, who's opted in
    let loaded = a.load_profile(&profile).unwrap();
    assert!(loaded.mods.iter().all(|m| m.enabled));
    let layer = a.personal_layer(&profile).unwrap().unwrap();
    assert_eq!(layer.personal.optional.len(), 1);
    // and off for everyone else, in what's published and what's stored
    let changes = a.unsynced_changes(&profile).unwrap();
    let published = |changes: &[(String, Vec<u8>)], key: &str| -> serde_json::Value {
        let (_, v) = changes.iter().find(|(k, _)| k == key).unwrap();
        serde_json::from_slice(v).unwrap()
    };
    let shaders = format!("mod/{}", local_key(&a, &profile, "Shaders"));
    assert_eq!(published(&changes, &shaders)["enabled"], false);
    let entry = published(&changes, &format!("folder/{}", folder.id));
    assert_eq!(entry["optional"], true);
    assert_eq!(published(&changes, "format")["format"], 3);
    let stored = fs::read_to_string(a.profile_file(&profile)).unwrap();
    assert!(stored.contains("schema = 5"), "{stored}");
    doc.extend(changes);
    a.apply_synced(&doc, true).unwrap();
    // the mods are locked for everyone, so whoever opts in has the same
    assert_eq!(a.load_shared_lock(&profile).unwrap().unwrap().mods.len(), 3);

    let b = with_local_files(&tmp.path().join("b"));
    b.apply_synced(&doc, true).unwrap();
    for m in b.missing_local_files(&profile).unwrap() {
        b.add_synced_file(&m, &a.stored_file(&m).unwrap()).unwrap();
    }
    let enabled = |pw: &Patchwork| -> Vec<(String, bool)> {
        let loaded = pw.load_profile(&profile).unwrap();
        loaded
            .mods
            .iter()
            .map(|m| (m.name.clone(), m.enabled))
            .collect()
    };
    let on = |names: &[(&str, bool)]| -> Vec<(String, bool)> {
        names.iter().map(|(n, e)| (n.to_string(), *e)).collect()
    };
    assert_eq!(
        enabled(&b),
        on(&[("Shared", true), ("Shaders", false), ("Extra", false)])
    );
    assert!(b.load_profile(&profile).unwrap().folders[0].optional);
    assert_eq!(b.load_lock(&profile).unwrap().unwrap().mods.len(), 3);
    // opting in, and turning one back off, is theirs alone
    b.set_folder_enabled(&profile, "Looks", true).unwrap();
    b.set_enabled(&profile, "Extra", false).unwrap();
    assert!(b.unsynced_changes(&profile).unwrap().is_empty());
    assert_eq!(
        enabled(&b),
        on(&[("Shared", true), ("Shaders", true), ("Extra", false)])
    );

    // a mod added to the folder later is on for whoever's opted in
    a.add_mod(&profile, local_spec(&mods.join("Later.pak")), None, true)
        .await
        .unwrap();
    a.set_mod_folder(&profile, "Later", Some("Looks")).unwrap();
    a.lock(&profile, false).await.unwrap();
    doc.extend(a.unsynced_changes(&profile).unwrap());
    a.apply_synced(&doc, true).unwrap();
    b.apply_synced(&doc, true).unwrap();
    assert_eq!(
        enabled(&b),
        on(&[
            ("Shared", true),
            ("Shaders", true),
            ("Extra", false),
            ("Later", true)
        ])
    );
    assert!(b.unsynced_changes(&profile).unwrap().is_empty());

    // opt-ins go to the person's other computers with the personal layer
    let b2 = with_local_files(&tmp.path().join("b2"));
    b2.apply_synced(&doc, true).unwrap();
    let layer = b.personal_layer(&profile).unwrap();
    b2.apply_personal(&profile, layer.as_ref()).unwrap();
    assert_eq!(enabled(&b2), enabled(&b));

    // an optional folder can't be in other profiles too until it's
    // required again
    let other = a.create_profile("my-game", "other").unwrap();
    let from = FolderSource::Folder {
        profile: profile.uuid,
        folder: folder.id,
    };
    let err = a.use_folder(&other, &from, true, false).unwrap_err();
    assert!(matches!(
        err.fix(),
        Some(crate::fix::Fix::MakeRequired { .. })
    ));
    // copying it in is fine, as an ordinary folder
    a.use_folder(&other, &from, false, false).unwrap();
    assert!(!a.load_profile(&other).unwrap().folders[0].optional);

    // made required, everyone gets the mods as whoever did it has them
    a.set_enabled(&profile, "Extra", false).unwrap();
    a.set_folder_optional(&profile, "Looks", false).unwrap();
    assert_eq!(
        a.sync_entries(&profile).unwrap()["format"],
        br#"{"format":2}"#
    );
    doc.extend(a.unsynced_changes(&profile).unwrap());
    a.apply_synced(&doc, true).unwrap();
    b.set_enabled(&profile, "Extra", true).unwrap();
    b.apply_synced(&doc, true).unwrap();
    assert_eq!(
        enabled(&b),
        on(&[
            ("Shared", true),
            ("Shaders", true),
            ("Extra", false),
            ("Later", true)
        ])
    );
    assert!(!b.load_profile(&profile).unwrap().folders[0].optional);
}

/// The `<source>:<id>` of `profile`'s mod `name`.
fn local_key(pw: &Patchwork, profile: &ProfileRef, name: &str) -> String {
    let loaded = pw.load_profile(profile).unwrap();
    let m = loaded.find(name).unwrap();
    crate::lock::mod_key(&m.source, &m.id)
}

#[tokio::test]
async fn a_linked_folder_a_friend_makes_optional_is_this_profiles() {
    let tmp = tempfile::tempdir().unwrap();
    let (pw, a, b) = two_profiles(tmp.path()).await;
    pw.add_folder(&a, "QOL", &["b".to_owned(), "c".to_owned()])
        .unwrap();
    let set = pw.share_folder(&a, "QOL").unwrap();
    pw.include_set(&b, set.id, None, false).unwrap();
    // a linked folder can't be made optional here
    assert!(pw.set_folder_optional(&a, "QOL", true).is_err());
    pw.lock(&a, false).await.unwrap();
    let mut doc = pw.start_sync(&a).unwrap();
    assert!(pw.set_folder_optional(&a, "QOL", true).is_err());

    // but a friend has it as an ordinary folder, so they can
    let friend = a_friend(tmp.path(), &doc).await;
    friend.set_folder_optional(&a, "QOL", true).unwrap();
    doc.extend(friend.unsynced_changes(&a).unwrap());
    pw.apply_synced(&doc, true).unwrap();
    // which leaves the set to the other profile, and the mods off here
    let loaded = pw.load_profile(&a).unwrap();
    assert!(loaded.includes.is_empty());
    assert!(loaded.folders[0].optional);
    assert!(!loaded.find("b").unwrap().enabled);
    assert!(pw.load_profile(&b).unwrap().find("b").unwrap().enabled);
    assert!(pw.unsynced_changes(&a).unwrap().is_empty());

    // it can only be kept here, since a set can't be optional
    let issues = pw.issues(&a).unwrap();
    let issue = issues
        .iter()
        .find(|i| matches!(i.kind, crate::issue::IssueKind::FolderChanged { .. }))
        .expect("an issue");
    assert!(
        issue.message.contains("made it optional"),
        "{}",
        issue.message
    );
    assert!(matches!(issue.fix, Some(crate::fix::Fix::KeepHere { .. })));
    assert!(issue.other_fixes.is_empty());
    let err = pw.use_folder_everywhere(&a, "QOL").unwrap_err();
    assert!(matches!(
        err.fix(),
        Some(crate::fix::Fix::MakeRequired { .. })
    ));
    pw.keep_folder_here(&a, "QOL").unwrap();
    assert!(pw.sets("my-game").unwrap().is_empty());
}

#[tokio::test]
async fn what_the_game_provides_is_left_out() {
    let tmp = tempfile::tempdir().unwrap();
    let notices = Notices::default();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .source(WithSoft(serve_once("200 OK", b"mod bytes")))
        .deployer(NoDeployer)
        .reporter(notices.clone())
        .open()
        .unwrap();
    let mut game = new_game("my-game", "none");
    // by key, by name, and by the key a link turns out to be
    game.provided = vec![
        "soft:lib".to_owned(),
        "elsewhere".to_owned(),
        "soft:linked".to_owned(),
    ];
    pw.add_game(game).unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    let spec = ModSpec {
        source: "soft".to_owned(),
        id: "app".to_owned(),
        version: None,
    };
    pw.add_mod(&profile, spec, None, true).await.unwrap();

    let lock = pw.lock(&profile, false).await.unwrap();
    let left: Vec<&str> = lock.mods[0]
        .soft_dependencies
        .iter()
        .map(|d| d.label())
        .collect();
    assert_eq!(left, ["Extra"]);
    assert!(notices.0.lock().unwrap().is_empty(), "nothing to point out");
}

mod added_at_once;
mod keep;
mod play;
mod progress;
mod relocate;
mod search;
mod starting;
mod strays;

#[test]
fn checkpoints_undo_and_redo_any_change() {
    let tmp = tempfile::tempdir().unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .deployer(NoDeployer)
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "none")).unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    let mut loaded = pw.load_profile(&profile).unwrap();
    for name in ["a", "b"] {
        loaded.mods.push(ProfileMod {
            kind: None,
            name: name.to_owned(),
            source: "local".to_owned(),
            id: name.to_owned(),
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
        });
    }
    pw.save_profile(&profile, &loaded).unwrap();
    pw.add_folder(&profile, "Libs", &["b".to_owned()]).unwrap();
    let folders = || -> Vec<String> {
        let loaded = pw.load_profile(&profile).unwrap();
        loaded.folders.iter().map(|f| f.name.clone()).collect()
    };

    // nothing changed, nothing to undo
    let before = pw.checkpoint().unwrap();
    assert!(pw.edit_since(&before).unwrap().is_none());

    pw.remove_folder(&profile, "Libs").unwrap();
    let edit = pw.edit_since(&before).unwrap().unwrap();
    assert_eq!(
        edit.profiles().into_iter().collect::<Vec<_>>(),
        std::slice::from_ref(&profile)
    );
    assert!(folders().is_empty());
    pw.undo_edit(&edit).unwrap();
    assert_eq!(folders(), ["Libs"]);
    let loaded = pw.load_profile(&profile).unwrap();
    assert!(loaded.find("b").unwrap().folder.is_some());
    pw.redo_edit(&edit).unwrap();
    assert!(folders().is_empty());

    // a change made since in between isn't written over
    pw.undo_edit(&edit).unwrap();
    pw.rename_folder(&profile, "Libs", "Libraries").unwrap();
    let err = pw.redo_edit(&edit).unwrap_err();
    assert!(err.to_string().contains("changed since"), "{err}");
    assert_eq!(folders(), ["Libraries"]);

    // a profile a change made goes again when it's undone
    let before = pw.checkpoint().unwrap();
    let other = pw.create_profile("my-game", "other").unwrap();
    let edit = pw.edit_since(&before).unwrap().unwrap();
    pw.undo_edit(&edit).unwrap();
    assert!(pw.load_profile(&other).is_err());
    pw.redo_edit(&edit).unwrap();
    assert!(pw.load_profile(&other).is_ok());
}

#[tokio::test]
async fn copied_mods_keep_their_settings_and_folders() {
    let tmp = tempfile::tempdir().unwrap();
    let (pw, a, b) = two_profiles(tmp.path()).await;
    pw.add_folder(&a, "QOL", &["b".to_owned(), "c".to_owned()])
        .unwrap();
    pw.set_enabled(&a, "b", false).unwrap();
    pw.set_priority(&a, "c", 5).unwrap();
    pw.set_replaces(&a, "c", &["versioned:z".to_owned()])
        .unwrap();

    let names = ["a", "b", "c"].map(str::to_owned);
    let copied = pw.copy_mods(&a, &names, &b).unwrap();
    assert_eq!(copied.added, names);
    assert!(copied.already.is_empty());
    assert_eq!(mod_names(&pw, &b), ["d", "a", "b", "c"]);
    let loaded = pw.load_profile(&b).unwrap();
    let b_mod = loaded.find("b").unwrap();
    assert!(!b_mod.enabled);
    assert_eq!(loaded.folder_of(b_mod).unwrap().name, "QOL");
    let c_mod = loaded.find("c").unwrap();
    assert_eq!(
        (c_mod.priority, c_mod.replaces.as_slice()),
        (5, ["versioned:z".to_owned()].as_slice())
    );
    // the folder is b's own, not linked to a's
    assert!(loaded.includes.is_empty());
    assert_ne!(
        loaded.find_folder("QOL").unwrap().id,
        pw.load_profile(&a).unwrap().find_folder("QOL").unwrap().id
    );
    // a's left as it was
    assert_eq!(mod_names(&pw, &a), ["a", "b", "c"]);

    // again, they're all there already
    let again = pw.copy_mods(&a, &names, &b).unwrap();
    assert!(again.added.is_empty());
    assert_eq!(again.already, names);

    // a mod whose name another mod has gets its profile's after it, and
    // goes in the folder of the same name, ignoring case
    let c = pw.create_profile("my-game", "c").unwrap();
    let d = ModSpec {
        source: "versioned".to_owned(),
        id: "d".to_owned(),
        version: None,
    };
    pw.add_mod(&c, d, Some("c".to_owned()), true).await.unwrap();
    pw.add_folder(&c, "qol", &[]).unwrap();
    let copied = pw.copy_mods(&a, &["c".to_owned()], &c).unwrap();
    assert_eq!(copied.added, ["c (a)"]);
    let loaded = pw.load_profile(&c).unwrap();
    assert_eq!(loaded.folders.len(), 1);
    let c_mod = loaded.find("c (a)").unwrap();
    assert_eq!(
        (c_mod.source.as_str(), c_mod.id.as_str()),
        ("versioned", "c")
    );
    assert_eq!(loaded.folder_of(c_mod).unwrap().name, "qol");

    assert!(pw.copy_mods(&a, &["nope".to_owned()], &b).is_err());
}

/// Like [`Versioned`], but once `strict` is on, mods whose ids start with
/// `old-` have no version that fits, and `app` needs `old-lib`.
struct Unfitting {
    inner: Versioned,
    strict: std::sync::atomic::AtomicBool,
}

#[async_trait::async_trait]
impl Source for Unfitting {
    fn id(&self) -> &str {
        "deps"
    }

    async fn resolve(
        &self,
        ctx: &SourceContext<'_>,
        id: &str,
        requested: Option<&str>,
    ) -> Result<crate::source::ResolvedMod> {
        if self.strict.load(SeqCst) && id.starts_with("old-") {
            return Err(Error::no_fit(
                "deps",
                format!("{id} has no version for 1.0"),
            ));
        }
        let mut resolved = self.inner.resolve(ctx, id, requested).await?;
        if id == "app" {
            resolved.dependencies = vec![crate::source::Dependency {
                source: "deps".to_owned(),
                id: "old-lib".to_owned(),
                req: crate::source::VersionReq::Any,
            }];
        }
        Ok(resolved)
    }
}

#[tokio::test]
async fn locking_names_every_mod_with_no_version_that_fits() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("mods");
    fs::create_dir_all(&dir).unwrap();
    let source = std::sync::Arc::new(Unfitting {
        inner: Versioned {
            dir,
            version: std::sync::Mutex::new("1.0".to_owned()),
        },
        strict: false.into(),
    });
    struct Shared(std::sync::Arc<Unfitting>);
    #[async_trait::async_trait]
    impl Source for Shared {
        fn id(&self) -> &str {
            "deps"
        }
        async fn resolve(
            &self,
            ctx: &SourceContext<'_>,
            id: &str,
            requested: Option<&str>,
        ) -> Result<crate::source::ResolvedMod> {
            self.0.resolve(ctx, id, requested).await
        }
    }
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .source(Shared(source.clone()))
        .deployer(NoDeployer)
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "none")).unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    for id in ["good", "old-a", "app", "old-b"] {
        pw.add_mod(&profile, deps_spec(id), None, true)
            .await
            .unwrap();
    }
    source.strict.store(true, SeqCst);

    let err = pw.lock(&profile, false).await.unwrap_err();
    let blocker = err.blocker().expect("a blocker");
    assert_eq!(blocker.title, "3 mods have no version for this profile");
    assert!(
        blocker.detail.contains("• old-a has no version for 1.0\n"),
        "{}",
        blocker.detail
    );
    assert!(
        blocker
            .detail
            .contains("• old-lib has no version for 1.0 (needed by app)"),
        "{}",
        blocker.detail
    );
    // the game has nothing to pick, so removing them is all there is
    assert_eq!(
        blocker.fixes,
        [crate::fix::Fix::RemoveMods {
            names: vec!["old-a".to_owned(), "old-b".to_owned(), "app".to_owned()]
        }]
    );
    assert!(pw.load_lock(&profile).unwrap().is_none(), "nothing locked");

    // which they do
    let crate::fix::Fix::RemoveMods { names } = &blocker.fixes[0] else {
        unreachable!()
    };
    pw.remove_mods(&profile, names).unwrap();
    let lock = pw.lock(&profile, false).await.unwrap();
    assert_eq!(lock.mods.len(), 1);
}

#[tokio::test]
async fn a_mod_can_go_without_a_dependency_with_nothing_that_fits() {
    use crate::fix::{Fix, LeftOut};
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("mods");
    fs::create_dir_all(&dir).unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .source(Unfitting {
            inner: Versioned {
                dir,
                version: std::sync::Mutex::new("1.0".to_owned()),
            },
            strict: true.into(),
        })
        .deployer(NoDeployer)
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "none")).unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    pw.add_mod(&profile, deps_spec("app"), None, true)
        .await
        .unwrap();

    // app's source says it needs old-lib, which has nothing that fits
    let err = pw.lock(&profile, false).await.unwrap_err();
    let blocker = err.blocker().expect("a blocker");
    assert!(
        blocker.detail.contains("go without it"),
        "{}",
        blocker.detail
    );
    let go_without = Fix::GoWithout {
        left_out: vec![LeftOut {
            key: "deps:app".to_owned(),
            dependency_key: "deps:old-lib".to_owned(),
        }],
        mods: vec!["app".to_owned()],
    };
    assert_eq!(
        blocker.fixes,
        [
            go_without.clone(),
            Fix::RemoveMods {
                names: vec!["app".to_owned()]
            }
        ]
    );
    assert_eq!(
        go_without.command(None),
        "patchwork without deps:app deps:old-lib"
    );

    // going without it, app locks on its own, and lists it to put back
    pw.set_without(&profile, "deps:app", "deps:old-lib", true)
        .unwrap();
    let lock = pw.lock(&profile, false).await.unwrap();
    assert_eq!(lock.mods.len(), 1);
    let app = &lock.mods[0];
    assert!(app.dependencies.is_empty());
    assert_eq!(app.without, ["deps:old-lib"]);
    let loaded = pw.load_profile(&profile).unwrap();
    let soft = lock.soft_dependencies(&loaded, "deps:app", &Default::default());
    assert_eq!(soft.len(), 1);
    assert!(soft[0].left_out);
    assert_eq!(soft[0].dependency.key.as_deref(), Some("deps:old-lib"));

    // putting it back resolves app again, so it's needed again
    pw.set_without(&profile, "deps:app", "deps:old-lib", false)
        .unwrap();
    assert!(pw.load_profile(&profile).unwrap().without.is_empty());
    let err = pw.lock(&profile, false).await.unwrap_err();
    assert!(err.blocker().is_some());
}

/// Like [`Versioned`], but `app` says it doesn't work with `clash` at all,
/// or with `old` 1.0, and `clash` says the same of `app`.
struct WithIncompatible(std::sync::Arc<Versioned>);

#[async_trait::async_trait]
impl Source for WithIncompatible {
    fn id(&self) -> &str {
        "clashing"
    }

    async fn resolve(
        &self,
        ctx: &SourceContext<'_>,
        id: &str,
        requested: Option<&str>,
    ) -> Result<crate::source::ResolvedMod> {
        let mut resolved = self.0.resolve(ctx, id, requested).await?;
        let against = |id: &str, req| crate::source::Dependency {
            source: "clashing".to_owned(),
            id: id.to_owned(),
            req,
        };
        resolved.incompatible = match id {
            "app" => vec![
                against("clash", crate::source::VersionReq::Any),
                against("old", crate::source::VersionReq::Exact("1.0".to_owned())),
            ],
            "clash" => vec![against("app", crate::source::VersionReq::Any)],
            _ => Vec::new(),
        };
        Ok(resolved)
    }
}

#[tokio::test]
async fn incompatible_mods_are_issues() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("mods");
    fs::create_dir_all(&dir).unwrap();
    let source = std::sync::Arc::new(Versioned {
        dir,
        version: std::sync::Mutex::new("1.0".to_owned()),
    });
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .source(WithIncompatible(source.clone()))
        .deployer(NoDeployer)
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "none")).unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    for id in ["app", "clash", "old"] {
        let spec = ModSpec {
            source: "clashing".to_owned(),
            id: id.to_owned(),
            version: None,
        };
        pw.add_mod(&profile, spec, None, true).await.unwrap();
    }
    let lock = pw.lock(&profile, false).await.unwrap();
    let app = lock.mods.iter().find(|m| m.id == "app").unwrap();
    assert_eq!(app.incompatible.len(), 2);

    let clashes = |pw: &Patchwork| {
        pw.issues(&profile)
            .unwrap()
            .into_iter()
            .filter(|i| matches!(i.kind, IssueKind::IncompatibleMod { .. }))
            .collect::<Vec<_>>()
    };
    let found = clashes(&pw);
    // app and clash each name the other, but it's one issue
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(found[0].mods, ["app", "clash"]);
    assert_eq!(
        found[0].fix.as_ref().map(Fix::label).as_deref(),
        Some("Remove app")
    );
    assert_eq!(found[0].other_fixes.len(), 1);
    assert_eq!(found[1].mods, ["app", "old"]);
    assert!(
        found[1].message.contains("`old` 1.0"),
        "{}",
        found[1].message
    );

    // old 2.0 is fine
    *source.version.lock().unwrap() = "2.0".to_owned();
    pw.lock_updating(&profile, &["clashing:old".to_owned()])
        .await
        .unwrap();
    let found = clashes(&pw);
    assert_eq!(found.len(), 1, "{found:?}");

    // turned off, clash isn't deployed, so it's no trouble
    pw.set_enabled(&profile, "clash", false).unwrap();
    assert!(clashes(&pw).is_empty());
}

/// `a` needs `x`, `b` needs `y` and `x` says it doesn't work with `y`;
/// `c` needs `x` too.
struct ClashingDeps(std::sync::Arc<Versioned>);

#[async_trait::async_trait]
impl Source for ClashingDeps {
    fn id(&self) -> &str {
        "clashing"
    }

    async fn resolve(
        &self,
        ctx: &SourceContext<'_>,
        id: &str,
        requested: Option<&str>,
    ) -> Result<crate::source::ResolvedMod> {
        let mut resolved = self.0.resolve(ctx, id, requested).await?;
        let on = |id: &str| crate::source::Dependency {
            source: "clashing".to_owned(),
            id: id.to_owned(),
            req: crate::source::VersionReq::Any,
        };
        resolved.dependencies = match id {
            "a" | "c" => vec![on("x")],
            "b" => vec![on("y")],
            _ => Vec::new(),
        };
        if id == "x" {
            resolved.incompatible = vec![on("y")];
        }
        Ok(resolved)
    }
}

#[tokio::test]
async fn dependencies_can_be_turned_off_and_removed() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("mods");
    fs::create_dir_all(&dir).unwrap();
    let source = std::sync::Arc::new(Versioned {
        dir,
        version: std::sync::Mutex::new("1.0".to_owned()),
    });
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .source(ClashingDeps(source))
        .deployer(NoDeployer)
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "none")).unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    for id in ["a", "b", "c"] {
        let spec = ModSpec {
            source: "clashing".to_owned(),
            id: id.to_owned(),
            version: None,
        };
        pw.add_mod(&profile, spec, None, true).await.unwrap();
    }
    let lock = pw.lock(&profile, false).await.unwrap();
    let order = |pw: &Patchwork| -> Vec<String> {
        deploy_order(&pw.load_profile(&profile).unwrap(), &lock)
            .iter()
            .map(|m| m.id.clone())
            .collect()
    };
    assert_eq!(order(&pw), ["x", "a", "y", "b", "c"]);

    // two dependencies that clash are pointed out, with what needs them,
    // and can be turned off
    let issues = pw.issues(&profile).unwrap();
    let clash: Vec<_> = issues
        .iter()
        .filter(|i| matches!(i.kind, IssueKind::IncompatibleMod { .. }))
        .collect();
    assert_eq!(clash.len(), 1, "{issues:?}");
    assert_eq!(clash[0].mods, ["x", "y"]);
    assert!(
        clash[0].message.contains("`x` (needed by a and c)")
            && clash[0].message.contains("`y` (needed by b)"),
        "{}",
        clash[0].message
    );
    assert_eq!(
        clash[0].fix,
        Some(Fix::DisableDependency {
            key: "clashing:x".to_owned(),
            name: "x".to_owned()
        })
    );
    let others: Vec<String> = clash[0].other_fixes.iter().map(Fix::label).collect();
    assert_eq!(
        others,
        ["Turn off y", "Remove them", "Remove b"],
        "{:?}",
        clash[0].other_fixes
    );

    // the profile's own mods can't be turned off as dependencies
    assert!(
        pw.set_dependency_enabled(&profile, "clashing:a", false)
            .is_err()
    );
    assert!(pw.find_dependency(&profile, "a").unwrap().is_none());
    assert_eq!(
        pw.find_dependency(&profile, "y").unwrap().map(|m| m.key()),
        Some("clashing:y".to_owned())
    );

    // turned off, y isn't deployed, so there's no clash, but a notice
    // offers to turn it back on
    pw.set_dependency_enabled(&profile, "clashing:y", false)
        .unwrap();
    assert_eq!(order(&pw), ["x", "a", "b", "c"]);
    let issues = pw.issues(&profile).unwrap();
    assert!(
        !issues
            .iter()
            .any(|i| matches!(i.kind, IssueKind::IncompatibleMod { .. })),
        "{issues:?}"
    );
    let off: Vec<_> = issues
        .iter()
        .filter(|i| matches!(i.kind, IssueKind::DependencyOff { .. }))
        .collect();
    assert_eq!(off.len(), 1, "{issues:?}");
    assert_eq!(off[0].message, "`y` is turned off, though b needs it");
    assert_eq!(
        off[0].fix.as_ref().map(Fix::label).as_deref(),
        Some("Turn y back on")
    );
    let info = lock.dependency_info(&pw.load_profile(&profile).unwrap());
    let y = info.iter().find(|i| i.id == "y").unwrap();
    assert!(y.disabled && !y.in_use);
    pw.set_dependency_enabled(&profile, "clashing:y", true)
        .unwrap();
    assert_eq!(order(&pw), ["x", "a", "y", "b", "c"]);

    // removed, x isn't locked any more: a and c go without it
    let needers = pw.remove_dependency(&profile, "clashing:x").unwrap();
    assert_eq!(needers, ["a", "c"]);
    let lock = pw.lock(&profile, false).await.unwrap();
    assert!(!lock.mods.iter().any(|m| m.id == "x"));
    assert!(pw.remove_dependency(&profile, "clashing:x").is_err());
    let issues = pw.issues(&profile).unwrap();
    assert!(
        !issues
            .iter()
            .any(|i| matches!(i.kind, IssueKind::IncompatibleMod { .. })),
        "{issues:?}"
    );
}

/// Places each mod's files in a folder named after its kind (`none` for
/// mods with none).
struct ByKind;

impl Deployer for ByKind {
    fn kind(&self) -> &str {
        "by-kind"
    }

    fn plan(&self, _: &DeployContext<'_>, mods: &[InstalledMod]) -> Result<deploy::DesiredState> {
        let mut placements = Vec::new();
        for m in mods {
            for f in &m.files {
                let dir = m.kind.as_deref().unwrap_or("none");
                let rel = crate::relpath::RelPath::new(&format!("{dir}/{}", f.rel.as_str()))
                    .map_err(Error::invalid)?;
                placements.push(deploy::Placement {
                    dst: deploy::Dest::game(rel),
                    src: m.src(f),
                    mod_name: m.name.clone(),
                });
            }
        }
        Ok(deploy::DesiredState {
            placements,
            warnings: Vec::new(),
        })
    }
}

#[tokio::test]
async fn the_profile_can_say_what_kind_a_mod_is() {
    let tmp = tempfile::tempdir().unwrap();
    let pw = Patchwork::builder(Paths::rooted(&tmp.path().join("home")))
        .source(LocalFiles)
        .deployer(ByKind)
        .open()
        .unwrap();
    let mut game = new_game("my-game", "by-kind");
    game.kinds.insert(
        "pack".to_owned(),
        crate::game::KindDef {
            name: "Pack".to_owned(),
            description: None,
            plural: None,
        },
    );
    pw.add_game(game).unwrap();
    set_up_game(&pw, tmp.path());
    let profile = pw.create_profile("my-game", "default").unwrap();
    let file = tmp.path().join("Thing.txt");
    fs::write(&file, "thing").unwrap();
    pw.add_mod(&profile, local_spec(&file), None, true)
        .await
        .unwrap();
    pw.lock(&profile, false).await.unwrap();
    pw.apply(&pw.plan_deploy(&profile).await.unwrap()).unwrap();
    let game_dir = tmp.path().join("game");
    assert!(game_dir.join("none/Thing.txt").is_file());

    // only kinds the game has
    let err = pw
        .set_mod_kind(&profile, "Thing", Some("map".to_owned()))
        .unwrap_err();
    assert!(err.to_string().contains("it has pack"), "{err}");

    pw.set_mod_kind(&profile, "Thing", Some("pack".to_owned()))
        .unwrap();
    assert_eq!(
        pw.load_profile(&profile)
            .unwrap()
            .find("Thing")
            .unwrap()
            .kind
            .as_deref(),
        Some("pack")
    );
    // no relock needed, but it isn't deployed like that yet
    assert_eq!(pw.deploy_status(&profile).unwrap(), DeployStatus::Stale);
    pw.apply(&pw.plan_deploy(&profile).await.unwrap()).unwrap();
    assert!(game_dir.join("pack/Thing.txt").is_file());
    assert!(!game_dir.join("none/Thing.txt").exists());
    assert_eq!(pw.deploy_status(&profile).unwrap(), DeployStatus::Deployed);

    pw.set_mod_kind(&profile, "Thing", None).unwrap();
    pw.apply(&pw.plan_deploy(&profile).await.unwrap()).unwrap();
    assert!(game_dir.join("none/Thing.txt").is_file());
}

/// Has files reading `known` as version 1.0 of `k`, at `file`, and
/// files reading `moved` too, but resolves those somewhere else.
struct Identifies {
    file: PathBuf,
}

#[async_trait::async_trait]
impl Source for Identifies {
    fn id(&self) -> &str {
        "known"
    }

    async fn resolve(
        &self,
        _: &SourceContext<'_>,
        id: &str,
        version: Option<&str>,
    ) -> Result<crate::source::ResolvedMod> {
        let path = match id {
            "k" => self.file.clone(),
            _ => self.file.with_extension("other"),
        };
        Ok(crate::source::ResolvedMod {
            size: None,
            id: id.to_owned(),
            name: format!("Known {id}"),
            version: version.map(str::to_owned),
            artifact: ArtifactLocation::Path { path },
            format: ArtifactFormat::File,
            dependencies: Vec::new(),
            soft_dependencies: Vec::new(),
            incompatible: Default::default(),
            game_versions: None,
            env: Default::default(),
            kind: None,
        })
    }

    async fn identify(
        &self,
        _: &SourceContext<'_>,
        path: &Path,
    ) -> Result<Option<crate::source::Identified>> {
        let id = match fs::read_to_string(path).unwrap().as_str() {
            "known" => "k",
            "moved" => "m",
            _ => return Ok(None),
        };
        Ok(Some(crate::source::Identified {
            spec: ModSpec {
                source: "known".to_owned(),
                id: id.to_owned(),
                version: Some("1.0".to_owned()),
            },
            artifact: ArtifactLocation::Path {
                path: self.file.clone(),
            },
        }))
    }
}

#[tokio::test]
async fn local_files_a_source_has_are_added_from_it() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("k.jar");
    fs::write(&file, "known").unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .source(Identifies { file: file.clone() })
        .source(LocalFiles)
        .deployer(NoDeployer)
        .open()
        .unwrap();
    let mut game = new_game("my-game", "none");
    game.sources.insert("known".to_owned(), toml::Table::new());
    pw.add_game(game).unwrap();
    set_up_game(&pw, tmp.path());
    let profile = pw.create_profile("my-game", "default").unwrap();

    let mine = tmp.path().join("downloaded.jar");
    fs::write(&mine, "known").unwrap();
    let added = pw
        .add_mod(&profile, local_spec(&mine), None, true)
        .await
        .unwrap();
    assert_eq!(
        (
            added.source.as_str(),
            added.id.as_str(),
            added.version.as_deref()
        ),
        ("known", "k", Some("1.0"))
    );
    assert_eq!(added.name, "Known k");

    // resolving it gives another file, so it isn't the same one
    let moved = tmp.path().join("moved.jar");
    fs::write(&moved, "moved").unwrap();
    let added = pw
        .add_mod(&profile, local_spec(&moved), None, true)
        .await
        .unwrap();
    assert_eq!(added.source, "local");

    let other = tmp.path().join("other.jar");
    fs::write(&other, "other").unwrap();
    let added = pw
        .add_mod(&profile, local_spec(&other), None, true)
        .await
        .unwrap();
    assert_eq!(added.source, "local");
}

/// A source whose mods say when they were updated, and nothing else.
struct Dated;

#[async_trait::async_trait]
impl Source for Dated {
    fn id(&self) -> &str {
        "dated"
    }

    async fn resolve(
        &self,
        _: &SourceContext<'_>,
        _: &str,
        _: Option<&str>,
    ) -> Result<crate::source::ResolvedMod> {
        unreachable!()
    }

    fn list_sorts(&self) -> &[SortField] {
        &[SortField::Updated]
    }
}

#[test]
fn only_sorts_that_tell_the_mods_apart_are_offered() {
    let tmp = tempfile::tempdir().unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .source(Dated)
        .deployer(NoDeployer)
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "none")).unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    let profile_mod = |name: &str, source: &str| ProfileMod {
        kind: None,
        name: name.to_owned(),
        source: source.to_owned(),
        id: name.to_owned(),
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
    };
    let mut loaded = pw.load_profile(&profile).unwrap();
    loaded.mods.push(profile_mod("a", "local"));
    pw.save_profile(&profile, &loaded).unwrap();
    assert_eq!(pw.list_sorts(&profile).unwrap(), [SortField::Name]);

    loaded.mods.push(profile_mod("b", "dated"));
    pw.save_profile(&profile, &loaded).unwrap();
    assert_eq!(
        pw.list_sorts(&profile).unwrap(),
        [SortField::Name, SortField::Source, SortField::Updated]
    );

    // tags the user gave a mod count even if its source has none
    loaded.mods[0]
        .edits
        .set("tags", Some(FieldValue::List(vec!["library".to_owned()])))
        .unwrap();
    pw.save_profile(&profile, &loaded).unwrap();
    assert_eq!(
        pw.list_sorts(&profile).unwrap(),
        [
            SortField::Name,
            SortField::Source,
            SortField::Tags,
            SortField::Updated
        ]
    );
}

/// Config files of `key=value` lines beside something whose own
/// `key = value` lines (or, for a folder, those of its `defaults.txt`) are
/// the settings there are, with their defaults; the file only has the ones
/// changed, as Minecraft shader packs' settings files do.
struct BesideValues;

impl BesideValues {
    fn lines(text: &[u8], sep: &str) -> BTreeMap<String, i64> {
        std::str::from_utf8(text)
            .unwrap()
            .lines()
            .filter_map(|l| l.split_once(sep))
            .map(|(k, v)| (k.trim().to_owned(), v.trim().parse().unwrap()))
            .collect()
    }
}

impl crate::config::ConfigFormat for BesideValues {
    fn read(
        &self,
        ctx: &crate::config::ConfigContext<'_>,
        file: &[u8],
    ) -> Result<crate::config::Contents> {
        use crate::options::{Field, FieldKind, Group, GroupKind, Value};
        let beside = ctx.beside().expect("it's beside something");
        let defaults = match beside.is_folder() {
            true => beside.read("DEFAULTS.TXT")?,
            false => beside.read("")?,
        };
        let set = Self::lines(file, "=");
        let fields = Self::lines(&defaults, " = ")
            .into_iter()
            .map(|(id, default)| Field {
                title: id.clone(),
                description: None,
                kind: FieldKind::Int {
                    min: Some(0),
                    max: Some(10),
                    step: None,
                },
                value: Value::Int(set.get(&id).copied().unwrap_or(default)),
                default: Some(Value::Int(default)),
                id,
            })
            .collect();
        Ok(crate::config::Contents {
            title: None,
            groups: vec![Group {
                id: String::new(),
                title: "Settings".to_owned(),
                kind: GroupKind::Fields { fields },
                defaulted: true,
                within: Vec::new(),
                section: None,
            }],
            warnings: Vec::new(),
        })
    }

    fn write(
        &self,
        _: &crate::config::ConfigContext<'_>,
        file: &[u8],
        values: &[crate::options::Answer],
    ) -> Result<Vec<u8>> {
        let mut set = Self::lines(file, "=");
        for (k, v) in values.iter().flat_map(|a| &a.values) {
            let crate::options::Value::Int(v) = v else {
                panic!("{v:?}")
            };
            set.insert(k.clone(), *v);
        }
        Ok(set
            .iter()
            .map(|(k, v)| format!("{k}={v}\n"))
            .collect::<String>()
            .into_bytes())
    }

    fn new_file(&self) -> Option<Vec<u8>> {
        Some(Vec::new())
    }
}

struct BesideExtension;

impl Extension for BesideExtension {
    fn id(&self) -> &'static str {
        "test"
    }

    fn register(&self, ext: &mut crate::ext::Registrar<'_>) {
        ext.config_format("beside", BesideValues);
    }
}

#[tokio::test]
async fn config_files_beside_what_mods_deploy_have_settings_before_theyre_made() {
    use crate::deploy::Dest;
    use crate::options::{Answer, Value};

    let tmp = tempfile::tempdir().unwrap();
    let pack = tmp.path().join("mods/Pack");
    fs::create_dir_all(pack.join("shaderpacks")).unwrap();
    fs::write(pack.join("shaderpacks/pack.zip"), "speed = 1\nglow = 0\n").unwrap();
    let folder = tmp.path().join("mods/Folder");
    fs::create_dir_all(folder.join("shaderpacks/Folder")).unwrap();
    fs::write(folder.join("shaderpacks/Folder/defaults.txt"), "size = 3\n").unwrap();
    let pw = Patchwork::builder(Paths::rooted(&tmp.path().join("pw")))
        .source(LocalFiles)
        .deployer(AsPacked)
        .extension(BesideExtension)
        .open()
        .unwrap();
    let mut def = new_game("my-game", "as-packed");
    def.config = vec![
        toml::from_str(
            r#"beside = "shaderpacks/*"
files = "shaderpacks/{file}.txt"
format = "test.beside""#,
        )
        .unwrap(),
    ];
    pw.add_game(def).unwrap();
    let game = tmp.path().join("game");
    fs::create_dir_all(game.join("shaderpacks")).unwrap();
    // one left from a pack that isn't deployed isn't offered
    fs::write(game.join("shaderpacks/old.zip.txt"), "speed=2\n").unwrap();
    pw.set_game_path("my-game", &game).unwrap();
    let game = game.canonicalize().unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    for m in [&pack, &folder] {
        pw.add_mod(&profile, local_spec(m), None, true)
            .await
            .unwrap();
    }
    pw.lock(&profile, false).await.unwrap();
    let path: Dest = "shaderpacks/pack.zip.txt".parse().unwrap();
    let file = game.join("shaderpacks/pack.zip.txt");

    let files = pw.config_files(&profile).unwrap();
    let listed: Vec<_> = files
        .iter()
        .map(|f| (f.path.to_string(), f.owner.clone(), f.missing))
        .collect();
    assert_eq!(
        listed,
        [
            (
                "shaderpacks/Folder.txt".to_owned(),
                Some("Folder".to_owned()),
                false
            ),
            (
                "shaderpacks/pack.zip.txt".to_owned(),
                Some("Pack".to_owned()),
                false
            ),
        ]
    );
    let values = |path: &Dest| -> Vec<(String, Value)> {
        let view = pw.config_form(&profile, path, None).unwrap();
        view.form.pages[0].groups[0]
            .fields()
            .iter()
            .map(|f| (f.id.clone(), f.value.clone()))
            .collect()
    };
    assert_eq!(
        values(&"shaderpacks/folder.txt".parse().unwrap()),
        [("size".to_owned(), Value::Int(3))]
    );
    assert_eq!(
        values(&path),
        [
            ("glow".to_owned(), Value::Int(0)),
            ("speed".to_owned(), Value::Int(1))
        ]
    );

    // nothing changed, nothing written
    let plan = pw.plan_deploy(&profile).await.unwrap();
    assert!(plan.warnings.is_empty(), "{:?}", plan.warnings);
    pw.apply(&plan).unwrap();
    assert!(!file.exists());

    let set = |pairs: &[(&str, i64)]| {
        vec![Answer::values(
            "",
            pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), Value::Int(*v)))
                .collect(),
        )]
    };
    pw.set_config(
        &profile,
        &path,
        Some(&set(&[("speed", 5), ("glow", 0)])),
        None,
    )
    .unwrap();
    let plan = pw.plan_deploy(&profile).await.unwrap();
    assert!(plan.warnings.is_empty(), "{:?}", plan.warnings);
    pw.apply(&plan).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), "speed=5\n");

    // what's changed in game is kept, even a setting the file didn't have
    fs::write(&file, "speed=5\nglow=4\n").unwrap();
    assert_eq!(
        values(&path),
        [
            ("glow".to_owned(), Value::Int(4)),
            ("speed".to_owned(), Value::Int(5))
        ]
    );
    // and putting one back as it was takes it out of the file
    pw.set_config(
        &profile,
        &path,
        Some(&set(&[("speed", 1), ("glow", 4)])),
        None,
    )
    .unwrap();
    let plan = pw.plan_deploy(&profile).await.unwrap();
    assert!(plan.warnings.is_empty(), "{:?}", plan.warnings);
    pw.apply(&plan).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), "glow=4\n");

    // with the pack off, its settings stay in the profile, unapplied,
    // without a fuss
    pw.set_enabled(&profile, "Pack", false).unwrap();
    let plan = pw.plan_deploy(&profile).await.unwrap();
    assert!(plan.warnings.is_empty(), "{:?}", plan.warnings);
    pw.apply(&plan).unwrap();
    assert!(!file.exists());
    let files = pw.config_files(&profile).unwrap();
    let missing = files.iter().find(|f| f.path == path).unwrap();
    assert!(missing.missing && missing.edited);
    assert!(fs::read_to_string(game.join("shaderpacks/old.zip.txt")).unwrap() == "speed=2\n");
}

#[cfg(unix)]
#[test]
fn patchwork_makes_wine_prefixes() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .deployer(LoadOrder)
        .open()
        .unwrap();
    let mut def = new_game("my-game", "load-order");
    def.roots = toml::from_str(
        r#"
        [appdata]
        path = "{localappdata}/My Game"
        allow = ["plugins.txt"]
        "#,
    )
    .unwrap();
    pw.add_game(def).unwrap();
    let game = tmp.path().join("games/My Game");
    fs::create_dir_all(&game).unwrap();
    pw.set_game_path("my-game", &game).unwrap();

    // a game that isn't from Steam is offered a prefix of its own
    #[cfg(target_os = "linux")]
    {
        let profile = pw.create_profile("my-game", "default").unwrap();
        let err = tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(pw.plan_deploy(&profile))
            .unwrap_err();
        assert!(
            matches!(err.fix(), Some(Fix::MakePrefix { game, path: None, .. }) if game == "my-game"),
            "{err:?}"
        );
    }

    // a stand-in for Wine, which makes a 64-bit prefix as it's told
    let bin = tmp.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    let script = |name: &str, text: &str| {
        let path = bin.join(name);
        fs::write(&path, text).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    };
    let wine = script(
        "wine",
        "#!/bin/sh\n[ \"$1\" = wineboot ] && [ \"$WINEARCH\" = win64 ] && mkdir -p \"$WINEPREFIX/drive_c/users/me\"\n",
    );
    script("wineserver", "#!/bin/sh\n");
    let mut install = pw.game_install("my-game").unwrap().unwrap();
    install.runners.insert(
        "wine".to_owned(),
        toml::Table::from_iter([(
            "program".to_owned(),
            toml::Value::from(wine.display().to_string()),
        )]),
    );
    let install = pw.set_game_install("my-game", install).unwrap();

    // a prefix that isn't there yet is offered to be made
    let elsewhere = tmp.path().join("prefixes/elsewhere");
    let err = pw
        .set_game_install(
            "my-game",
            GameInstall {
                prefix: Some(elsewhere.clone()),
                ..install
            },
        )
        .unwrap_err();
    assert!(
        matches!(err.fix(), Some(Fix::MakePrefix { path: Some(p), .. }) if p == elsewhere),
        "{err:?}"
    );
    let made = pw.make_prefix("my-game", Some(&elsewhere)).unwrap();
    assert_eq!(made.prefix, Some(elsewhere.canonicalize().unwrap()));
    assert!(elsewhere.join("drive_c/users/me").is_dir());

    // or made in patchwork's own folder
    let made = pw.make_prefix("my-game", None).unwrap();
    let own = pw.own_prefix("my-game");
    assert!(own.join("drive_c/users").is_dir());
    assert_eq!(made.prefix, Some(own.canonicalize().unwrap()));

    // and a Wine that can't, says so
    script("wine", "#!/bin/sh\necho 'it went wrong' >&2\nexit 1\n");
    let err = pw
        .make_prefix("my-game", Some(&tmp.path().join("prefixes/bad")))
        .unwrap_err()
        .to_string();
    assert!(err.contains("it went wrong"), "{err}");
}

#[test]
fn a_tag_is_only_shown_or_hidden() {
    let tmp = tempfile::tempdir().unwrap();
    let pw = with_local_files(tmp.path());
    let profile = pw.create_profile("my-game", "default").unwrap();
    let tags = |list: &[&str]| list.iter().map(|t| (*t).to_owned()).collect::<Vec<_>>();
    pw.set_tag_filter(
        &profile,
        &tags(&["Magic", " magic ", "Library", ""]),
        &tags(&["library", "Tech"]),
    )
    .unwrap();
    let loaded = pw.load_profile(&profile).unwrap();
    assert_eq!(loaded.shown_tags, ["Magic"]);
    assert_eq!(loaded.hidden_tags, ["library", "Tech"]);

    // setting only the hidden ones leaves the shown ones be
    pw.set_hidden_tags(&profile, &[]).unwrap();
    let loaded = pw.load_profile(&profile).unwrap();
    assert_eq!(loaded.shown_tags, ["Magic"]);
    assert!(loaded.hidden_tags.is_empty());
}

#[test]
fn importing_over_a_profile_offers_to_update_it_or_use_a_free_name() {
    let profile = |game: &str, name: &str| {
        let p = Profile::new(game, name);
        (p.reference(), p)
    };
    let profiles = vec![
        profile("my-game", "Pack"),
        profile("my-game", "pack 2"),
        profile("other-game", "Pack 3"),
    ];
    let fixes = |existing: &Profile| {
        let error = import_clash(
            "m".to_owned(),
            "t".to_owned(),
            "d".to_owned(),
            existing,
            &profiles,
        );
        error.blocker().unwrap().fixes
    };
    // numbered past the names taken in its game, ignoring case
    assert_eq!(
        fixes(&profiles[0].1),
        vec![
            Fix::ImportReplacing {
                profile: "my-game/Pack".to_owned()
            },
            Fix::ImportAs {
                name: "Pack 3".to_owned()
            },
        ]
    );
    assert_eq!(fixes(&profiles[0].1)[0].label(), "Update Pack");
    // a name as long as can be makes room for the number
    let long = Profile::new("my-game", &"x".repeat(crate::profile::MAX_NAME));
    let Fix::ImportAs { name } = &fixes(&long)[1] else {
        panic!("no new name offered");
    };
    assert_eq!(name.chars().count(), crate::profile::MAX_NAME);
    assert!(name.ends_with(" 2"));
    profile_name(name).unwrap();
}

/// `app` and `tool` need `lib`; every mod has versions to pick from.
struct PinnableDeps(std::sync::Arc<Versioned>);

#[async_trait::async_trait]
impl Source for PinnableDeps {
    fn id(&self) -> &str {
        "pinnable"
    }

    async fn resolve(
        &self,
        ctx: &SourceContext<'_>,
        id: &str,
        requested: Option<&str>,
    ) -> Result<crate::source::ResolvedMod> {
        let mut resolved = self.0.resolve(ctx, id, requested).await?;
        if id != "lib" {
            resolved.dependencies = vec![crate::source::Dependency {
                source: "pinnable".to_owned(),
                id: "lib".to_owned(),
                req: crate::source::VersionReq::Any,
            }];
        }
        Ok(resolved)
    }

    fn lists_versions(&self) -> bool {
        true
    }
}

#[tokio::test]
async fn a_dependency_can_be_pinned_to_a_version() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("mods");
    fs::create_dir_all(&dir).unwrap();
    let source = std::sync::Arc::new(Versioned {
        dir,
        version: std::sync::Mutex::new("2.0".to_owned()),
    });
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .source(PinnableDeps(source.clone()))
        .deployer(NoDeployer)
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "none")).unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    for id in ["app", "tool"] {
        let spec = ModSpec {
            source: "pinnable".to_owned(),
            id: id.to_owned(),
            version: None,
        };
        pw.add_mod(&profile, spec, None, true).await.unwrap();
    }
    let lib = |lock: &Lockfile| {
        let lib = lock.mods.iter().find(|m| m.id == "lib").unwrap();
        (lib.version.clone().unwrap(), lib.requested.clone())
    };
    let lock = pw.lock(&profile, false).await.unwrap();
    assert_eq!(lib(&lock), ("2.0".to_owned(), None));

    // pinned, it's locked at that version for everything that needs it,
    // even once a newer one's out
    pw.set_dependency_version(&profile, "pinnable:lib", Some("1.0".to_owned()))
        .unwrap();
    *source.version.lock().unwrap() = "3.0".to_owned();
    let lock = pw.lock(&profile, false).await.unwrap();
    assert_eq!(lib(&lock), ("1.0".to_owned(), Some("1.0".to_owned())));
    assert_eq!(lock.mods.iter().filter(|m| m.id == "lib").count(), 1);
    let lock = pw.lock(&profile, true).await.unwrap();
    assert_eq!(lib(&lock).0, "1.0");

    // a mod of the profile's own, or one that isn't locked, can't be
    // pinned as a dependency
    assert!(
        pw.set_dependency_version(&profile, "pinnable:app", Some("1.0".to_owned()))
            .is_err()
    );
    assert!(
        pw.set_dependency_version(&profile, "pinnable:nope", Some("1.0".to_owned()))
            .is_err()
    );

    // the pin goes along when the profile's synced
    let loaded = pw.load_profile(&profile).unwrap();
    let synced = crate::sync::from_entries(&crate::sync::to_entries(&loaded, Some(&lock))).unwrap();
    assert_eq!(
        synced.profile.dependency_version("pinnable:lib"),
        Some("1.0")
    );

    // unpinned, it follows the newest again
    pw.set_dependency_version(&profile, "pinnable:lib", None)
        .unwrap();
    assert!(
        pw.load_profile(&profile)
            .unwrap()
            .dependency_versions
            .is_empty()
    );
    let lock = pw.lock(&profile, false).await.unwrap();
    assert_eq!(lib(&lock), ("3.0".to_owned(), None));

    // added to the profile, its own version wins over a pin left behind
    pw.set_dependency_version(&profile, "pinnable:lib", Some("1.0".to_owned()))
        .unwrap();
    let spec = ModSpec {
        source: "pinnable".to_owned(),
        id: "lib".to_owned(),
        version: Some("2.0".to_owned()),
    };
    pw.add_mod(&profile, spec, None, true).await.unwrap();
    let lock = pw.lock(&profile, false).await.unwrap();
    assert_eq!(lib(&lock).0, "2.0");
}

/// A source a game added by hand can use, if it's told the game's number.
struct Numbered;

#[async_trait::async_trait]
impl Source for Numbered {
    fn id(&self) -> &str {
        "numbered"
    }

    fn game_settings(&self) -> Option<Vec<crate::settings::SettingSpec>> {
        Some(vec![crate::settings::SettingSpec::new(
            "game",
            "Game",
            crate::settings::SettingKind::Number,
        )])
    }

    async fn resolve(
        &self,
        _: &SourceContext<'_>,
        _: &str,
        _: Option<&str>,
    ) -> Result<crate::source::ResolvedMod> {
        unreachable!()
    }
}

#[test]
fn games_added_by_hand_get_their_sources_settings() {
    let tmp = tempfile::tempdir().unwrap();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .source(Numbered)
        .source(Keyed)
        .open()
        .unwrap();
    let offered: Vec<_> = pw.game_sources().iter().map(|(id, ..)| *id).collect();
    assert_eq!(
        offered,
        ["numbered"],
        "only sources that say what they need"
    );

    let typed = |game: &str| BTreeMap::from([("game".to_owned(), game.to_owned())]);
    let config = pw.game_source_config("numbered", &typed(" 6460 ")).unwrap();
    assert_eq!(config["game"].as_integer(), Some(6460));
    pw.game_source_config("numbered", &typed("celeste"))
        .unwrap_err();
    pw.game_source_config("numbered", &BTreeMap::new())
        .unwrap_err();
    pw.game_source_config("keyed", &BTreeMap::new())
        .unwrap_err();
}

#[tokio::test]
async fn a_profile_can_add_a_dependency_a_mods_source_doesnt_list() {
    let tmp = tempfile::tempdir().unwrap();
    let (pw, _) = dependencies_game(tmp.path());
    let profile = pw.create_profile("my-game", "default").unwrap();
    for id in ["other", "lib"] {
        pw.add_mod(&profile, deps_spec(id), None, true)
            .await
            .unwrap();
    }
    pw.lock(&profile, false).await.unwrap();

    // `other`'s source lists nothing, `lib`'s lists `base` already
    let keys = ["deps:other".to_owned(), "deps:lib".to_owned()];
    pw.set_with(&profile, &keys, "deps:base", true).unwrap();
    let lock = pw.lock(&profile, false).await.unwrap();
    let find = |lock: &crate::lock::Lockfile, name: &str| {
        lock.mods.iter().find(|m| m.name == name).cloned()
    };
    let other = find(&lock, "other").unwrap();
    assert_eq!(other.dependencies, ["deps:base"]);
    assert_eq!(other.added, ["deps:base"]);
    assert!(find(&lock, "lib").unwrap().added.is_empty());
    let loaded = pw.load_profile(&profile).unwrap();
    let base = lock
        .dependency_info(&loaded)
        .into_iter()
        .find(|d| d.key == "deps:base")
        .unwrap();
    assert_eq!(base.added_to, ["other"]);
    assert_eq!(base.needed_by.len(), 2);

    // removing it takes it off `other`, and `lib` goes without it
    pw.remove_dependency(&profile, "deps:base").unwrap();
    let loaded = pw.load_profile(&profile).unwrap();
    assert!(!loaded.with.contains_key("deps:other"));
    assert!(loaded.without["deps:lib"].contains("deps:base"));
    let lock = pw.lock(&profile, false).await.unwrap();
    assert!(find(&lock, "base").is_none());
    assert!(find(&lock, "other").unwrap().dependencies.is_empty());
}

#[tokio::test]
async fn mods_found_for_what_a_profiles_files_need_are_kept() {
    use super::needed::{Candidate, fit_env};
    use crate::check::Problem;
    use crate::fix::Fix;

    let tmp = tempfile::tempdir().unwrap();
    let (pw, _) = dependencies_game(tmp.path());
    let profile = pw.create_profile("my-game", "default").unwrap();
    pw.add_mod(&profile, deps_spec("other"), None, true)
        .await
        .unwrap();
    pw.lock(&profile, false).await.unwrap();
    let env = pw.env_of(&pw.load_profile(&profile).unwrap()).unwrap();
    let needing = |id: &str| {
        let mut issue = Issue::check("x", "x.needs", Problem::error("needs it").needing(id));
        issue.fix = Some(Fix::AddNeeded {
            id: id.to_owned(),
            mods: vec!["other".to_owned()],
            found: None,
        });
        issue
    };
    let base = Candidate {
        source: "deps".to_owned(),
        id: "base".to_owned(),
        name: "Base".to_owned(),
    };
    pw.record_needed(
        &profile,
        fit_env(env.as_ref()),
        [
            ("base_lib".to_owned(), Some(base)),
            ("nowhere_lib".to_owned(), None),
        ],
        &BTreeMap::new(),
        None,
    )
    .unwrap();

    // what was found is named, what wasn't is searched for
    let mut issues = vec![
        needing("base_lib"),
        needing("nowhere_lib"),
        needing("new_lib"),
    ];
    pw.with_needed_found(&profile, env.as_ref(), &mut issues)
        .unwrap();
    let Some(Fix::AddNeeded {
        found: Some(found), ..
    }) = &issues[0].fix
    else {
        panic!("{:?}", issues[0].fix);
    };
    assert_eq!((found.id.as_str(), found.name.as_str()), ("base", "Base"));
    assert_eq!(
        issues[0].fix.as_ref().unwrap().label(),
        format!("Add Base from {}", found.source_name)
    );
    assert_eq!(
        issues[1].fix,
        Some(Fix::SearchMods {
            text: "nowhere lib".to_owned()
        })
    );
    assert!(matches!(
        issues[2].fix,
        Some(Fix::AddNeeded { found: None, .. })
    ));

    // running on something else, it's looked for again
    let other_env = crate::environment::GameEnv {
        version: Some("other".to_owned()),
        ..Default::default()
    };
    assert!(
        pw.needed_found(&profile, Some(&other_env))
            .unwrap()
            .is_empty()
    );

    // adding it adds what was found, as a dependency of what needs it
    let added = pw
        .add_needed(&profile, "base_lib", &["other".to_owned()])
        .await
        .unwrap();
    assert_eq!(added.id, "base");
    let loaded = pw.load_profile(&profile).unwrap();
    assert!(loaded.with["deps:other"].contains("deps:base"));
}

/// Says each mod goes by the ids in `0`, by its `id`.
struct GoesBy(BTreeMap<&'static str, &'static [&'static str]>);

impl crate::check::Check for GoesBy {
    fn check(
        &self,
        _: &crate::check::CheckContext<'_>,
        _: &[InstalledMod],
    ) -> Vec<crate::check::Problem> {
        Vec::new()
    }

    fn ids(&self, mods: &[InstalledMod]) -> Vec<(usize, Vec<String>)> {
        mods.iter()
            .enumerate()
            .filter_map(|(i, m)| {
                let ids = self.0.get(m.id.as_str())?;
                Some((i, ids.iter().map(|id| (*id).to_owned()).collect()))
            })
            .collect()
    }
}

#[tokio::test]
async fn mods_seen_going_by_an_id_are_found_by_it() {
    let tmp = tempfile::tempdir().unwrap();
    let (pw, _) = dependencies_game(tmp.path());
    let profile = pw.create_profile("my-game", "default").unwrap();
    pw.add_mod(&profile, deps_spec("other"), None, true)
        .await
        .unwrap();
    let installed = |source: &str, id: &str, name: &str| InstalledMod {
        name: name.to_owned(),
        source: source.to_owned(),
        id: id.to_owned(),
        version: None,
        hash: ContentHash::of(id.as_bytes()),
        files: Vec::new(),
        kind: None,
        ext: Default::default(),
    };
    let check = GoesBy(BTreeMap::from([
        ("base", &["config_api", "config_api_provided"][..]),
        ("mine", &["config_api"][..]),
    ]));
    // seen in another profile's files, under a name that says nothing of
    // the id; a local mod isn't remembered
    pw.learn_ids(
        "my-game",
        &check,
        &[
            installed("deps", "base", "Base"),
            installed(super::local::LOCAL, "mine", "Mine"),
        ],
    );
    let known = pw.known_ids("my-game");
    assert_eq!(known.len(), 2);
    assert_eq!(known["config_api"].len(), 1);
    assert_eq!(known["config_api"][0].name, "Base");

    // seeing it again changes nothing, and a new name is taken
    let file = pw.known_ids_file("my-game");
    let before = fs::read_to_string(&file).unwrap();
    pw.learn_ids("my-game", &check, &[installed("deps", "base", "Base")]);
    assert_eq!(fs::read_to_string(&file).unwrap(), before);
    pw.learn_ids("my-game", &check, &[installed("deps", "base", "Base API")]);
    assert_eq!(pw.known_ids("my-game")["config_api"][0].name, "Base API");

    // so it's what's added for that id, though no search finds it
    let added = pw
        .add_needed(&profile, "config_api", &["other".to_owned()])
        .await
        .unwrap();
    assert_eq!((added.source.as_str(), added.id.as_str()), ("deps", "base"));
    let loaded = pw.load_profile(&profile).unwrap();
    assert!(loaded.with["deps:other"].contains("deps:base"));
}

#[test]
fn ids_found_as_nothing_remember_what_was_tried() {
    let tmp = tempfile::tempdir().unwrap();
    let (pw, _) = dependencies_game(tmp.path());
    let profile = pw.create_profile("my-game", "default").unwrap();
    let tried = BTreeMap::from([(
        "gone".to_owned(),
        std::collections::BTreeSet::from(["deps:old".to_owned()]),
    )]);
    pw.record_needed(&profile, None, [("gone".to_owned(), None)], &tried, None)
        .unwrap();
    let (found, was_tried) = pw.needed_looked(&profile, None).unwrap();
    assert_eq!(found["gone"], None);
    assert_eq!(was_tried, tried);
    // once it's found, what was tried is forgotten
    let base = super::needed::Candidate {
        source: "deps".to_owned(),
        id: "base".to_owned(),
        name: "Base".to_owned(),
    };
    pw.record_needed(
        &profile,
        None,
        [("gone".to_owned(), Some(base))],
        &BTreeMap::new(),
        None,
    )
    .unwrap();
    assert!(pw.needed_looked(&profile, None).unwrap().1.is_empty());
}
