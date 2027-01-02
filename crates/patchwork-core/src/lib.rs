//! The core of patchwork: game definitions, profiles, lockfiles, the content
//! store and the deploy engine.
//!
//! Sources and deployers are plugged in through the [`source::Source`] and
//! [`deploy::Deployer`] traits. Neither is allowed to touch the filesystem
//! directly: sources describe where an artifact lives and the host fetches it,
//! and deployers describe where files should end up and the host places them.
//! That boundary is what will let sandboxed (WASM) plugins slot in later.
//!
//! Ways of sharing profiles (zips, URL lists, mod manager codes) plug in
//! through [`share::ProfileFormat`].
//!
//! All of these come bundled in [`ext::Extension`]s, each usually for one
//! game or family of games, which also get somewhere to keep state in
//! profiles that core saves, syncs and versions for them.

pub mod account;
pub mod action;
pub mod cancel;
pub mod capture;
pub mod changelog;
pub mod check;
pub mod compat;
pub mod config;
pub mod conflicts;
pub mod deploy;
pub mod downloads;
pub mod edits;
pub mod environment;
pub mod error;
pub mod event;
pub mod ext;
pub mod fix;
pub mod follow;
pub mod fsutil;
pub mod game;
pub mod game_setup;
pub mod hash;
pub mod i18n;
pub mod issue;
pub mod keep;
pub mod launch;
pub mod links;
pub mod list;
pub mod locate;
pub mod lock;
pub mod matching;
pub mod migration_note;
pub mod net;
pub mod options;
pub mod order;
pub mod packaging;
pub mod paths;
pub mod personal;
pub mod profile;
pub mod provided;
pub mod provision;
pub mod registry;
pub mod relpath;
pub mod running;
pub mod search;
pub mod sent;
pub mod set;
pub mod settings;
pub mod share;
pub mod source;
pub mod starting;
pub mod store;
pub mod sync;
pub mod synced;
pub mod update;
mod vdf;
pub mod version;
pub mod versions;
pub mod worker;

mod builtin;
mod patchwork;

use std::sync::LazyLock;
use std::time::Duration;

pub use error::{Error, Result};
pub use patchwork::{
    AfterPlay, AvailableUpdate, Builder, Captured, Change, ChangedInGame, Checkpoint,
    ConfigFileInfo, ConfigSet, ConfigView, Copied, DataMove, DeployStatus, Detected, Edit, EnvMove,
    FoundPack, FoundUpdates, GameInstall, GameSetupStatus, GameStatus, GameStopped, GameUpdate,
    HISTORY_LIMIT, HistoryEntry, ImportOptions, Imported, InstanceContents, KnownSummary,
    KnownVersions, LaunchedAt, ListInfo, Lookup, MigrationOutcome, MigrationPlan, ModAction,
    ModMigration, ModOptionsInfo, ModOptionsView, ModOptionsWarnings, ModSettings, Movable,
    MoveProgress, NeededAdded, NewProfileAxis, NewProfileValues, OptionalFolder, PLAY_GRACE,
    Patchwork, ProfileChange, ProfileRunner, Provisioned, Readiness, Received, Replacement,
    ReplacementCheck, SaveTo, SentFileView, SentSettingView, SentState, SentView, SetUp,
    SharedSetting, StartingFiles, StoreCleanup, SyncApplied, SyncOverview, SyncedFile, ToolRan,
    UpdateFailure, Updated, played_targets,
};

/// The HTTP client every request shares, so connections to a host are kept
/// alive and reused rather than set up again (DNS, TCP, TLS) for each one.
pub fn http() -> &'static reqwest::Client {
    // Some APIs (Modrinth's) ask clients to say who they are, and may block
    // ones that don't.
    static CLIENT: LazyLock<reqwest::Client> = LazyLock::new(|| {
        reqwest::Client::builder()
            .user_agent(concat!(
                "patchwork-mods/patchwork/",
                env!("CARGO_PKG_VERSION"),
                " (https://github.com/patchwork-mods/patchwork)"
            ))
            // to notice the internet going
            .dns_resolver(std::sync::Arc::new(net::Resolver))
            .build()
            .expect("the HTTP client's settings are valid")
    });
    &CLIENT
}

/// Whether `response` is a web page rather than a file, going by its
/// `Content-Type`. Links to a folder, a mod's page or a sign-in page give
/// one of these where a file was wanted.
pub fn is_web_page(response: &reqwest::Response) -> bool {
    response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|t| t.to_str().ok())
        .is_some_and(|t| {
            let t = t.trim_start().to_ascii_lowercase();
            t.starts_with("text/html") || t.starts_with("application/xhtml+xml")
        })
}

/// GETs `url` with the shared [`http`] client. If the server says it's
/// getting too many requests (as Thunderstore does when a big profile is
/// locked), waits as long as it asks, or a little longer each time, and tries
/// again before giving up.
pub async fn http_get(url: impl reqwest::IntoUrl) -> reqwest::Result<reqwest::Response> {
    http_get_with(url, |request| request).await
}

/// [`http_get`], with `build` adding to the request, such as headers.
pub(crate) async fn http_get_with(
    url: impl reqwest::IntoUrl,
    build: impl Fn(reqwest::RequestBuilder) -> reqwest::RequestBuilder,
) -> reqwest::Result<reqwest::Response> {
    const RETRIES: u32 = 5;
    let url = url.into_url()?;
    let mut attempt = 0;
    loop {
        let response = build(http().get(url.clone())).send().await?;
        if response.status() != reqwest::StatusCode::TOO_MANY_REQUESTS || attempt == RETRIES {
            return Ok(response);
        }
        let wait = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok()?.parse().ok())
            .map(Duration::from_secs)
            .unwrap_or(Duration::from_secs(1 << attempt))
            .min(Duration::from_secs(30));
        tokio::time::sleep(wait).await;
        attempt += 1;
    }
}
