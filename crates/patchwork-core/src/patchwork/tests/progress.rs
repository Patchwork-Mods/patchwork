//! How far locking has got, as `Event::Progress` reports it.

use crate::event::{Progress, Stage};
use crate::source::Dependency;
use crate::source::VersionReq;

use super::*;

/// Resolves `a` to need `b`, and `b` to need `c`, each with a file of
/// `BODY` served at its own URL.
struct Chain(HashMap<String, String>);

const BODY: &[u8] = b"mod bytes";

#[async_trait::async_trait]
impl Source for Chain {
    fn id(&self) -> &str {
        "chain"
    }

    async fn resolve(
        &self,
        _: &SourceContext<'_>,
        id: &str,
        _: Option<&str>,
    ) -> Result<crate::source::ResolvedMod> {
        let needs = match id {
            "a" => Some("b"),
            "b" => Some("c"),
            _ => None,
        };
        Ok(crate::source::ResolvedMod {
            size: Some(BODY.len() as u64),
            id: id.to_owned(),
            name: id.to_owned(),
            version: Some("1.0".to_owned()),
            artifact: ArtifactLocation::Url {
                url: self.0[id].clone(),
            },
            format: ArtifactFormat::File,
            dependencies: needs
                .map(|id| Dependency {
                    source: "chain".to_owned(),
                    id: id.to_owned(),
                    req: VersionReq::Any,
                })
                .into_iter()
                .collect(),
            soft_dependencies: Vec::new(),
            incompatible: Vec::new(),
            game_versions: None,
            env: Default::default(),
            kind: None,
        })
    }
}

/// Keeps every event about progress or downloads, in order.
#[derive(Clone, Default)]
struct Seen(Arc<std::sync::Mutex<Vec<Event>>>);

impl crate::event::Reporter for Seen {
    fn report(&self, event: Event) {
        if matches!(event, Event::Progress(_) | Event::Downloading { .. }) {
            self.0.lock().unwrap().push(event);
        }
    }
}

#[tokio::test]
async fn locking_knows_what_it_downloads_before_it_starts() {
    let tmp = tempfile::tempdir().unwrap();
    let seen = Seen::default();
    let urls = ["a", "b", "c"]
        .into_iter()
        .map(|id| (id.to_owned(), serve_once("200 OK", BODY)))
        .collect();
    let pw = Patchwork::builder(Paths::rooted(tmp.path()))
        .source(Chain(urls))
        .deployer(NoDeployer)
        .reporter(seen.clone())
        .open()
        .unwrap();
    pw.add_game(new_game("my-game", "none")).unwrap();
    let profile = pw.create_profile("my-game", "default").unwrap();
    let spec = ModSpec {
        source: "chain".to_owned(),
        id: "a".to_owned(),
        version: None,
    };
    pw.add_mod(&profile, spec, None, true).await.unwrap();
    seen.0.lock().unwrap().clear();

    let lock = pw.lock(&profile, false).await.unwrap();
    assert_eq!(lock.mods.len(), 3);
    let events = seen.0.lock().unwrap().clone();
    let progress = |stage| {
        events.iter().filter_map(move |e| match e {
            Event::Progress(p) if p.stage == stage => Some(p.clone()),
            _ => None,
        })
    };
    let at = |wanted: &dyn Fn(&Event) -> bool| events.iter().position(wanted).unwrap();

    // every dependency is found before anything downloads
    let resolved = progress(Stage::Resolving).next_back().unwrap();
    assert_eq!((resolved.done, resolved.total), (3, 3), "{events:?}");
    let first_download = at(&|e| matches!(e, Event::Downloading { .. }));
    let last_resolving = events
        .iter()
        .rposition(|e| matches!(e, Event::Progress(p) if p.stage == Stage::Resolving))
        .unwrap();
    assert!(last_resolving < first_download, "{events:?}");

    // and the download stage says how much there is from the start, and
    // never changes it
    let downloading: Vec<Progress> = progress(Stage::Downloading).collect();
    let size = 3 * BODY.len() as u64;
    assert_eq!(
        downloading[0],
        Progress::new(Stage::Downloading, 3, Some(size))
    );
    assert!(
        at(&|e| matches!(e, Event::Progress(p) if p.stage == Stage::Downloading)) < first_download
    );
    assert!(
        downloading
            .iter()
            .all(|p| p.total == 3 && p.total_bytes == Some(size)),
        "{downloading:?}"
    );
    let last = downloading.last().unwrap();
    assert_eq!((last.done, last.bytes), (3, size), "{downloading:?}");
}
