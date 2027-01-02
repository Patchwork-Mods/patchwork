// Don't open a console window alongside the app on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

/// Formats one of the GUI's own messages (`gui.ftl`, which the window's
/// scripts use too), like `patchwork_core::tr!`.
macro_rules! tr {
    ($($t:tt)*) => { patchwork_core::tr!(in $crate::i18n::GUI; $($t)*) };
}

mod accounts;
mod activity;
mod blockers;
mod changelog;
mod cli;
mod daemon;
mod details;
mod download_watch;
mod extensions;
mod i18n;
mod keep;
mod links;
mod locations;
mod network;
mod opening;
mod play;
mod prefs;
mod selfupdate;
mod setup;
mod snapshots;
mod sync;
mod theme_files;
mod theme_options;
mod theme_watch;
mod themes;
mod undo;
mod versions;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Display;
use std::sync::Mutex;

use base64::prelude::*;
use patchwork_core::account::AccountGroup;
use patchwork_core::action::{ActionInfo, ActionReport};
use patchwork_core::cancel::Cancel;
use patchwork_core::compat::GameVersions;
use patchwork_core::conflicts::ModConflicts;
use patchwork_core::deploy::{Check, DeployOp, DeployPlan, DeployTarget, Dest, RootOrigin};
use patchwork_core::downloads::DownloadRecord;
use patchwork_core::edits::{self, FieldInfo, FieldValue};
use patchwork_core::environment::GameEnv;
use patchwork_core::event::{Event, Reporter, Silent, Stage};
use patchwork_core::fix::SetsThen;
use patchwork_core::follow::Follows;
use patchwork_core::game::{DeployerSpec, GameDef, LinkMethod};
use patchwork_core::issue::Issue;
use patchwork_core::keep::{KeepRecord, KeepUpToDate};
use patchwork_core::launch::{self, LaunchOption, Via};
use patchwork_core::list::{List, ListEntry};
use patchwork_core::locate::Locator;
use patchwork_core::lock::{DependencyInfo, Lockfile, SoftDependencyInfo, mod_key};
use patchwork_core::matching::{self, ModText};
use patchwork_core::options::Answer;
use patchwork_core::order::{self, SortKey};
use patchwork_core::paths::Paths;
use patchwork_core::profile::{Folder, Profile, ProfileMod, ProfileRef};
use patchwork_core::search::{
    Category, HiddenMods, ModSummary, SearchPage, SearchQuery, SearchSort,
};
use patchwork_core::sent::{CodeStyle, SentFile, SentSettings};
use patchwork_core::set::{FolderSource, OtherFolder};
use patchwork_core::settings::{Origin, SettingState};
use patchwork_core::source::{FileChoice, ModSpec, PendingDownload, SourceFile};
use patchwork_core::versions::Channel;
use patchwork_core::{
    ConfigFileInfo, ConfigView, DeployStatus, GameInstall, HistoryEntry, ImportOptions, ListInfo,
    ModOptionsInfo, ModOptionsView, ModOptionsWarnings, Patchwork, Received, SentView,
};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::blockers::CmdError;

/// Commands fail with a message for the UI to show, or with something in
/// the way that the user can clear; see blockers.rs.
type CmdResult<T> = Result<T, CmdError>;

/// `e` for the window: its message, and its blocker when it's a core error
/// that has one (see blockers.rs).
fn msg(e: impl Display + 'static) -> CmdError {
    CmdError::from_display(&e)
}

/// [`msg`] for commands that lock `profile`. When locking is waiting on
/// mods the user has to download themselves, the window is sent them as
/// `patchwork://pending` ([`Pending`]) to work through, which opens
/// Activity, and the error says it's `waiting` rather than failed.
fn lock_msg<'a>(
    handle: &'a AppHandle,
    profile: &ProfileRef,
) -> impl Fn(patchwork_core::Error) -> CmdError + 'a {
    let profile = profile.to_string();
    move |e| match e {
        patchwork_core::Error::NeedsDownload(downloads) => {
            let message = tr!("needs-download", count = downloads.len());
            let pending = Pending {
                profile: profile.clone(),
                downloads,
                queued: false,
            };
            let _ = handle.emit("patchwork://pending", pending);
            CmdError {
                waiting: true,
                ..message.into()
            }
        }
        e => CmdError::from_core(&e),
    }
}

/// Locks `profile` after a change the user made, with the updates queued
/// (`Patchwork::update_mods`) and `keys` moving to their newest versions:
/// a mod whose new file has to be downloaded from the browser stays as
/// it is meanwhile, and is queued for deploying to download. The window is
/// sent what's queued as `patchwork://pending` without opening Activity.
async fn lock_queueing(
    handle: &AppHandle,
    pw: &Patchwork,
    profile: &ProfileRef,
    keys: &[String],
) -> CmdResult<Lockfile> {
    let updated = pw
        .update_mods(profile, keys)
        .await
        .map_err(lock_msg(handle, profile))?;
    // even with none, so the window forgets what was
    let pending = Pending {
        profile: profile.to_string(),
        downloads: updated.waiting,
        queued: true,
    };
    let _ = handle.emit("patchwork://pending", pending);
    Ok(updated.lock)
}

/// Everything a profile is waiting on the user to download, sent as
/// `patchwork://pending`.
#[derive(Clone, Serialize)]
struct Pending {
    /// The profile's id.
    profile: String,
    downloads: Vec<patchwork_core::source::PendingDownload>,
    /// Whether they're for updates being queued, which wait for a deploy
    /// to be downloaded rather than opening Activity now.
    queued: bool,
}

struct App {
    pw: Patchwork,
    /// The plan from the last `plan_undeploy`, waiting for the user to
    /// confirm it with `apply_plan`.
    plan: Mutex<Option<DeployPlan>>,
    /// Calls off the deploy or undeploy that's running, if there is one;
    /// see `cancel_job`.
    job: Mutex<Option<Cancel>>,
    /// Held while a deploy, an undeploy or a pass keeping profiles up to
    /// date runs (see [`Job`]), so they take turns at the game's files.
    jobs: tokio::sync::Mutex<()>,
    details: details::Details,
    /// What an update has to wait for. Commands that write to games or
    /// download hold a guard from it while they run.
    work: selfupdate::Work,
    sync: sync::Sync,
    daemon: daemon::Daemon,
    /// What the main window's changes did, to undo them; see undo.rs.
    undo: undo::Undo,
    signing_in: accounts::SigningIn,
    /// Watches the browser's downloads folder for what's waiting on it.
    download_watch: download_watch::DownloadWatch,
    /// Installed extensions: what was loaded, and one being installed.
    extensions: extensions::Extensions,
}

/// Forwards core progress to the window as `patchwork://event`.
struct Emit(AppHandle);

impl Reporter for Emit {
    fn report(&self, event: Event) {
        let event = match event {
            Event::Resolving { name } => UiEvent::Resolving { name },
            Event::Fetching { name } => UiEvent::Fetching { name },
            Event::Downloading {
                name,
                downloaded,
                total,
            } => UiEvent::Downloading {
                name,
                downloaded,
                total,
            },
            Event::Downloaded { name, error } => UiEvent::Downloaded { name, error },
            Event::Building { step } => UiEvent::Building { step },
            Event::Progress(p) => UiEvent::Progress {
                stage: match p.stage {
                    Stage::Resolving => "resolving",
                    Stage::Downloading => "downloading",
                    Stage::GameFiles => "gameFiles",
                    Stage::SetUp => "setUp",
                    Stage::Applying => "applying",
                },
                done: p.done,
                total: p.total,
                bytes: p.bytes,
                total_bytes: p.total_bytes,
                waiting: p.waiting,
                failed: p.failed,
            },
            Event::Applying(op) => UiEvent::Applying(op.into()),
            Event::Warning(message) => UiEvent::Warning { message },
            Event::MaybeNeeded {
                profile,
                name,
                missing,
            } => UiEvent::MaybeNeeded {
                profile,
                name,
                missing,
            },
        };
        // Nothing useful to do if the window's gone.
        let _ = self.0.emit("patchwork://event", event);
    }
}

#[derive(Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum UiEvent {
    Resolving {
        name: String,
    },
    Fetching {
        name: String,
    },
    Downloading {
        name: String,
        downloaded: u64,
        total: Option<u64>,
    },
    Downloaded {
        name: String,
        error: Option<String>,
    },
    Building {
        step: String,
    },
    /// How far a stage of a job has got; see progress.js.
    #[serde(rename_all = "camelCase")]
    Progress {
        stage: &'static str,
        done: usize,
        total: usize,
        bytes: u64,
        total_bytes: Option<u64>,
        waiting: usize,
        failed: usize,
    },
    Applying(UiOp),
    Warning {
        message: String,
    },
    MaybeNeeded {
        profile: String,
        name: String,
        missing: Vec<String>,
    },
}

#[derive(Clone, Serialize)]
#[serde(tag = "op", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum UiOp {
    Remove { dst: String },
    Backup { dst: String },
    Place { dst: String, mod_name: String },
}

impl From<DeployOp> for UiOp {
    fn from(op: DeployOp) -> Self {
        match op {
            DeployOp::Remove { dst } => UiOp::Remove {
                dst: dst.to_string(),
            },
            DeployOp::Backup { dst } => UiOp::Backup {
                dst: dst.to_string(),
            },
            DeployOp::Place { dst, mod_name, .. } => UiOp::Place {
                dst: dst.to_string(),
                mod_name,
            },
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Overview {
    games: Vec<GameInfo>,
    profiles: Vec<ProfileInfo>,
    current: Option<String>,
    /// The profile last used for each game, by game id.
    last_profiles: BTreeMap<String, String>,
    /// Games pinned to the top of the game picker, by id; see `gui.toml`.
    favorites: BTreeSet<String>,
    /// How each game's profiles are ordered, by game id; a game that isn't
    /// here is by name. `profiles` are in that order already.
    profile_sorts: BTreeMap<String, themes::ProfileSort>,
    /// Shared rule sets a new game's deployer can use.
    rulesets: Vec<String>,
    warnings: Vec<String>,
    /// What turns on keeping profiles up to date in the background, if
    /// some are set to be and it's off, so their cards can say they're
    /// only kept up to date while the app's open.
    background: Option<patchwork_core::fix::Blocker>,
    /// Whether this computer is linked to the user's others, so every
    /// profile is synced with them unless it's been stopped: the sidebar
    /// then marks the ones that aren't.
    devices_linked: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GameInfo {
    id: String,
    name: String,
    install: Option<String>,
    /// Whether `install` is set but isn't a folder any more, as when the
    /// game's been uninstalled or is on a drive that isn't plugged in.
    missing: bool,
    /// Whether the user's signed in to an account for it, for games
    /// patchwork sets up and starts itself (Minecraft), which have no
    /// install folder to find: signing in counts as having the game.
    signed_in: bool,
    /// Whether new profiles get folders of their own (instances), so the
    /// game's folder isn't needed to start one.
    own_folders: bool,
    /// Where the definition came from, e.g. `builtin` or `builtin + user`.
    origin: String,
    /// Whether its support is a work in progress (see `GameDef::wip`), so
    /// its card is marked as such.
    wip: bool,
    /// What's missing or untested about it, if its definition says.
    wip_note: Option<String>,
    /// Something an `<img>` can load: the definition's URL, or a local
    /// image file inlined as a data URL, since the webview can't read paths.
    image: Option<String>,
    /// A wide picture, as `image` is: the definition's `banner`, or Steam's
    /// wide cover. The window uses it only if it loads.
    banner: Option<String>,
    /// The sources mods for it can be searched on, for the Add mods tab,
    /// which works without a profile.
    search_sources: Vec<String>,
    /// The sources that could search for its mods once they're set up (an
    /// API key given, say), which searches leave out meanwhile; the Add
    /// mods tab offers to set them up.
    unready_sources: Vec<String>,
    /// The orders each of `search_sources` can sort its results in.
    search_sorts: SearchSorts,
    /// Which of `search_sources` have wide pictures rather than square
    /// icons, so the window can shape mods' covers to fit (see `coverShape`
    /// in mods.js).
    wide_image_sources: Vec<String>,
    /// The kinds of mod one can be said to be (see `GameDef::kinds`), for
    /// the mod Edit dialog's Kind picker.
    kinds: Vec<UiKind>,
    /// The kinds of mod listed apart, each on a tab of its own, in order
    /// (see `GameDef::tabs`); empty to list them all on one.
    tabs: Vec<String>,
}

#[derive(Serialize)]
struct UiKind {
    id: String,
    name: String,
    /// What more than one is called, for its tab.
    plural: String,
    description: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProfileInfo {
    id: String,
    label: String,
    game: String,
    name: String,
    mods: usize,
    /// How many of its mods follow the latest version and have a newer one
    /// out, as far as the versions fetched so far go: what the Update
    /// button would count (see `markUpdates` in `deploy.js`).
    updates: usize,
    /// `"follow"` if this computer only follows it, `"people"` if it's
    /// synced with people other than the user, `"sync"` if it's only kept
    /// in step with the user's own computers (as far as is known).
    sync: Option<&'static str>,
    /// What it runs with, like `fabric · 1.21.1`: its picks for the game's
    /// `[env]` axes that go in the summary (`setupSummary` in `setup.js`).
    summary: String,
    /// The game version it's on, if the game has a `version` axis that goes
    /// in the summary: what the collapsed sidebar shows under its short
    /// name.
    version: Option<String>,
    /// How many of its mods are of each kind, by kind id; `""` for mods of
    /// no kind. Kinds are as the mods list says (`kindOf` in `kinds.js`).
    kinds: BTreeMap<String, usize>,
    /// When its game was last started from patchwork, in seconds since the
    /// Unix epoch.
    played: Option<u64>,
    /// How it's kept up to date on this computer (see `keep.rs`).
    keep: KeepUpToDate,
    /// What the last pass that kept it up to date came to, while it's kept
    /// up to date.
    #[serde(skip_serializing_if = "Option::is_none")]
    keep_record: Option<KeepRecord>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProfileDetail {
    id: String,
    label: String,
    game: String,
    name: String,
    mods: Vec<UiMod>,
    /// Every locked mod and replaced dependency, with what needs it, for
    /// the Mods tab's Dependencies section. Empty until it's locked.
    dependencies: Vec<UiDependency>,
    /// Mods with any of these tags go in the Mods tab's hidden section.
    hidden_tags: Vec<String>,
    /// When there are any, mods with none of these go there too.
    shown_tags: Vec<String>,
    /// The least stable versions its mods move to, unless a mod says
    /// otherwise; see [`patchwork_core::versions`].
    channel: Channel,
    /// Groups of mods, the profile's own then the linked folders of the
    /// shared sets it includes; each mod's `folder` says which it's in.
    folders: Vec<UiFolder>,
    /// The game's ordered lists (see [`patchwork_core::list`]), each on a
    /// tab of its own.
    lists: Vec<ListInfo>,
    /// Whether the game has config files, for the Config tab.
    has_config: bool,
    /// What extensions offer to run for the game (see
    /// [`patchwork_core::action`]); those about a list are on its tab.
    actions: Vec<ActionInfo>,
    /// Everything worth warning about, from [`Patchwork::issues`].
    issues: Vec<Issue>,
    /// Whether this computer only follows it, so the mods added here go
    /// in its personal layer and none can be moved in or out of it.
    following: bool,
    /// Whether it's synced with other computers or people, so its mods
    /// can be kept personal (see [`patchwork_core::personal`]).
    synced: bool,
    /// Whether this computer is linked to the person's others, which its
    /// personal mods go to.
    devices_linked: bool,
    /// Where the profile is deployed to, if that's been set up: the game's
    /// folder, or its instance (which always is).
    install: Option<String>,
    /// Files patchwork has deployed for this profile's game, if it's this
    /// profile that's deployed.
    deployed_files: Option<usize>,
    /// Files patchwork has deployed to the game, whichever profile they're
    /// from, so it can offer to undeploy them.
    game_files: usize,
    /// Whether deploying would change anything, so the button can say so.
    deploy_status: DeployStatus,
    /// The mods (as `<source>:<id>`) whose updates are queued until their
    /// files are downloaded from the browser, which deploying asks for
    /// (see `Patchwork::update_mods`).
    waiting_updates: Vec<String>,
    /// What the user has said its mods don't need, though their files say
    /// they do: by the mod's `<source>:<id>`, the ids the game knows them
    /// by. See [`patchwork_core::profile::Profile::not_needed`].
    not_needed: BTreeMap<String, BTreeSet<String>>,
    /// The mods (as `<source>:<id>`) to lock it for in the background, so
    /// its game's checks see them before it's deployed (see
    /// [`lock_ahead`]).
    to_lock_ahead: Vec<String>,
    /// The id of the profile deployed to this one's target instead of it,
    /// if another is, so the header can name it.
    deployed_profile: Option<String>,
    /// Whether the profile has changed since it was last deployed, so it
    /// can be reverted.
    has_changes: bool,
    /// The Steam beta branch the game is on, like `experimental`, if it's
    /// on one; shown beside the profile's name.
    steam_branch: Option<String>,
    /// The ways the game can be started, for the Play button; none until
    /// it's known where it's installed.
    launch_options: Vec<LaunchOption>,
    /// The accounts the game is started signed in to, when patchwork
    /// starts it itself, so Play can say who the user will play as.
    accounts: Option<AccountGroup>,
    /// Whether Play's menu offers to start the game without mods: only
    /// for a profile deployed to the game's own folder, which undeploying
    /// empties.
    can_play_vanilla: bool,
    /// Whether the game's set to have mods only while it's played from
    /// patchwork, for the profile's folder: Play deploys it, and takes it
    /// back out once the game's exited.
    play_only: bool,
    /// Whether what's deployed now is only for a play, and comes out once
    /// the game's exited.
    for_play: bool,
    /// What it picks about the game it runs, where it's deployed to, and
    /// so on, for the profile settings dialog.
    setup: setup::ProfileSetup,
}

/// A folder of the profile's mods, as the Mods tab shows it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UiFolder {
    #[serde(flatten)]
    folder: Folder,
    /// Whether it's a shared set's linked folder: what's in it is the
    /// set's, so changing that changes every profile that includes it.
    linked: bool,
    /// For a linked folder, the other profiles that include its set, by
    /// name (they're all the same game's).
    also_in: Vec<String>,
    /// Whether it's the profile's personal layer (see
    /// [`patchwork_core::personal`]): a linked folder whose mods stay on
    /// this person's computers.
    personal: bool,
    /// Whether it's a shared set's linked folder that the profile includes
    /// personally, so it's only on this person's computers too.
    personal_set: bool,
    /// For a linked folder, the synced profiles (this one too) that have
    /// it for everyone, by name: changing what's in it changes it for
    /// everyone they're synced with.
    synced_in: Vec<String>,
}

pub use versions::{UiVersion, VersionLabels, ui_versions};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UiMod {
    #[serde(flatten)]
    profile: ProfileMod,
    /// `<source>:<id>`, which events about the mod name it by.
    key: String,
    /// What to show for its id; see [`patchwork_core::Patchwork::display_id`].
    shown_id: String,
    /// The version in the lockfile, if it's been locked.
    locked: Option<String>,
    /// Which versions of the game its source says the locked version works
    /// with, if it says; the profile's `game_versions` overrides it.
    source_game_versions: Option<GameVersions>,
    /// What kind of mod its source says the locked version is, if it says;
    /// the profile's `kind` overrides it.
    source_kind: Option<String>,
    /// Whether the mod's source has versions to pick from.
    versioned: bool,
    /// Its versions as last fetched, newest first, if they ever have been.
    /// `refresh_details` fetches them again once they're stale.
    versions: Option<Vec<UiVersion>>,
    /// The channel it follows: its own `channel`, or else the profile's.
    effective_channel: Channel,
    /// What a search would show for it (picture, summary, ...), as last
    /// fetched. The same goes for it as for `versions`.
    summary: Option<ModSummary>,
    /// The newer version it could move to, going by `versions`; see
    /// [`Patchwork::known_update`]. The UI's update notes and Update button
    /// go by this rather than working it out themselves.
    update: Option<String>,
    /// The choices to make about it, like a FOMOD installer's options.
    /// Only known once it's been downloaded.
    options: Vec<ModOptionsInfo>,
    /// Its place in the load order, which differs from its place in the
    /// profile once mods have priorities; see [`order::load_order`].
    load_index: usize,
    /// What it lists that it may not need, and whether the profile has
    /// each; empty until it's locked.
    soft_dependencies: Vec<UiSoftDependency>,
    /// Whether the user follows it, to be told about its new versions (see
    /// [`patchwork_core::follow`]).
    followed: bool,
    /// Whether it's locked but its file isn't here yet (a synced profile's
    /// mod that has to be downloaded from the browser, say), which
    /// deploying downloads first; see [`Patchwork::not_downloaded`].
    not_downloaded: bool,
}

/// A soft dependency of a profile's mod; see [`Lockfile::soft_dependencies`].
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UiSoftDependency {
    #[serde(flatten)]
    info: SoftDependencyInfo,
    /// What a search would show for it, as last fetched, for ones the
    /// source doesn't name.
    summary: Option<ModSummary>,
}

/// A locked mod or a replaced dependency; see [`Lockfile::dependency_info`].
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UiDependency {
    #[serde(flatten)]
    info: DependencyInfo,
    /// What a search would show for it, as last fetched.
    summary: Option<ModSummary>,
    /// Whether its source has versions to pick from, so it can be pinned.
    versioned: bool,
    /// Its versions as last fetched, newest first, like [`UiMod::versions`].
    versions: Option<Vec<UiVersion>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PlanSummary {
    ops: Vec<UiOp>,
    unchanged: usize,
    warnings: Vec<String>,
}

impl PlanSummary {
    fn of(plan: &DeployPlan) -> Self {
        PlanSummary {
            ops: plan.ops.iter().cloned().map(UiOp::from).collect(),
            unchanged: plan.unchanged,
            warnings: plan.warnings.clone(),
        }
    }
}

/// The orders each search source can sort its results in, by source id.
type SearchSorts = BTreeMap<String, Vec<SearchSort>>;

/// The sources `game`'s mods can be searched on, and the orders each sorts by.
fn search_sources(pw: &Patchwork, game: &str) -> CmdResult<(Vec<String>, SearchSorts)> {
    let sources: Vec<String> = pw
        .search_sources(game)
        .map_err(msg)?
        .into_iter()
        .map(str::to_owned)
        .collect();
    let sorts = sources
        .iter()
        .map(|s| Ok((s.clone(), pw.search_sorts(s).map_err(msg)?.to_vec())))
        .collect::<CmdResult<_>>()?;
    Ok((sources, sorts))
}

fn profile_ref(id: &str) -> CmdResult<ProfileRef> {
    id.parse().map_err(msg)
}

/// Async, like the other commands that opening a game or going back to the
/// games calls, so that working them out doesn't hold up the window.
#[tauri::command]
async fn overview(app: State<'_, App>) -> CmdResult<Overview> {
    let pw = &app.pw;
    // Picks up definitions dropped into the registry folders by hand.
    pw.reload_registry().map_err(msg)?;
    let registry = pw.registry();
    let games = registry
        .games()
        .filter(|entry| !entry.value.hidden)
        .map(|entry| {
            let game = &entry.value;
            let (search_sources, search_sorts) = search_sources(pw, &game.id)?;
            let wide_image_sources = search_sources
                .iter()
                .filter(|s| pw.wide_images(s).unwrap_or(false))
                .cloned()
                .collect();
            let install = pw.game_install(&game.id).map_err(msg)?.map(|i| i.path);
            Ok(GameInfo {
                id: game.id.clone(),
                name: game.name.clone(),
                missing: install.as_ref().is_some_and(|p| !p.is_dir()),
                // an unreadable accounts file shows up when signing in
                signed_in: pw
                    .sign_in_ext(game)
                    .and_then(|ext| pw.accounts(ext).ok())
                    .is_some_and(|accounts| !accounts.is_empty()),
                install: install.map(|p| p.display().to_string()),
                own_folders: game.instances.as_ref().is_some_and(|i| i.default),
                origin: entry.origins(),
                wip: game.wip.is_on(),
                wip_note: game.wip.note().map(str::to_owned),
                image: match &game.image {
                    Some(image) => image_src(image),
                    None => game.detect.steam.first().map(|&app| steam_capsule(app)),
                },
                banner: match &game.banner {
                    Some(banner) => image_src(banner),
                    None => game.detect.steam.first().map(|&app| steam_wide_cover(app)),
                },
                search_sources,
                unready_sources: pw
                    .unready_search_sources(&game.id)
                    .map_err(msg)?
                    .into_iter()
                    .map(str::to_owned)
                    .collect(),
                search_sorts,
                wide_image_sources,
                kinds: game
                    .kinds
                    .keys()
                    .map(|id| UiKind {
                        id: id.clone(),
                        name: game.kind_name(id).unwrap_or_default(),
                        plural: game.kind_plural(id).unwrap_or_default(),
                        description: game.kind_description(id),
                    })
                    .collect(),
                tabs: game.tabs.clone(),
            })
        })
        .collect::<CmdResult<_>>()?;
    let mut warnings: Vec<String> = registry
        .problems
        .iter()
        .map(|p| format!("skipped registry entry: {p}"))
        .collect();
    let synced = patchwork_sync::synced_profiles(&pw.paths().sync()).unwrap_or_else(|e| {
        warnings.push(format!("couldn't read which profiles are synced: {e:#}"));
        Vec::new()
    });
    let played = pw.last_played().unwrap_or_else(|e| {
        warnings.push(format!("couldn't read when profiles were played: {e:#}"));
        BTreeMap::new()
    });
    let mut profiles: Vec<ProfileInfo> = pw
        .profiles()
        .map_err(msg)?
        .into_iter()
        .map(|(r, p)| {
            let sync = synced.iter().find(|s| s.profile == r.uuid).map(|s| {
                match (s.writable, s.with_others) {
                    (false, _) => "follow",
                    (true, true) => "people",
                    (true, false) => "sync",
                }
            });
            let played = played.get(&r).copied();
            profile_info(pw, r, p, sync, played)
        })
        .collect();
    let prefs = themes::GuiPrefs::load(&pw.paths().config).unwrap_or_else(|e| {
        warnings.push(e);
        themes::GuiPrefs::default()
    });
    sort_profiles(&mut profiles, &prefs.profile_order);
    let favorites = prefs.favorites;
    Ok(Overview {
        devices_linked: patchwork_sync::devices_linked(&pw.paths().sync()).unwrap_or(false),
        background: background_off(pw).map(patchwork_daemon::autodeploy::background_blocker),
        games,
        profiles,
        current: pw.current_profile().map_err(msg)?.map(|r| r.to_string()),
        last_profiles: pw
            .last_profiles()
            .map_err(msg)?
            .into_iter()
            .map(|(game, p)| (game, p.to_string()))
            .collect(),
        favorites,
        profile_sorts: prefs
            .profile_order
            .iter()
            .map(|(game, order)| (game.clone(), order.sort))
            .collect(),
        rulesets: registry.data_ids("rulesets").map(str::to_owned).collect(),
        warnings,
    })
}

/// Puts each game's profiles in the order picked for it (see
/// [`themes::ProfileOrder`]), games apart (their order among each other
/// doesn't matter: the window lists one game's at a time).
fn sort_profiles(profiles: &mut [ProfileInfo], orders: &BTreeMap<String, themes::ProfileOrder>) {
    use themes::ProfileSort;
    let by_name = |a: &ProfileInfo, b: &ProfileInfo| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.name.cmp(&b.name))
    };
    profiles.sort_by(|a, b| {
        a.game.cmp(&b.game).then_with(|| {
            let Some(order) = orders.get(&a.game) else {
                return by_name(a, b);
            };
            match order.sort {
                ProfileSort::Name => by_name(a, b),
                // newest first, never played last
                ProfileSort::Played => b.played.cmp(&a.played).then_with(|| by_name(a, b)),
                ProfileSort::Manual => {
                    let at = |p: &ProfileInfo| {
                        order
                            .ids
                            .iter()
                            .position(|id| *id == p.id)
                            .unwrap_or(usize::MAX)
                    };
                    at(a).cmp(&at(b)).then_with(|| by_name(a, b))
                }
            }
        })
    });
}

/// Steam's portrait library art for an app, used for games with no `image`.
/// If Steam has none, the image fails to load and the card shows initials.
fn steam_capsule(app: u32) -> String {
    format!(
        "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/{app}/library_600x900.jpg"
    )
}

/// Steam's wide cover for an app (its header art, logo and all), used for
/// games with no `banner`. If Steam has none, the window goes without.
fn steam_wide_cover(app: u32) -> String {
    format!("https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/{app}/header.jpg")
}

/// Turns a game's `image` or `banner` into something the webview can show, or `None` if
/// it's a file that can't be read, so the card falls back to initials.
fn image_src(image: &str) -> Option<String> {
    if image.contains("://") || image.starts_with("data:") {
        return Some(image.to_owned());
    }
    let path = std::path::Path::new(image);
    let mime = match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "avif" => "image/avif",
        "svg" => "image/svg+xml",
        _ => return None,
    };
    let bytes = std::fs::read(path).ok()?;
    Some(format!(
        "data:{mime};base64,{}",
        BASE64_STANDARD.encode(bytes)
    ))
}

/// `summary`, as [`Patchwork::mod_summary`] gave it for `m`, made ready to
/// show: a picture the user picked from this computer is read in, since the
/// window can't load files itself.
pub(crate) fn shown_summary(m: &ProfileMod, summary: Option<ModSummary>) -> Option<ModSummary> {
    let mut summary = summary?;
    let picked = edits::mod_field("picture").and_then(|f| m.edits.get(f));
    if picked.is_some() {
        summary.icon_url = summary.icon_url.as_deref().and_then(image_src);
    }
    Some(summary)
}

/// Whether the system's color picker can be used. On Linux the webview's
/// is GTK's color chooser, which aborts the whole app when GTK's settings
/// schema for it isn't installed (as on NixOS without a wrapper), so this
/// looks for the schema where GLib does; the page uses its own picker
/// without it.
/// Shows the window, which starts hidden so that it doesn't show blank and
/// unstyled while the page loads. The page calls this once its first screen
/// is drawn; see app.js.
#[tauri::command]
fn ready(window: tauri::WebviewWindow) {
    let _ = window.show();
}

/// How long to wait for the page to say it's [`ready`] before showing the
/// window anyway, so a page that fails to start still shows something.
const READY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

#[tauri::command]
fn bench_enabled() -> Option<String> {
    std::env::var("PATCHWORK_BENCH").ok()
}

#[tauri::command]
fn bench_log(line: String) {
    eprintln!("{line}");
}

/// The drag bench (ui/zzbench.js) moves a real profile's mods around, so
/// while it runs the commands that would save their order refuse to.
fn bench_refuses(command: &str) -> CmdResult<()> {
    if std::env::var("PATCHWORK_BENCH").is_ok_and(|b| b.starts_with("drag")) {
        eprintln!("HOVER blocked {command}: the drag bench doesn't save anything");
        return Err(format!("the drag bench doesn't run {command}").into());
    }
    Ok(())
}

/// Whether the desktop asks for dark windows, from the settings portal
/// (`org.freedesktop.appearance color-scheme`), or None where there's no
/// portal or no preference. WebKitGTK's `prefers-color-scheme` only goes by
/// the GTK 3 theme, which often stays light when the desktop is dark (and
/// Tauri's `setTheme(null)` turns GTK's own dark preference off), so the page
/// asks here first. Changes come as `patchwork://system-dark`; see
/// [`watch_system_dark`].
#[tauri::command]
async fn system_dark() -> Option<bool> {
    #[cfg(target_os = "linux")]
    {
        let settings = ashpd::desktop::settings::Settings::new().await.ok()?;
        dark(settings.color_scheme().await.ok()?)
    }
    #[cfg(not(target_os = "linux"))]
    None
}

#[cfg(target_os = "linux")]
fn dark(scheme: ashpd::desktop::settings::ColorScheme) -> Option<bool> {
    use ashpd::desktop::settings::ColorScheme;
    match scheme {
        ColorScheme::PreferDark => Some(true),
        ColorScheme::PreferLight => Some(false),
        ColorScheme::NoPreference => None,
    }
}

/// Sends `patchwork://system-dark` each time the desktop's preference
/// changes (see [`system_dark`]).
fn watch_system_dark(handle: AppHandle) {
    #[cfg(target_os = "linux")]
    tauri::async_runtime::spawn(async move {
        use futures_util::StreamExt;
        let Ok(settings) = ashpd::desktop::settings::Settings::new().await else {
            return;
        };
        let Ok(changes) = settings.receive_color_scheme_changed().await else {
            return;
        };
        let mut changes = std::pin::pin!(changes);
        while let Some(scheme) = changes.next().await {
            let _ = handle.emit("patchwork://system-dark", dark(scheme));
        }
    });
    #[cfg(not(target_os = "linux"))]
    let _ = handle;
}

#[tauri::command]
fn native_color_picker() -> bool {
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        const SCHEMA: &[u8] = b"org.gtk.Settings.ColorChooser";
        let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
        let mut dirs: Vec<std::path::PathBuf> = var("GSETTINGS_SCHEMA_DIR")
            .map(|v| std::env::split_paths(&v).collect())
            .unwrap_or_default();
        let data_home = var("XDG_DATA_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|| var("HOME").map(|h| std::path::PathBuf::from(h).join(".local/share")));
        let data_dirs =
            var("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into());
        dirs.extend(
            data_home
                .into_iter()
                .chain(std::env::split_paths(&data_dirs))
                .map(|d| d.join("glib-2.0/schemas")),
        );
        dirs.iter().any(|d| {
            std::fs::read(d.join("gschemas.compiled"))
                .is_ok_and(|bytes| bytes.windows(SCHEMA.len()).any(|w| w == SCHEMA))
        })
    }
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    true
}

/// Everything about mod `name` that can be changed (see
/// [`patchwork_core::edits`]), for its Edit dialog.
#[tauri::command]
fn mod_fields(app: State<'_, App>, id: String, name: String) -> CmdResult<Vec<FieldInfo>> {
    app.pw.mod_fields(&profile_ref(&id)?, &name).map_err(msg)
}

/// What a game's Edit dialog shows: everything about it that can be
/// changed (see [`patchwork_core::edits::game`]).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GameFields {
    fields: Vec<FieldInfo>,
    /// Whether the user added the game themselves, so there's no definition
    /// for its fields to go back to.
    added: bool,
}

#[tauri::command]
fn game_fields(app: State<'_, App>, game: String) -> CmdResult<GameFields> {
    let mut fields = app.pw.game_fields(&game).map_err(msg)?;
    let registry = app.pw.registry();
    let added = registry.game_before_user(&game).is_none();
    // what the game picker shows when the definition has no picture
    let steam = registry
        .game_before_user(&game)
        .and_then(|_| registry.game(&game).ok())
        .and_then(|e| e.value.detect.steam.first().copied());
    if let Some(app_id) = steam
        && let Some(picture) = fields
            .iter_mut()
            .find(|f| f.kind == patchwork_core::edits::FieldKind::Picture && f.source.is_none())
    {
        picture.source = Some(FieldValue::Text(steam_capsule(app_id)));
    }
    Ok(GameFields { fields, added })
}

/// Changes fields of game `game` by id, in the user's own file for it;
/// `null` goes back to what its definition says.
#[tauri::command]
fn set_game_edits(
    app: State<'_, App>,
    game: String,
    changes: BTreeMap<String, Option<FieldValue>>,
) -> CmdResult<()> {
    app.pw.set_game_edits(&game, changes).map_err(msg)
}

/// A picture on this computer, as something the window can show, for the
/// Edit dialog to preview one before it's saved. `None` if it can't be read
/// or isn't a picture.
#[tauri::command]
fn picture_preview(path: String) -> Option<String> {
    image_src(&path)
}

/// Changes fields of mod `name` by id; `null` goes back to what its source
/// says, and fields left out stay as they are.
#[tauri::command]
fn set_mod_edits(
    app: State<'_, App>,
    id: String,
    name: String,
    changes: BTreeMap<String, Option<FieldValue>>,
) -> CmdResult<ProfileDetail> {
    app.pw
        .set_mod_edits(&profile_ref(&id)?, &name, changes)
        .map_err(msg)?;
    profile_detail(&app.pw, id)
}

/// How many of `loaded`'s mods follow the latest version and have a newer
/// one out, going by the versions already fetched, so it costs no requests.
/// What can't be read counts as no updates, since it's only a hint.
/// What the sidebar and the profile overview show about a profile.
fn profile_info(
    pw: &Patchwork,
    r: ProfileRef,
    p: Profile,
    sync: Option<&'static str>,
    played: Option<u64>,
) -> ProfileInfo {
    let lock = pw.load_lock(&r).ok().flatten();
    let mut kinds = BTreeMap::<String, usize>::new();
    for m in &p.mods {
        let key = mod_key(&m.source, &m.id);
        let kind = m.kind.clone().or_else(|| {
            lock.iter()
                .flat_map(|l| &l.mods)
                .find(|l| l.has_key(&key))
                .and_then(|l| l.kind.clone())
        });
        *kinds.entry(kind.unwrap_or_default()).or_default() += 1;
    }
    let (summary, version) = match pw.registry().game(&p.game) {
        Ok(game) => {
            let shown = || game.value.env.iter().filter(|(_, axis)| axis.summary);
            let summary = shown()
                .filter_map(|(id, _)| p.env.get(id).map(String::as_str))
                .collect::<Vec<_>>()
                .join(" · ");
            let version = shown()
                .any(|(id, _)| id == "version")
                .then(|| p.env.get("version").cloned())
                .flatten();
            (summary, version)
        }
        Err(_) => (String::new(), None),
    };
    // only shown, so what can't be read counts as off
    let keep = pw.keep_up_to_date(&r).unwrap_or_default();
    let keep_record = if keep == KeepUpToDate::Off {
        None
    } else {
        pw.keep_record(&r).ok().flatten()
    };
    ProfileInfo {
        keep,
        keep_record,
        updates: known_updates(pw, &p, lock.as_ref()),
        id: r.to_string(),
        label: p.label(),
        mods: p.mods.len(),
        sync,
        summary,
        version,
        kinds,
        played,
        game: p.game,
        name: p.name,
    }
}

fn known_updates(pw: &Patchwork, loaded: &Profile, lock: Option<&Lockfile>) -> usize {
    let Ok(lookup) = pw.lookup(loaded) else {
        return 0;
    };
    loaded
        .mods
        .iter()
        .filter(|m| m.version.is_none() && pw.lists_versions(&m.source).unwrap_or(false))
        .filter(|m| {
            pw.known_update(&lookup, loaded.channel_of(m), m, lock)
                .is_some()
        })
        .count()
}

/// What a card on the profile overview shows beyond [`ProfileInfo`], for
/// each of a game's profiles; see `overview.js`. Asked for only when the
/// overview opens, as it reads more of each profile than the sidebar needs.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProfileCard {
    id: String,
    /// Pictures of its first few enabled mods that have one, in load order.
    icons: Vec<String>,
    /// How many of its mods are enabled, for the "+N" after `icons`.
    enabled: usize,
    deploy_status: DeployStatus,
    /// Whether it's changed since it was last deployed.
    has_changes: bool,
    /// Whether its game's set to have mods only while it's played from
    /// patchwork, so not being deployed is as it should be.
    play_only: bool,
    /// How many of its issues are errors, and how many warnings.
    errors: usize,
    warnings: usize,
}

/// What turns on keeping profiles up to date in the background, if it's
/// off (see `patchwork_daemon::autodeploy::background_off`), worked out
/// once for all the profiles a command looks at. `None` when it's on,
/// when no profile's kept up to date, or when it couldn't be told.
fn background_off(pw: &Patchwork) -> Option<patchwork_core::fix::Fix> {
    if !patchwork_core::keep::anything_kept(pw.paths()) {
        return None;
    }
    patchwork_daemon::autodeploy::background_off(pw.paths()).unwrap_or_else(|e| {
        eprintln!("couldn't tell whether the daemon keeps profiles up to date: {e:#}");
        None
    })
}

/// `r`'s issues (see [`Patchwork::issues`]), with one saying it's only kept
/// up to date while the app's open if it's kept up to date and `off`
/// (from [`background_off`]) says that is.
fn issues(
    pw: &Patchwork,
    r: &ProfileRef,
    off: &Option<patchwork_core::fix::Fix>,
) -> patchwork_core::Result<Vec<Issue>> {
    let mut issues = pw.issues(r)?;
    if let Some(fix) = off
        && pw.keep_up_to_date(r)? != KeepUpToDate::Off
    {
        issues.push(patchwork_daemon::autodeploy::background_issue(fix.clone()));
    }
    Ok(issues)
}

/// How many mod pictures a profile card shows.
const CARD_ICONS: usize = 6;

#[tauri::command]
async fn profile_cards(app: State<'_, App>, game: String) -> CmdResult<Vec<ProfileCard>> {
    let pw = &app.pw;
    let off = background_off(pw);
    pw.profiles()
        .map_err(msg)?
        .into_iter()
        .filter(|(_, p)| p.game == game)
        .map(|(r, p)| {
            let enabled: Vec<&ProfileMod> = p.mods.iter().filter(|m| m.enabled).collect();
            let icons = enabled
                .iter()
                .filter_map(|m| shown_summary(m, pw.mod_summary(&p.game, m))?.icon_url)
                .take(CARD_ICONS)
                .collect();
            // a profile that can't be checked just shows no problems
            let issues = issues(pw, &r, &off).unwrap_or_default();
            let count = |severity| issues.iter().filter(|i| i.severity == severity).count();
            Ok(ProfileCard {
                id: r.to_string(),
                icons,
                enabled: enabled.len(),
                deploy_status: pw.deploy_status(&r).map_err(msg)?,
                has_changes: pw.has_changes(&r).map_err(msg)?,
                play_only: pw
                    .plays_only(&pw.deploy_target(&p).map_err(msg)?)
                    .map_err(msg)?,
                errors: count(patchwork_core::issue::Severity::Error),
                warnings: count(patchwork_core::issue::Severity::Warning),
            })
        })
        .collect()
}

/// One profile's problems, for Activity's view of every profile's (see
/// activity.js and docs/design/activity.md, step 5).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProfileProblems {
    id: String,
    game: String,
    issues: Vec<Issue>,
    /// Why its issues couldn't be worked out, if they couldn't.
    error: Option<String>,
}

/// Every profile's issues, from what's already known (see
/// [`Patchwork::issues`]: it doesn't lock or go online), for those with
/// any. Profiles of hidden games are left out, as they are from the game
/// list. Profiles of `game` only, if given.
#[tauri::command]
async fn all_problems(
    app: State<'_, App>,
    game: Option<String>,
) -> CmdResult<Vec<ProfileProblems>> {
    let pw = &app.pw;
    let hidden: BTreeSet<String> = pw
        .registry()
        .games()
        .filter(|entry| entry.value.hidden)
        .map(|entry| entry.value.id.clone())
        .collect();
    let off = background_off(pw);
    Ok(pw
        .profiles()
        .map_err(msg)?
        .into_iter()
        .filter(|(_, p)| !hidden.contains(&p.game))
        .filter(|(_, p)| game.as_ref().is_none_or(|g| *g == p.game))
        .filter_map(|(r, p)| {
            let (issues, error) = match issues(pw, &r, &off) {
                Ok(issues) => (issues, None),
                Err(e) => (Vec::new(), Some(format!("{e:#}"))),
            };
            (!issues.is_empty() || error.is_some()).then(|| ProfileProblems {
                id: r.to_string(),
                game: p.game,
                issues,
                error,
            })
        })
        .collect())
}

#[tauri::command]
async fn profile(app: State<'_, App>, id: String) -> CmdResult<ProfileDetail> {
    profile_detail(&app.pw, id)
}

/// Everything the UI shows about a profile. Commands that change one return
/// this too, to save the UI asking again.
fn profile_detail(pw: &Patchwork, id: String) -> CmdResult<ProfileDetail> {
    let r = profile_ref(&id)?;
    let mut loaded = pw.load_profile(&r).map_err(msg)?;
    let target = pw.deploy_target(&loaded).map_err(msg)?;
    let install = pw
        .target_root(&target)
        .map_err(msg)?
        .map(|p| p.display().to_string());
    let state = pw.deploy_state(&target).map_err(msg)?;
    let deployed_files =
        (state.profile.as_deref() == Some(id.as_str())).then_some(state.files.len());
    let game_files = state.files.len();
    let deployed_profile = state.profile.clone().filter(|p| *p != id);
    let not_needed = std::mem::take(&mut loaded.not_needed);
    let waiting_updates = pw.waiting_updates(&r).map_err(msg)?;
    let to_lock_ahead = pw.to_lock_ahead(&r).map_err(msg)?;
    let deploy_status = match pw.deploy_status(&r).map_err(msg)? {
        // deploying would do the queued updates
        DeployStatus::Deployed | DeployStatus::Unchecked if !waiting_updates.is_empty() => {
            DeployStatus::Stale
        }
        status => status,
    };
    let has_changes = pw.has_changes(&r).map_err(msg)?;
    let steam_branch = pw
        .game_env(&target)
        .map_err(msg)?
        .and_then(|env| env.steam_branch);
    let lock = pw.load_lock(&r).map_err(msg)?;
    let lookup = pw.lookup(&loaded).map_err(msg)?;
    let version_labels = VersionLabels::new(pw, &lookup);
    let dependencies = lock
        .iter()
        .flat_map(|l| l.dependency_info(&loaded))
        .map(|info| {
            // a replaced one isn't locked, so there's no version to pick
            let versioned = info.replaced_by.is_none()
                && !info.in_profile
                && pw.lists_versions(&info.source).unwrap_or(false);
            let summary = pw
                .known_summary(&loaded.game, &info.source, &info.id)
                .and_then(|k| k.summary);
            let names = [Some(info.name.as_str()), Some(info.id.as_str())]
                .into_iter()
                .chain([summary.as_ref().map(|s| s.name.as_str())])
                .flatten()
                .collect::<Vec<_>>();
            let versions = versioned
                .then(|| pw.known_versions(&lookup, &info.source, &info.id))
                .flatten()
                .map(|k| ui_versions(&k.versions, &version_labels, &names));
            UiDependency {
                summary,
                versions,
                versioned,
                info,
            }
        })
        .collect();
    let issues = issues(pw, &r, &background_off(pw)).map_err(msg)?;
    let syncing = patchwork_sync::synced_profiles(&pw.paths().sync())
        .unwrap_or_default()
        .into_iter()
        .find(|s| s.profile == r.uuid);
    let synced = syncing.is_some();
    let devices_linked =
        synced && patchwork_sync::devices_linked(&pw.paths().sync()).unwrap_or(false);
    let following = syncing.is_some_and(|s| !s.writable);
    let lists = pw.lists(&r).map_err(msg)?;
    let has_config = pw.has_config_files(&r).map_err(msg)?;
    let actions = pw.actions(&r).map_err(msg)?;
    let mut options = pw.mods_with_options(&r).map_err(msg)?;
    let launch_options = pw
        .profile_launch_options(&loaded)
        .map_err(msg)?
        .unwrap_or_default();
    let can_play_vanilla = !launch_options.is_empty() && !pw.uses_instance(&loaded).map_err(msg)?;
    let play_only = pw.plays_only(&target).map_err(msg)?;
    let for_play = deployed_files.is_some() && state.play.is_some();
    let accounts = pw.profile_accounts(&loaded).map_err(msg)?;
    let setup = setup::profile_setup(pw, &loaded)?;
    let label = loaded.label();
    let name = loaded.name.clone();
    let hidden_tags = std::mem::take(&mut loaded.hidden_tags);
    let shown_tags = std::mem::take(&mut loaded.shown_tags);
    let channel = loaded.channel;
    let mut includers = if loaded.includes.is_empty() {
        HashMap::new()
    } else {
        pw.includers().map_err(msg)?
    };
    let folders = loaded
        .shown_folders()
        .map(|f| {
            let include = loaded.include(f.id);
            let linked = include.is_some();
            let synced_in = match include {
                Some(i) if f.id != loaded.id => pw.synced_includers(i.set).map_err(msg)?,
                _ => Vec::new(),
            };
            let also_in = includers
                .remove(&f.id)
                .unwrap_or_default()
                .into_iter()
                .filter(|(p, _)| *p != r)
                .map(|(_, label)| match label.split_once('/') {
                    Some((_, name)) => name.to_owned(),
                    None => label,
                })
                .collect();
            Ok(UiFolder {
                folder: f.clone(),
                linked,
                also_in,
                personal: f.id == loaded.id,
                personal_set: f.id != loaded.id && include.is_some_and(|i| i.personal),
                synced_in,
            })
        })
        .collect::<CmdResult<_>>()?;
    let load_index: HashMap<String, usize> = order::load_order(&loaded.mods)
        .into_iter()
        .enumerate()
        .map(|(i, m)| (m.name.clone(), i))
        .collect();
    // at worst, provided ones are listed too
    let provided = pw.provided(&loaded.game).unwrap_or_default();
    let mut soft_dependencies: HashMap<String, Vec<SoftDependencyInfo>> = loaded
        .mods
        .iter()
        .filter_map(|m| {
            let key = mod_key(&m.source, &m.id);
            let soft = pw.soft_dependencies(lock.as_ref()?, &loaded, &key, &provided);
            Some((key, soft))
        })
        .collect();
    // only marks, so a list that can't be read is as good as none
    let follows = Follows::load(pw.paths()).unwrap_or_default();
    let not_downloaded: HashSet<String> = lock
        .as_ref()
        .map(|l| pw.not_downloaded(l).into_iter().collect())
        .unwrap_or_default();
    let mods = loaded
        .mods
        .into_iter()
        .map(|m| {
            let key = mod_key(&m.source, &m.id);
            let versioned = pw.lists_versions(&m.source).unwrap_or(false);
            let known = versioned
                .then(|| pw.known_versions(&lookup, &m.source, &m.id))
                .flatten();
            let summary = shown_summary(&m, pw.mod_summary(&loaded.game, &m));
            let names = [Some(m.name.as_str()), Some(m.id.as_str())]
                .into_iter()
                .chain([summary.as_ref().map(|s| s.name.as_str())])
                .flatten()
                .collect::<Vec<_>>();
            let versions = known.map(|k| ui_versions(&k.versions, &version_labels, &names));
            let locked = lock.iter().flat_map(|l| &l.mods).find(|l| l.has_key(&key));
            let update = versioned
                .then(|| pw.known_update(&lookup, m.channel.unwrap_or(channel), &m, lock.as_ref()))
                .flatten();
            UiMod {
                update,
                followed: follows.mods.contains(&key),
                not_downloaded: not_downloaded.contains(&key),
                shown_id: pw.display_id(lock.as_ref(), &m),
                versions,
                effective_channel: m.channel.unwrap_or(channel),
                summary,
                versioned,
                locked: locked.and_then(|l| l.version.clone()),
                source_game_versions: locked.and_then(|l| l.game_versions.clone()),
                source_kind: locked.and_then(|l| l.kind.clone()),
                soft_dependencies: soft_dependencies
                    .remove(&key)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|info| UiSoftDependency {
                        summary: info
                            .dependency
                            .key
                            .as_deref()
                            .and_then(|k| k.split_once(':'))
                            .and_then(|(source, id)| pw.known_summary(&loaded.game, source, id))
                            .and_then(|k| k.summary),
                        info,
                    })
                    .collect(),
                key,
                options: options.remove(&m.name).unwrap_or_default(),
                load_index: load_index[&m.name],
                profile: m,
            }
        })
        .collect();
    Ok(ProfileDetail {
        label,
        name,
        game: loaded.game,
        mods,
        dependencies,
        hidden_tags,
        shown_tags,
        channel,
        folders,
        lists,
        has_config,
        actions,
        issues,
        following,
        synced,
        devices_linked,
        id,
        install,
        deployed_files,
        game_files,
        deploy_status,
        waiting_updates,
        not_needed,
        to_lock_ahead,
        deployed_profile,
        has_changes,
        steam_branch,
        can_play_vanilla,
        play_only,
        for_play,
        launch_options,
        accounts,
        setup,
    })
}

/// What the "Add game" form collects.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewGame {
    id: String,
    name: String,
    install: Option<String>,
    /// The sources it gets its mods from, each with what the user typed for
    /// its [`Source::game_settings`](patchwork_core::source::Source::game_settings)
    /// (see `game_sources`), like Thunderstore's `community`.
    sources: std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>,
    rulesets: Vec<String>,
    link: LinkMethod,
}

/// A source a game added by hand can get its mods from, and what it needs
/// to know about the game.
#[derive(Serialize)]
struct GameSource {
    id: String,
    name: String,
    settings: Vec<patchwork_core::settings::SettingSpec>,
}

/// The sources Add a game offers, by name.
#[tauri::command]
fn game_sources(app: State<'_, App>) -> Vec<GameSource> {
    app.pw
        .game_sources()
        .into_iter()
        .map(|(id, name, settings)| GameSource {
            id: id.to_owned(),
            name,
            settings,
        })
        .collect()
}

/// Saves a new game definition, then points it at its install folder if one
/// was given.
#[tauri::command]
fn create_game(app: State<'_, App>, game: NewGame) -> CmdResult<()> {
    let filled = |s: Option<String>| s.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
    let sources = game
        .sources
        .iter()
        .map(|(id, values)| Ok((id.clone(), app.pw.game_source_config(id, values)?)))
        .collect::<patchwork_core::Result<_>>()
        .map_err(msg)?;
    let mut config = toml::Table::new();
    if !game.rulesets.is_empty() {
        config.insert("rulesets".to_owned(), game.rulesets.into());
    }
    let def = GameDef {
        schema: 0,
        id: game.id.trim().to_owned(),
        name: game.name.trim().to_owned(),
        description: None,
        image: None,
        banner: None,
        hidden: false,
        wip: Default::default(),
        accent: None,
        provided: Vec::new(),
        sources,
        kinds: Default::default(),
        tabs: Vec::new(),
        deployer: DeployerSpec {
            kind: "rules".to_owned(),
            config,
        },
        link: game.link,
        detect: Default::default(),
        versions: Default::default(),
        env: Default::default(),
        roots: Default::default(),
        launch: Default::default(),
        capture: None,
        instances: None,
        config: Vec::new(),
        ext: Default::default(),
    };
    app.pw.add_game(def.clone()).map_err(msg)?;
    if let Some(path) = filled(game.install) {
        app.pw.set_game_path(&def.id, path.as_ref()).map_err(|e| {
            tr!(
                "game-added-path-failed",
                game = def.name.as_str(),
                error = e.to_string()
            )
        })?;
    }
    Ok(())
}

/// Makes an empty profile with `env` picked for the game's `[env]` axes
/// (what the New profile dialog asked for; see `new_profile_axes`), then
/// picks what else it has to have picked to be set up (Minecraft's latest
/// release, say; see `Patchwork::start_env`).
#[tauri::command]
async fn create_profile(
    app: State<'_, App>,
    game: String,
    name: String,
    env: Option<BTreeMap<String, String>>,
) -> CmdResult<String> {
    let created = app
        .pw
        .create_profile_with(&game, &name, &env.unwrap_or_default())
        .map_err(msg)?;
    app.pw.start_env(&created).await.map_err(msg)?;
    app.pw.use_profile(&created).map_err(msg)?;
    Ok(created.to_string())
}

#[tauri::command]
async fn use_profile(app: State<'_, App>, id: String) -> CmdResult<()> {
    app.pw.use_profile(&profile_ref(&id)?).map_err(msg)
}

#[tauri::command]
fn remove_profile(app: State<'_, App>, id: String) -> CmdResult<()> {
    app.pw.remove_profile(&profile_ref(&id)?).map_err(msg)
}

/// What's in a profile's instance folder, which deleting it deletes too,
/// for the window to say so before it's deleted.
#[tauri::command]
async fn instance_contents(
    handle: AppHandle,
    id: String,
) -> CmdResult<Option<patchwork_core::InstanceContents>> {
    let profile = profile_ref(&id)?;
    // sizing it reads every file in it
    tauri::async_runtime::spawn_blocking(move || {
        handle.state::<App>().pw.instance_contents(&profile)
    })
    .await
    .map_err(msg)?
    .map_err(msg)
}

/// Renames a profile; a synced one only for the user, unless they
/// `suggest` the name to everyone it's shared with.
#[tauri::command]
fn rename_profile(app: State<'_, App>, id: String, name: String, suggest: bool) -> CmdResult<()> {
    app.pw
        .rename_profile(&profile_ref(&id)?, &name, suggest)
        .map_err(msg)
}

/// Copies a profile to a new name, returning the copy's id.
#[tauri::command]
fn duplicate_profile(app: State<'_, App>, id: String, name: String) -> CmdResult<String> {
    let copy = app
        .pw
        .duplicate_profile(&profile_ref(&id)?, &name)
        .map_err(msg)?;
    Ok(copy.to_string())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FormatInfo {
    id: String,
    description: String,
    /// What exported files end in, or `None` for text (a code, links) to
    /// copy and paste.
    extension: Option<String>,
    /// Whether profiles can be exported to it, not only imported from it.
    exports: bool,
}

/// The formats `game`'s profiles can be exported to and imported from.
#[tauri::command]
fn profile_formats(app: State<'_, App>, game: String) -> CmdResult<Vec<FormatInfo>> {
    let registry = app.pw.registry();
    let game = &registry.game(&game).map_err(msg)?.value;
    Ok(app
        .pw
        .formats()
        .filter(|f| f.supports(game))
        .map(|f| FormatInfo {
            id: f.id().to_owned(),
            description: f.description().to_owned(),
            extension: f.extension().map(str::to_owned),
            exports: f.exports(),
        })
        .collect())
}

/// Exports a profile. Writes it to `path` if given; otherwise it's text,
/// which is returned for the user to copy.
#[tauri::command]
async fn export_profile(
    handle: AppHandle,
    app: State<'_, App>,
    id: String,
    format: String,
    path: Option<String>,
) -> CmdResult<Option<String>> {
    let _work = app.work.start()?;
    let r = profile_ref(&id)?;
    let bytes = app
        .pw
        .export_profile(&r, &format)
        .await
        .map_err(lock_msg(&handle, &r))?;
    match path {
        Some(path) => {
            std::fs::write(&path, bytes).map_err(|e| format!("writing {path}: {e}"))?;
            Ok(None)
        }
        None => String::from_utf8(bytes).map(Some).map_err(msg),
    }
}

/// What to import a profile from: a file, or text that was pasted in.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum ImportInput {
    Path(String),
    Text(String),
}

/// What to call a profile imported from the file at `path`: the name it
/// says, or else the file's own name without its extension.
#[tauri::command]
async fn import_name(app: State<'_, App>, path: String) -> CmdResult<Option<String>> {
    let bytes = std::fs::read(&path).map_err(|e| format!("reading {path}: {e}"))?;
    let stem = || {
        std::path::Path::new(&path)
            .file_stem()
            .map(|s| patchwork_core::profile::profile_name_from(&s.to_string_lossy()))
    };
    Ok(app.pw.import_name(&bytes).or_else(stem))
}

/// The pack `text` links to, if it's one link to a modpack or the like,
/// for picking which version of it to import.
#[tauri::command]
async fn find_pack(
    app: State<'_, App>,
    game: String,
    text: String,
) -> CmdResult<Option<patchwork_core::FoundPack>> {
    app.pw.find_pack(&game, &text).await.map_err(msg)
}

/// Imports a profile for `game` and switches to it, returning its id.
/// `pack_version` picks the version of a pack that `input` links to, and
/// `env` the game's `[env]` axes for imports that don't say (see
/// [`ImportOptions::env`]).
#[tauri::command]
async fn import_profile(
    app: State<'_, App>,
    input: ImportInput,
    game: String,
    name: Option<String>,
    replace: bool,
    pack_version: Option<String>,
    env: Option<BTreeMap<String, String>>,
) -> CmdResult<String> {
    let _work = app.work.start()?;
    let bytes = match input {
        ImportInput::Path(path) => {
            std::fs::read(&path).map_err(|e| format!("reading {path}: {e}"))?
        }
        ImportInput::Text(text) => text.trim().as_bytes().to_vec(),
    };
    let options = ImportOptions {
        format: None,
        game: Some(&game),
        name: name.as_deref().filter(|n| !n.is_empty()),
        replace,
        pack_version: pack_version.as_deref(),
        env: env.as_ref().filter(|e| !e.is_empty()),
    };
    let imported = app.pw.import_profile(&bytes, &options).await.map_err(msg)?;
    // what it didn't pick (a mod loader's version, say), as a new one's
    app.pw.start_env(&imported.profile).await.map_err(msg)?;
    app.pw.use_profile(&imported.profile).map_err(msg)?;
    Ok(imported.profile.to_string())
}

#[tauri::command]
fn set_game_path(app: State<'_, App>, game: String, path: String) -> CmdResult<()> {
    app.pw
        .set_game_path(&game, path.as_ref())
        .map(drop)
        .map_err(msg)
}

/// Somewhere a game looks to be installed, for offering it as the game's
/// folder.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FoundInstall {
    path: String,
    /// What found it, e.g. `Steam library /home/me/.local/share/Steam`.
    origin: String,
}

#[tauri::command]
fn find_installs(app: State<'_, App>, game: String) -> CmdResult<Vec<FoundInstall>> {
    Ok(app
        .pw
        .find_installs(&game)
        .map_err(msg)?
        .into_iter()
        .map(|f| FoundInstall {
            path: f.path.display().to_string(),
            origin: f.origin.to_string(),
        })
        .collect())
}

/// Looks for every game on this machine, setting up the ones that aren't
/// and moving the ones whose folder has gone; see
/// [`Patchwork::detect_games`]. Async so the scan runs off the main thread.
#[tauri::command]
async fn detect_games(app: State<'_, App>) -> CmdResult<patchwork_core::Detected> {
    let locator = tauri::async_runtime::spawn_blocking(Locator::scan)
        .await
        .map_err(msg)?;
    Ok(app.pw.detect_games(&locator))
}

/// A game's settings on this machine, for the game settings dialog.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GameSettings {
    /// `None` until it's been set up.
    install: Option<GameInstall>,
    /// What the game's definition says, for when `install` doesn't.
    default_link: LinkMethod,
    /// The program the game's definition starts it with, for when
    /// `install` doesn't pick one.
    usual_exe: Option<String>,
    /// The program `install` picks, as a full path.
    exe: Option<String>,
    /// The settings the game's deployer takes.
    deployer: Vec<SettingState>,
    /// The game's other folders, for moving them.
    roots: Vec<RootInfo>,
    /// Whether it makes sense to set a Wine prefix: on systems other than
    /// Windows, for a game with any folders in one.
    uses_prefix: bool,
    /// Whether Windows games run through Wine here, so Wine DLL overrides
    /// can be set: on systems other than Windows.
    uses_wine: bool,
    /// The prefix the folders were looked for in.
    prefix: Option<String>,
    /// The ways the game can be started. Empty until it's been set up.
    launch_options: Vec<LaunchOption>,
    /// The launch option used when none is picked: the definition's
    /// default, or the usual way if that can't be used. `None` until it's
    /// been set up.
    default_launch: Option<String>,
    /// What can run the game. `None` if patchwork starts it itself, or until
    /// it's been set up.
    runners: Option<launch::RunnerChoices>,
    /// Whether it can be set to have mods only while it's played from
    /// patchwork: not for games whose profiles have folders of their own,
    /// which nothing else starts.
    can_play_only: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RootInfo {
    id: String,
    /// Where it is, if that's known.
    path: Option<String>,
    /// Why it couldn't be found, otherwise.
    problem: Option<String>,
    origin: RootOrigin,
    allow: Vec<String>,
}

#[tauri::command]
fn game_settings(app: State<'_, App>, game: String) -> CmdResult<GameSettings> {
    let registry = app.pw.registry();
    let def = &registry.game(&game).map_err(msg)?.value;
    let resolved = app
        .pw
        .resolve_roots(&DeployTarget::Game(game.clone()))
        .map_err(msg)?;
    let roots = resolved
        .iter()
        .flat_map(|r| r.iter())
        .map(|(id, root)| RootInfo {
            id: id.to_string(),
            path: root.path.as_ref().ok().map(|p| p.display().to_string()),
            problem: root.path.as_ref().err().cloned(),
            origin: root.origin,
            allow: root.allow.iter().map(|a| a.as_str().to_owned()).collect(),
        })
        .collect();
    let install = app.pw.game_install(&game).map_err(msg)?;
    // the options without the user's pick, whose default is the game's own
    let default_launch = install.as_ref().and_then(|i| {
        launch::options(def, &i.path, None, None)
            .into_iter()
            .find(|o| o.default)
            .map(|o| o.id)
    });
    let usual_exe = install
        .as_ref()
        .and_then(|i| launch::usual_program(def, &i.path))
        .map(|p| p.display().to_string());
    let exe = install
        .as_ref()
        .and_then(GameInstall::exe_path)
        .map(|p| p.display().to_string());
    // its folders are in one, or it's started through Wine
    let uses_prefix = !cfg!(windows)
        && (!def.roots.is_empty()
            || install.as_ref().is_some_and(|i| i.prefix.is_some())
            || usual_exe.as_deref().is_some_and(|p| {
                std::path::Path::new(p)
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
            }));
    Ok(GameSettings {
        default_launch,
        usual_exe,
        exe,
        default_link: def.link,
        deployer: app.pw.deployer_settings(&game).map_err(msg)?,
        roots,
        uses_prefix,
        uses_wine: !cfg!(windows),
        prefix: resolved
            .as_ref()
            .and_then(|r| r.prefix().map(std::path::Path::to_owned))
            .or_else(|| {
                let install = install.as_ref()?;
                install
                    .prefix
                    .clone()
                    .or_else(|| patchwork_core::locate::wine_prefix(def, &install.path))
            })
            .map(|p| p.display().to_string()),
        launch_options: app
            .pw
            .launch_options(&game)
            .map_err(msg)?
            .unwrap_or_default(),
        runners: app.pw.runner_choices(&game).map_err(msg)?,
        can_play_only: !def.instances.as_ref().is_some_and(|i| i.default),
        install,
    })
}

/// A source's settings, for the settings dialog.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SourceSettings {
    id: String,
    name: String,
    settings: Vec<SettingState>,
}

/// Every source that takes settings, with what they're set to.
#[tauri::command]
fn source_settings(app: State<'_, App>) -> CmdResult<Vec<SourceSettings>> {
    app.pw
        .configurable_sources()
        .into_iter()
        .map(|(id, name)| {
            Ok(SourceSettings {
                id: id.to_owned(),
                name: name.to_owned(),
                settings: app.pw.source_settings(id).map_err(msg)?,
            })
        })
        .collect()
}

/// Sets one of a source's settings, or clears it if `value` is `None`.
/// Returns where it was saved.
#[tauri::command]
fn set_source_setting(
    app: State<'_, App>,
    source: String,
    key: String,
    value: Option<toml::Value>,
) -> CmdResult<Option<Origin>> {
    app.pw.set_source_setting(&source, &key, value).map_err(msg)
}

/// What a source makes of its settings, such as the account an API key
/// signs in to.
#[tauri::command]
async fn check_source_settings(app: State<'_, App>, source: String) -> CmdResult<Option<String>> {
    app.pw.check_source_settings(&source).await.map_err(msg)
}

/// What patchwork can tell about a game's install, such as its version, for
/// the game settings dialog. `None` until it's been set up.
#[tauri::command]
fn game_env(app: State<'_, App>, game: String) -> CmdResult<Option<GameEnvInfo>> {
    let env = app.pw.game_env(&DeployTarget::Game(game)).map_err(msg)?;
    Ok(env.map(|env| GameEnvInfo {
        summary: (!env.is_empty()).then(|| env.to_string()),
        env,
    }))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GameEnvInfo {
    #[serde(flatten)]
    env: GameEnv,
    /// How the CLI describes it, e.g. `1.6.1170 (Steam build 13190634)`.
    /// `None` when nothing could be found out.
    summary: Option<String>,
}

#[tauri::command]
fn set_game_settings(app: State<'_, App>, game: String, settings: GameInstall) -> CmdResult<()> {
    app.pw
        .set_game_install(&game, settings)
        .map(drop)
        .map_err(msg)
}

/// Remembers the way to start a game by default, as Play's menu does.
#[tauri::command]
fn set_launch_option(app: State<'_, App>, game: String, option: String) -> CmdResult<()> {
    let install = app
        .pw
        .game_install(&game)
        .map_err(msg)?
        .ok_or_else(|| tr!("game-not-set-up", game = game.as_str()))?;
    app.pw
        .set_game_install(
            &game,
            GameInstall {
                launch: Some(option),
                ..install
            },
        )
        .map(drop)
        .map_err(msg)
}

#[tauri::command]
fn set_enabled(
    app: State<'_, App>,
    id: String,
    name: String,
    enabled: bool,
) -> CmdResult<ProfileDetail> {
    app.pw
        .set_enabled(&profile_ref(&id)?, &name, enabled)
        .map_err(msg)?;
    profile_detail(&app.pw, id)
}

/// Turns several mods on or off at once, as one change.
#[tauri::command]
fn set_mods_enabled(
    app: State<'_, App>,
    id: String,
    names: Vec<String>,
    enabled: bool,
) -> CmdResult<ProfileDetail> {
    app.pw
        .set_mods_enabled(&profile_ref(&id)?, &names, enabled)
        .map_err(msg)?;
    profile_detail(&app.pw, id)
}

/// Gives a mod a new priority; mods with a higher one load later, so they
/// win when two provide the same file.
#[tauri::command]
fn set_priority(
    app: State<'_, App>,
    id: String,
    name: String,
    priority: i32,
) -> CmdResult<ProfileDetail> {
    app.pw
        .set_priority(&profile_ref(&id)?, &name, priority)
        .map_err(msg)?;
    profile_detail(&app.pw, id)
}

/// Undoes every change made to the profile since it was last deployed,
/// doing as `sets` says with shared sets changed since (a blocker if
/// there are any and it's left out).
#[tauri::command]
fn revert_profile(
    app: State<'_, App>,
    id: String,
    sets: Option<SetsThen>,
) -> CmdResult<ProfileDetail> {
    app.pw
        .go_back(&profile_ref(&id)?, None, sets)
        .map_err(msg)?;
    profile_detail(&app.pw, id)
}

/// The profile's past deploys, newest first.
#[tauri::command]
fn profile_history(app: State<'_, App>, id: String) -> CmdResult<Vec<HistoryEntry>> {
    let mut history = app.pw.history(&profile_ref(&id)?).map_err(msg)?;
    history.reverse();
    Ok(history)
}

/// Puts the profile back how it was at deploy `number` of its history,
/// with `sets` as for [`revert_profile`].
#[tauri::command]
fn rollback_profile(
    app: State<'_, App>,
    id: String,
    number: u32,
    sets: Option<SetsThen>,
) -> CmdResult<ProfileDetail> {
    app.pw
        .go_back(&profile_ref(&id)?, Some(number), sets)
        .map_err(msg)?;
    profile_detail(&app.pw, id)
}

#[tauri::command]
fn remove_mod(app: State<'_, App>, id: String, name: String) -> CmdResult<()> {
    app.pw.remove_mod(&profile_ref(&id)?, &name).map_err(msg)
}

/// Takes several mods out of the profile at once, as one change.
#[tauri::command]
fn remove_mods(app: State<'_, App>, id: String, names: Vec<String>) -> CmdResult<()> {
    app.pw.remove_mods(&profile_ref(&id)?, &names).map_err(msg)
}

/// Pastes the mods `names` copied from profile `from` into profile `id`,
/// as they are there (see [`Patchwork::copy_mods`]).
#[tauri::command]
fn copy_mods(
    app: State<'_, App>,
    id: String,
    from: String,
    names: Vec<String>,
) -> CmdResult<patchwork_core::Copied> {
    app.pw
        .copy_mods(&profile_ref(&from)?, &names, &profile_ref(&id)?)
        .map_err(msg)
}

/// Makes a folder called `name` with `mods` in it, where the first of
/// them is.
#[tauri::command]
fn add_folder(
    app: State<'_, App>,
    id: String,
    name: String,
    mods: Vec<String>,
) -> CmdResult<ProfileDetail> {
    app.pw
        .add_folder(&profile_ref(&id)?, &name, &mods)
        .map_err(msg)?;
    profile_detail(&app.pw, id)
}

#[tauri::command]
fn rename_folder(
    app: State<'_, App>,
    id: String,
    folder: String,
    name: String,
) -> CmdResult<ProfileDetail> {
    app.pw
        .rename_folder(&profile_ref(&id)?, &folder, &name)
        .map_err(msg)?;
    profile_detail(&app.pw, id)
}

/// Removes a folder, leaving its mods where they are.
#[tauri::command]
fn remove_folder(app: State<'_, App>, id: String, folder: String) -> CmdResult<ProfileDetail> {
    app.pw
        .remove_folder(&profile_ref(&id)?, &folder)
        .map_err(msg)?;
    profile_detail(&app.pw, id)
}

/// Puts a mod in a folder (by id), or with none takes it out of its own.
#[tauri::command]
fn set_mod_folder(
    app: State<'_, App>,
    id: String,
    name: String,
    folder: Option<String>,
) -> CmdResult<ProfileDetail> {
    bench_refuses("set_mod_folder")?;
    app.pw
        .set_mod_folder(&profile_ref(&id)?, &name, folder.as_deref())
        .map_err(msg)?;
    profile_detail(&app.pw, id)
}

/// Moves several mods into `folder`, or out of theirs, as one change.
#[tauri::command]
fn set_mods_folder(
    app: State<'_, App>,
    id: String,
    names: Vec<String>,
    folder: Option<String>,
) -> CmdResult<ProfileDetail> {
    bench_refuses("set_mods_folder")?;
    app.pw
        .set_mods_folder(&profile_ref(&id)?, &names, folder.as_deref())
        .map_err(msg)?;
    profile_detail(&app.pw, id)
}

/// Moves mods into the profile's personal layer, or with `personal` false
/// back out of it to be synced to everyone.
#[tauri::command]
fn set_personal(
    app: State<'_, App>,
    id: String,
    names: Vec<String>,
    personal: bool,
) -> CmdResult<ProfileDetail> {
    app.pw
        .set_personal(&profile_ref(&id)?, &names, personal)
        .map_err(msg)?;
    profile_detail(&app.pw, id)
}

/// Turns all of a folder's mods on or off.
#[tauri::command]
fn set_folder_enabled(
    app: State<'_, App>,
    id: String,
    folder: String,
    enabled: bool,
) -> CmdResult<ProfileDetail> {
    bench_refuses("set_folder_enabled")?;
    app.pw
        .set_folder_enabled(&profile_ref(&id)?, &folder, enabled)
        .map_err(msg)?;
    profile_detail(&app.pw, id)
}

/// Makes one of a synced profile's folders optional, so each person
/// opts in for themselves, or with `optional` false required again.
#[tauri::command]
fn set_folder_optional(
    app: State<'_, App>,
    id: String,
    folder: String,
    optional: bool,
) -> CmdResult<ProfileDetail> {
    app.pw
        .set_folder_optional(&profile_ref(&id)?, &folder, optional)
        .map_err(msg)?;
    profile_detail(&app.pw, id)
}

/// The folders of the game's other profiles, for using one in this one
/// too.
#[tauri::command]
fn other_folders(app: State<'_, App>, id: String) -> CmdResult<Vec<OtherFolder>> {
    app.pw.other_folders(&profile_ref(&id)?).map_err(msg)
}

/// Uses a folder another profile has in this one too: the same folder
/// with `link`, otherwise a copy of its own. With `personal`, a synced
/// profile has it just for this person.
#[tauri::command]
fn use_folder(
    app: State<'_, App>,
    id: String,
    source: FolderSource,
    link: bool,
    personal: Option<bool>,
) -> CmdResult<ProfileDetail> {
    app.pw
        .use_folder(&profile_ref(&id)?, &source, link, personal.unwrap_or(false))
        .map_err(msg)?;
    profile_detail(&app.pw, id)
}

/// Includes the shared set `set` in the profile, after its own mods.
#[tauri::command]
fn include_set(app: State<'_, App>, id: String, set: String) -> CmdResult<ProfileDetail> {
    app.pw
        .include_set(&profile_ref(&id)?, blockers::parse_set(&set)?, None, false)
        .map_err(msg)?;
    profile_detail(&app.pw, id)
}

/// Stops the profile including the set `set`, keeping its mods as a
/// folder of the profile's own if `keep`.
#[tauri::command]
fn unlink_set(
    app: State<'_, App>,
    id: String,
    set: String,
    keep: bool,
) -> CmdResult<ProfileDetail> {
    app.pw
        .unlink_set(&profile_ref(&id)?, blockers::parse_set(&set)?, keep)
        .map_err(msg)?;
    profile_detail(&app.pw, id)
}

#[tauri::command]
fn set_tag_filter(
    app: State<'_, App>,
    id: String,
    shown: Vec<String>,
    hidden: Vec<String>,
) -> CmdResult<()> {
    app.pw
        .set_tag_filter(&profile_ref(&id)?, &shown, &hidden)
        .map_err(msg)
}

/// The fields the profile's mods can usefully be sorted by (as `sort_mods`
/// takes them), going by what their sources say they give.
#[tauri::command]
fn list_sorts(app: State<'_, App>, id: String) -> CmdResult<Vec<&'static str>> {
    let sorts = app.pw.list_sorts(&profile_ref(&id)?).map_err(msg)?;
    Ok(sorts.into_iter().map(|f| f.as_str()).collect())
}

/// Sorts the profile's mods once by `keys` (written as `patchwork sort --by`
/// takes them, e.g. `dependents:desc`) and saves the new order. Returns the
/// order the mods were in before, for undoing it with `reorder_mods`, or
/// none if sorting didn't move anything.
#[tauri::command]
async fn sort_mods(
    app: State<'_, App>,
    id: String,
    keys: Vec<String>,
) -> CmdResult<Option<Vec<String>>> {
    let _work = app.work.start()?;
    let r = profile_ref(&id)?;
    let keys = keys
        .iter()
        .map(|k| k.parse::<SortKey>())
        .collect::<Result<Vec<_>, _>>()
        .map_err(msg)?;
    let before: Vec<String> = app
        .pw
        .load_profile(&r)
        .map_err(msg)?
        .mods
        .into_iter()
        .map(|m| m.name)
        .collect();
    let after: Vec<String> = app
        .pw
        .sorted_mods(&r, &keys, &[])
        .await
        .map_err(msg)?
        .into_iter()
        .map(|m| m.name)
        .collect();
    if after == before {
        return Ok(None);
    }
    app.pw.reorder_mods(&r, &after).map_err(msg)?;
    Ok(Some(before))
}

/// Puts the profile's mods in the order of `names`, which has to name each
/// of them once.
#[tauri::command]
fn reorder_mods(app: State<'_, App>, id: String, names: Vec<String>) -> CmdResult<()> {
    bench_refuses("reorder_mods")?;
    app.pw.reorder_mods(&profile_ref(&id)?, &names).map_err(msg)
}

/// What a list's tab shows.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UiList {
    #[serde(flatten)]
    list: List,
    /// Enabled mods that haven't been locked, whose items aren't known
    /// until they are; see [`lock_profile`].
    unlocked: Vec<String>,
}

fn ui_list(pw: &Patchwork, r: &ProfileRef, list: &str) -> CmdResult<UiList> {
    let list = pw.list(r, list).map_err(msg)?;
    let lock = pw.load_lock(r).map_err(msg)?;
    let unlocked = pw
        .load_profile(r)
        .map_err(msg)?
        .mods
        .into_iter()
        .filter(|m| m.enabled)
        .filter(|m| {
            let key = mod_key(&m.source, &m.id);
            !lock.iter().flat_map(|l| &l.mods).any(|l| l.has_key(&key))
        })
        .map(|m| m.name)
        .collect();
    Ok(UiList { list, unlocked })
}

/// One of the profile's ordered lists, for its tab.
#[tauri::command]
fn list(app: State<'_, App>, id: String, list: String) -> CmdResult<UiList> {
    ui_list(&app.pw, &profile_ref(&id)?, &list)
}

/// Saves a list's tab's order and switches, returning the list as it now
/// is.
#[tauri::command]
fn set_list(
    app: State<'_, App>,
    id: String,
    list: String,
    entries: Vec<ListEntry>,
) -> CmdResult<UiList> {
    let r = profile_ref(&id)?;
    app.pw.set_list(&r, &list, entries).map_err(msg)?;
    ui_list(&app.pw, &r, &list)
}

/// Runs one of the profile's actions and saves what it changes. Async, as
/// actions may fetch things (LOOT's masterlist, say).
#[tauri::command]
async fn run_action(app: State<'_, App>, id: String, action: String) -> CmdResult<ActionReport> {
    app.pw
        .run_action(&profile_ref(&id)?, &action, true)
        .await
        .map_err(msg)
}

/// A mod's choices as the options dialog shows them.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UiModOptions {
    #[serde(flatten)]
    view: ModOptionsView,
    /// The items' pictures that the dialog didn't say it already has, as
    /// something the webview can show, by their path in the mod.
    pictures: BTreeMap<String, String>,
}

/// `name`'s choices `options` with `answers`, or with what the profile has
/// saved. `have` are the pictures the dialog already has, which aren't sent
/// again. Async so unpacking the mod happens off the main thread.
#[tauri::command]
async fn mod_options(
    app: State<'_, App>,
    id: String,
    name: String,
    options: String,
    answers: Option<Vec<Answer>>,
    have: Vec<String>,
) -> CmdResult<UiModOptions> {
    let mut view = app
        .pw
        .mod_options(
            &profile_ref(&id)?,
            &name,
            Some(&options),
            answers.as_deref(),
        )
        .map_err(msg)?;
    let images = std::mem::take(&mut view.images);
    let pictures = images
        .into_iter()
        .filter(|(rel, _)| !have.contains(rel))
        .filter_map(|(rel, path)| Some((rel, image_src(path.to_str()?)?)))
        .collect();
    Ok(UiModOptions { view, pictures })
}

/// What each mod's choices warn about as they stand, for the warning on
/// its settings button. Async since it works out every mod's form.
#[tauri::command]
async fn options_warnings(
    app: State<'_, App>,
    id: String,
) -> CmdResult<BTreeMap<String, Vec<ModOptionsWarnings>>> {
    app.pw.options_warnings(&profile_ref(&id)?).map_err(msg)
}

/// Saves `answers` as what's picked in `name`'s choices `options`, or with
/// `None` goes back to the defaults.
#[tauri::command]
fn set_mod_options(
    app: State<'_, App>,
    id: String,
    name: String,
    options: String,
    answers: Option<Vec<Answer>>,
) -> CmdResult<ProfileDetail> {
    app.pw
        .set_mod_options(
            &profile_ref(&id)?,
            &name,
            Some(&options),
            answers.as_deref(),
        )
        .map_err(msg)?;
    profile_detail(&app.pw, id)
}

/// The config files the profile can change settings in, for the Config
/// tab. Async since finding them means working out what mods deploy.
#[tauri::command]
async fn config_files(app: State<'_, App>, id: String) -> CmdResult<Vec<ConfigFileInfo>> {
    app.pw.config_files(&profile_ref(&id)?).map_err(msg)
}

/// The settings in the config file deployed to `path`, with `answers`
/// changing them, or with what the profile has saved.
#[tauri::command]
async fn config_form(
    app: State<'_, App>,
    id: String,
    path: String,
    answers: Option<Vec<Answer>>,
) -> CmdResult<ConfigView> {
    let path: Dest = path.parse().map_err(msg)?;
    app.pw
        .config_form(&profile_ref(&id)?, &path, answers.as_deref())
        .map_err(msg)
}

/// Saves `answers` as the settings changed in the config file deployed to
/// `path`, or with `None` forgets them: where core puts them by default
/// (on a synced profile, the user's own, but for synced settings, which
/// are the profile's).
#[tauri::command]
fn set_config(
    app: State<'_, App>,
    id: String,
    path: String,
    answers: Option<Vec<Answer>>,
) -> CmdResult<ProfileDetail> {
    let path: Dest = path.parse().map_err(msg)?;
    app.pw
        .set_config(&profile_ref(&id)?, &path, answers.as_deref(), None)
        .map_err(msg)?;
    profile_detail(&app.pw, id)
}

/// Keeps everything at `at` in the config file deployed to `path` in sync
/// for everyone profile `id` is synced with (`sync`), or stops that, after
/// saving `answers` first if there are changes not saved yet, so what's
/// pinned is what the user sees.
#[tauri::command]
fn sync_config_settings(
    app: State<'_, App>,
    id: String,
    path: String,
    at: patchwork_core::synced::Spot,
    sync: bool,
    answers: Option<Vec<Answer>>,
) -> CmdResult<ProfileDetail> {
    let path: Dest = path.parse().map_err(msg)?;
    let profile = profile_ref(&id)?;
    if let Some(answers) = answers {
        app.pw
            .set_config(&profile, &path, Some(&answers), None)
            .map_err(msg)?;
    }
    app.pw
        .sync_settings(&profile, &path, &at, sync)
        .map_err(msg)?;
    profile_detail(&app.pw, id)
}

/// Makes the user's own values for the settings at `at` in the config file
/// deployed to `path` profile `id`'s defaults, after saving `answers` first
/// if there are changes not saved yet, so what's made the default is what
/// the user sees.
#[tauri::command]
fn make_config_default(
    app: State<'_, App>,
    id: String,
    path: String,
    at: patchwork_core::synced::Spot,
    answers: Option<Vec<Answer>>,
) -> CmdResult<ProfileDetail> {
    let path: Dest = path.parse().map_err(msg)?;
    let profile = profile_ref(&id)?;
    if let Some(answers) = answers {
        app.pw
            .set_config(&profile, &path, Some(&answers), None)
            .map_err(msg)?;
    }
    app.pw
        .make_settings_default(&profile, &path, &at)
        .map_err(msg)?;
    profile_detail(&app.pw, id)
}

/// Makes what the game changed the synced settings at `at` in the config
/// file deployed to `path` to on this computer everyone's (`share`), or
/// lets the next deploy put the profile's values back (see
/// `Patchwork::changed_in_game`).
#[tauri::command]
fn settle_config_in_game(
    app: State<'_, App>,
    id: String,
    path: String,
    at: patchwork_core::synced::Spot,
    share: bool,
) -> CmdResult<ProfileDetail> {
    let path: Dest = path.parse().map_err(msg)?;
    let profile = profile_ref(&id)?;
    let only = Some((&path, &at));
    match share {
        true => app.pw.share_in_game(&profile, only),
        false => app.pw.put_back_in_game(&profile, only),
    }
    .map_err(msg)?;
    profile_detail(&app.pw, id)
}

// Sending settings to someone as a code, and taking settings sent (see
// patchwork_core::sent and send.js). Settings to send go as their files,
// each a path and its settings by group; core says which mod and version
// they're from.

/// Files' settings as the window sends them: only the path and settings of
/// a [`SentFile`] are its, the rest is core's to fill in.
pub(crate) fn to_send(files: Vec<SentFile>) -> Vec<(Dest, patchwork_core::config::Edits)> {
    files.into_iter().map(|f| (f.path, f.settings)).collect()
}

/// The settings of mod `name`'s the user has changed, to send.
#[tauri::command]
async fn my_settings(app: State<'_, App>, id: String, name: String) -> CmdResult<Vec<SentFile>> {
    Ok(app
        .pw
        .my_settings(&profile_ref(&id)?, &name)
        .map_err(msg)?
        .files)
}

/// What sending `files` from profile `id` would send, as the window shows
/// it before it's sent.
#[tauri::command]
async fn send_view(app: State<'_, App>, id: String, files: Vec<SentFile>) -> CmdResult<SentView> {
    let profile = profile_ref(&id)?;
    let sent = app
        .pw
        .sent_from(&profile, to_send(files), None)
        .map_err(msg)?;
    app.pw.look_at_sent(&profile, &sent).map_err(msg)
}

/// The code for sending `files` from profile `id`, with `note`.
#[tauri::command]
async fn settings_code(
    app: State<'_, App>,
    id: String,
    files: Vec<SentFile>,
    note: Option<String>,
    style: Option<CodeStyle>,
) -> CmdResult<String> {
    let sent = app
        .pw
        .sent_from(&profile_ref(&id)?, to_send(files), note)
        .map_err(msg)?;
    Ok(sent.encode_as(style.unwrap_or_default()))
}

/// The settings in the code in `text`.
#[tauri::command]
fn read_settings_code(text: String) -> CmdResult<SentSettings> {
    SentSettings::decode(&text).map_err(msg)
}

/// The settings received as `received` over sync, for profile `id`.
#[tauri::command]
fn received_sent(app: State<'_, App>, id: String, received: uuid::Uuid) -> CmdResult<Received> {
    app.pw.received(&profile_ref(&id)?, received).map_err(msg)
}

/// What taking `sent` into profile `id` would change.
#[tauri::command]
async fn look_at_sent(app: State<'_, App>, id: String, sent: SentSettings) -> CmdResult<SentView> {
    app.pw.look_at_sent(&profile_ref(&id)?, &sent).map_err(msg)
}

/// Settings taken by [`take_sent`]: how many, and the profile after.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TakenSent {
    count: usize,
    profile: ProfileDetail,
}

/// Takes the settings in `sent` that can be taken into profile `id` as the
/// user's own, or synced for `everyone` (see `Patchwork::take_sent`). If
/// they were sent over sync, received as `received`, they're done with.
#[tauri::command]
fn take_sent(
    app: State<'_, App>,
    id: String,
    sent: SentSettings,
    received: Option<uuid::Uuid>,
    everyone: Option<bool>,
) -> CmdResult<TakenSent> {
    let profile = profile_ref(&id)?;
    let count = app
        .pw
        .take_sent(&profile, &sent, everyone.unwrap_or(false))
        .map_err(msg)?;
    if let Some(received) = received {
        app.pw.sent_done(&profile, received).map_err(msg)?;
    }
    Ok(TakenSent {
        count,
        profile: profile_detail(&app.pw, id)?,
    })
}

/// One mod's conflicts, for the Mods tab.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UiModConflicts {
    name: String,
    /// See [`ModConflicts::lost`].
    lost: bool,
    #[serde(flatten)]
    conflicts: ModConflicts,
}

/// Which of the profile's mods provide the same files, and whose copies
/// win, in load order; see conflicts.rs in core. Only locked mods count.
/// Async so unpacking and comparing files happens off the main thread.
#[tauri::command]
async fn conflicts(app: State<'_, App>, id: String) -> CmdResult<Vec<UiModConflicts>> {
    let conflicts = app.pw.conflicts(&profile_ref(&id)?).map_err(msg)?;
    Ok(conflicts
        .by_mod()
        .into_iter()
        .map(|(name, conflicts)| UiModConflicts {
            name: name.to_owned(),
            lost: conflicts.lost(),
            conflicts,
        })
        .collect())
}

/// Starts fetching whatever's out of date about the profile's mods' versions
/// and summaries in the background; see details.rs. With `force`, every
/// version list is fetched again, out of date or not (F5).
#[tauri::command]
async fn refresh_details(handle: AppHandle, id: String, force: Option<bool>) -> CmdResult<()> {
    details::refresh(&handle, &profile_ref(&id)?, force.unwrap_or(false))
}

/// The ids of the games on the game picker whose names match `query`, best
/// first, matched the same way as a profile's mods.
#[tauri::command]
fn find_games(app: State<'_, App>, query: String) -> Vec<String> {
    let registry = app.pw.registry();
    let games: Vec<&GameDef> = registry
        .games()
        .filter(|entry| !entry.value.hidden)
        .map(|entry| &entry.value)
        .collect();
    let texts: Vec<ModText> = games
        .iter()
        .map(|g| ModText {
            name: &g.name,
            author: None,
            summary: None,
        })
        .collect();
    matching::rank(&texts, &query)
        .into_iter()
        .map(|i| games[i].id.clone())
        .collect()
}

/// The keys of the profile's mods matching `query`, best first; see
/// `patchwork_core::matching`.
#[tauri::command]
async fn find_mods(app: State<'_, App>, id: String, query: String) -> CmdResult<Vec<String>> {
    let found = app.pw.find_mods(&profile_ref(&id)?, &query).map_err(msg)?;
    Ok(found
        .into_iter()
        .map(|(_, m)| mod_key(&m.source, &m.id))
        .collect())
}

/// Pins a mod to `version` (or unpins it with none) and locks the profile,
/// so the new version is fetched and any conflicts show up straight away.
/// A version that has to be downloaded from the browser is queued, like an
/// update (see [`lock_queueing`]).
#[tauri::command]
async fn set_version(
    handle: AppHandle,
    app: State<'_, App>,
    id: String,
    name: String,
    version: Option<String>,
) -> CmdResult<ProfileDetail> {
    let _work = app.work.start()?;
    let r = profile_ref(&id)?;
    app.pw.set_version(&r, &name, version).map_err(msg)?;
    lock_queueing(&handle, &app.pw, &r, &[]).await?;
    profile_detail(&app.pw, id)
}

/// Pins several mods at once, each to its version (or with none, back to
/// Auto), then locks the profile once, as [`set_version`] does for one.
#[tauri::command]
async fn set_versions(
    handle: AppHandle,
    app: State<'_, App>,
    id: String,
    versions: Vec<(String, Option<String>)>,
) -> CmdResult<ProfileDetail> {
    let _work = app.work.start()?;
    let r = profile_ref(&id)?;
    for (name, version) in versions {
        app.pw.set_version(&r, &name, version).map_err(msg)?;
    }
    lock_queueing(&handle, &app.pw, &r, &[]).await?;
    profile_detail(&app.pw, id)
}

/// Says which versions of the game mod `name` works with, as ranges any of
/// which will do (`1.5.97`, `1.6.*`, `>=1.6.640 <1.7`), in place of what its
/// source says; with `None`, goes back to what the source says.
#[tauri::command]
fn set_game_versions(
    app: State<'_, App>,
    id: String,
    name: String,
    versions: Option<Vec<String>>,
) -> CmdResult<ProfileDetail> {
    let versions = versions
        .map(GameVersions::try_from)
        .transpose()
        .map_err(msg)?;
    app.pw
        .set_game_versions(&profile_ref(&id)?, &name, versions)
        .map_err(msg)?;
    profile_detail(&app.pw, id)
}

/// Sets the least stable versions the profile's mods move to on their own
/// (`release`, `beta` or `alpha`).
#[tauri::command]
fn set_profile_channel(
    app: State<'_, App>,
    id: String,
    channel: Channel,
) -> CmdResult<ProfileDetail> {
    app.pw
        .set_profile_channel(&profile_ref(&id)?, channel)
        .map_err(msg)?;
    profile_detail(&app.pw, id)
}

/// Sets the least stable versions mod `name` moves to on its own; with
/// `None`, it follows the profile's again.
#[tauri::command]
fn set_mod_channel(
    app: State<'_, App>,
    id: String,
    name: String,
    channel: Option<Channel>,
) -> CmdResult<ProfileDetail> {
    app.pw
        .set_mod_channel(&profile_ref(&id)?, &name, channel)
        .map_err(msg)?;
    profile_detail(&app.pw, id)
}

/// Says what kind of mod `name` is (one of its game's kinds), in place of
/// what its source says; with `None`, goes back to what the source says.
#[tauri::command]
fn set_mod_kind(
    app: State<'_, App>,
    id: String,
    name: String,
    kind: Option<String>,
) -> CmdResult<ProfileDetail> {
    app.pw
        .set_mod_kind(&profile_ref(&id)?, &name, kind)
        .map_err(msg)?;
    profile_detail(&app.pw, id)
}

/// Sets which dependencies (as `source:id`) mod `name` stands in for, and
/// locks the profile so they're swapped straight away.
#[tauri::command]
async fn set_replaces(
    handle: AppHandle,
    app: State<'_, App>,
    id: String,
    name: String,
    replaces: Vec<String>,
) -> CmdResult<ProfileDetail> {
    let _work = app.work.start()?;
    let r = profile_ref(&id)?;
    app.pw.set_replaces(&r, &name, &replaces).map_err(msg)?;
    lock_queueing(&handle, &app.pw, &r, &[]).await?;
    profile_detail(&app.pw, id)
}

/// Stops pointing out `version` as an update to mod `name`, until a newer
/// one is out.
#[tauri::command]
fn dismiss_update(
    app: State<'_, App>,
    id: String,
    name: String,
    version: String,
) -> CmdResult<ProfileDetail> {
    let r = profile_ref(&id)?;
    app.pw.dismiss_update(&r, &name, &version).map_err(msg)?;
    profile_detail(&app.pw, id)
}

/// Sets whether pinned mod `name` has its updates pointed out at all.
#[tauri::command]
fn set_ignore_updates(
    app: State<'_, App>,
    id: String,
    name: String,
    ignore: bool,
) -> CmdResult<ProfileDetail> {
    let r = profile_ref(&id)?;
    app.pw.set_ignore_updates(&r, &name, ignore).map_err(msg)?;
    profile_detail(&app.pw, id)
}

/// Sets whether mod `name` ignores its soft dependency `ident`, so it isn't
/// pointed out as missing.
#[tauri::command]
fn set_ignored(
    app: State<'_, App>,
    id: String,
    name: String,
    ident: String,
    ignored: bool,
) -> CmdResult<ProfileDetail> {
    let r = profile_ref(&id)?;
    app.pw
        .set_ignored(&r, &name, &ident, ignored)
        .map_err(msg)?;
    profile_detail(&app.pw, id)
}

/// Has the mod the game knows as `need` pointed out again for the mods of
/// profile `id` with `<source>:<id>`s `keys`, which the user said don't
/// need it, though their files say they do (see
/// [`Patchwork::set_not_needed`]).
#[tauri::command]
fn set_needed(
    app: State<'_, App>,
    id: String,
    need: String,
    keys: Vec<String>,
) -> CmdResult<ProfileDetail> {
    let r = profile_ref(&id)?;
    app.pw
        .set_not_needed(&r, &need, &keys, false)
        .map_err(msg)?;
    profile_detail(&app.pw, id)
}

/// Sets whether mod `name` goes without its dependency `dependency` (as
/// `source:id`), which its source says it needs, and locks the profile, so
/// one put back is fetched straight away. See
/// [`patchwork_core::profile::Profile::without`].
#[tauri::command]
async fn set_without(
    handle: AppHandle,
    app: State<'_, App>,
    id: String,
    name: String,
    dependency: String,
    without: bool,
) -> CmdResult<ProfileDetail> {
    let _work = app.work.start()?;
    let r = profile_ref(&id)?;
    let loaded = app.pw.load_profile(&r).map_err(msg)?;
    let m = loaded
        .find(&name)
        .ok_or_else(|| format!("{} has no mod called {name}", loaded.label()))?;
    let key = mod_key(&m.source, &m.id);
    app.pw
        .set_without(&r, &key, &dependency, without)
        .map_err(msg)?;
    lock_queueing(&handle, &app.pw, &r, &[]).await?;
    profile_detail(&app.pw, id)
}

/// Turns dependency `key` (`source:id`) off or on: one that's off stays
/// locked, but isn't deployed. See
/// [`patchwork_core::profile::Profile::disabled_dependencies`]. The window
/// also passes the dependency's `name`, for undo's label.
#[tauri::command]
fn set_dependency_enabled(
    app: State<'_, App>,
    id: String,
    key: String,
    enabled: bool,
) -> CmdResult<ProfileDetail> {
    app.pw
        .set_dependency_enabled(&profile_ref(&id)?, &key, enabled)
        .map_err(msg)?;
    profile_detail(&app.pw, id)
}

/// Pins dependency `key` (`source:id`) to `version` (or unpins it with
/// none) and locks the profile, like [`set_version`] does for a mod. The
/// window also passes the dependency's `name`, for undo's label.
#[tauri::command]
async fn set_dependency_version(
    handle: AppHandle,
    app: State<'_, App>,
    id: String,
    key: String,
    version: Option<String>,
) -> CmdResult<ProfileDetail> {
    let _work = app.work.start()?;
    let r = profile_ref(&id)?;
    app.pw
        .set_dependency_version(&r, &key, version)
        .map_err(msg)?;
    lock_queueing(&handle, &app.pw, &r, &[]).await?;
    profile_detail(&app.pw, id)
}

/// Turns several dependencies (`source:id`) on or off at once, as one
/// change. The window also passes their `names`, for undo's label.
#[tauri::command]
fn set_dependencies_enabled(
    app: State<'_, App>,
    id: String,
    keys: Vec<String>,
    enabled: bool,
) -> CmdResult<ProfileDetail> {
    app.pw
        .set_dependencies_enabled(&profile_ref(&id)?, &keys, enabled)
        .map_err(msg)?;
    profile_detail(&app.pw, id)
}

/// Takes dependency `key` (`source:id`) out: the mods that need it go
/// without it, and the profile's locked again. The window also passes the
/// dependency's `name`, for undo's label.
#[tauri::command]
async fn remove_dependency(
    handle: AppHandle,
    app: State<'_, App>,
    id: String,
    key: String,
) -> CmdResult<ProfileDetail> {
    let _work = app.work.start()?;
    let r = profile_ref(&id)?;
    app.pw.remove_dependency(&r, &key).map_err(msg)?;
    lock_queueing(&handle, &app.pw, &r, &[]).await?;
    profile_detail(&app.pw, id)
}

/// A mod whose locked version changed when the lock was updated.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LockChange {
    name: String,
    /// `None` if it wasn't in the lockfile before, e.g. a new dependency.
    from: Option<String>,
    to: Option<String>,
}

/// Moves the mods in `keys` (as `<source>:<id>`) to their newest versions,
/// along with anything those need newer, and returns what changed. This is
/// what confirming `preview_updates` does. Mods that moved to a new version
/// have new details too, so the next `refresh_details` fetches them.
/// Updates waiting on downloads from the browser are remembered and done
/// along with these (see `Patchwork::update_mods`), so with no `keys` it
/// finishes them once the files are here.
#[tauri::command]
async fn update_mods(
    handle: AppHandle,
    app: State<'_, App>,
    id: String,
    keys: Vec<String>,
) -> CmdResult<UpdatedMods> {
    let _work = app.work.start()?;
    let r = profile_ref(&id)?;
    let before = app.pw.load_lock(&r).map_err(msg)?;
    let after = lock_queueing(&handle, &app.pw, &r, &keys).await?;
    Ok(UpdatedMods {
        changes: lock_changes(&app, before, after),
        queued: app.pw.waiting_updates(&r).map_err(msg)?,
    })
}

/// What `update_mods` did.
#[derive(Serialize)]
struct UpdatedMods {
    changes: Vec<LockChange>,
    /// The mods (as `<source>:<id>`) whose updates are queued until their
    /// files are downloaded from the browser.
    queued: Vec<String>,
}

/// Does the profile's queued updates (see `Patchwork::finish_updates`):
/// what they need from the browser comes as `patchwork://pending`, which
/// opens Activity, until it's all here.
#[tauri::command]
async fn download_updates(
    handle: AppHandle,
    app: State<'_, App>,
    id: String,
) -> CmdResult<ProfileDetail> {
    let _work = app.work.start()?;
    let r = profile_ref(&id)?;
    app.pw
        .finish_updates(&r)
        .await
        .map_err(lock_msg(&handle, &r))?;
    profile_detail(&app.pw, id)
}

/// Downloads what profile `id` has locked that isn't here yet, exactly as
/// locked (see `Patchwork::download_locked`): what has to come from the
/// browser comes as `patchwork://pending`, which opens Activity.
#[tauri::command]
async fn download_missing(
    handle: AppHandle,
    app: State<'_, App>,
    id: String,
) -> CmdResult<ProfileDetail> {
    let _work = app.work.start()?;
    let r = profile_ref(&id)?;
    app.pw
        .download_locked(&r)
        .await
        .map_err(lock_msg(&handle, &r))?;
    profile_detail(&app.pw, id)
}

/// Looks up, on the game's sources, the mods profile `id`'s own files say
/// it needs that haven't been looked for yet, so its issues can name what
/// adding each would add (see [`Patchwork::look_for_needed`]). Whether it
/// found out anything new, so the window shows the profile again. It
/// doesn't wait for other work: it only searches, and keeps what it found
/// in the profile's state.
#[tauri::command]
async fn look_for_needed(app: State<'_, App>, id: String) -> CmdResult<bool> {
    let r = profile_ref(&id)?;
    app.pw.look_for_needed(&r).await.map_err(msg)
}

/// Locks profile `id` in the background after a change, downloading what
/// it's missing, so what its game's checks find in the mods' files (a
/// mod a jar needs, say) shows before it's deployed (see
/// [`Patchwork::lock_ahead`]). Whether it locked, so the window shows the
/// profile again. A mod that has to be downloaded from the browser leaves
/// it for deploying to ask for, rather than opening Activity unasked.
#[tauri::command]
async fn lock_ahead(handle: AppHandle, app: State<'_, App>, id: String) -> CmdResult<bool> {
    let _work = app.work.start()?;
    let r = profile_ref(&id)?;
    let Some(updated) = app.pw.lock_ahead(&r).await.map_err(msg)? else {
        return Ok(false);
    };
    let pending = Pending {
        profile: r.to_string(),
        downloads: updated.waiting,
        queued: true,
    };
    let _ = handle.emit("patchwork://pending", pending);
    Ok(true)
}

/// Calls off mod `name`'s queued update, so it stays at the version it's
/// locked to. If it was queued for a version it's pinned to, it's pinned
/// to the one it's at instead.
#[tauri::command]
async fn unqueue_update(
    handle: AppHandle,
    app: State<'_, App>,
    id: String,
    name: String,
) -> CmdResult<ProfileDetail> {
    let _work = app.work.start()?;
    let r = profile_ref(&id)?;
    let loaded = app.pw.load_profile(&r).map_err(msg)?;
    let m = loaded
        .find(&name)
        .ok_or_else(|| format!("{} has no mod called {name}", loaded.label()))?;
    let key = mod_key(&m.source, &m.id);
    let locked = app
        .pw
        .load_lock(&r)
        .map_err(msg)?
        .and_then(|lock| lock.mods.into_iter().find(|l| l.key() == key));
    app.pw.unqueue_update(&r, &key).map_err(msg)?;
    if let (Some(pin), Some(locked)) = (&m.version, locked)
        && locked.requested.as_ref() != Some(pin)
    {
        app.pw
            .set_version(&r, &name, locked.requested.or(locked.version))
            .map_err(msg)?;
    }
    lock_queueing(&handle, &app.pw, &r, &[]).await?;
    profile_detail(&app.pw, id)
}

/// What moved between two lockfiles, marking the mods that did as needing
/// their details again.
fn lock_changes(app: &App, before: Option<Lockfile>, after: Lockfile) -> Vec<LockChange> {
    let mut changed = Vec::new();
    let changes = after
        .mods
        .into_iter()
        .filter_map(|m| {
            let key = m.key();
            let old = before
                .iter()
                .flat_map(|l| &l.mods)
                .find(|l| l.has_key(&key));
            match old {
                Some(old) if old.version == m.version && old.hash == m.hash => None,
                _ => {
                    changed.push(key);
                    Some(LockChange {
                        name: m.name,
                        from: old.and_then(|o| o.version.clone()),
                        to: m.version,
                    })
                }
            }
        })
        .collect();
    app.details.outdate(&after.game.id, changed);
    changes
}

/// A mod that's been added, and the profile with it.
#[derive(Serialize)]
struct Added {
    name: String,
    profile: ProfileDetail,
}

#[tauri::command]
async fn add_mod(
    app: State<'_, App>,
    id: String,
    source: String,
    mod_id: String,
    version: Option<String>,
    enabled: Option<bool>,
    channel: Option<Channel>,
) -> CmdResult<Added> {
    let _work = app.work.start()?;
    let spec = ModSpec {
        source,
        id: mod_id,
        version,
    };
    let profile = profile_ref(&id)?;
    let added = app
        .pw
        .add_mod(&profile, spec, None, enabled.unwrap_or(true))
        .await
        .map_err(msg)?;
    if channel.is_some() {
        app.pw
            .set_mod_channel(&profile, &added.name, channel)
            .map_err(msg)?;
    }
    Ok(Added {
        name: added.name,
        profile: profile_detail(&app.pw, id)?,
    })
}

/// A link the user pasted, as the mod it's for, with the files it could
/// be added as if there's a choice to make.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Linked {
    source: String,
    id: String,
    version: Option<String>,
    choices: Vec<FileChoice>,
}

/// Which source a link pasted for `game` is for, without looking anything
/// up, so the Mods tab's search box can say where Enter adds it from. None
/// when no source recognizes it.
#[tauri::command]
fn link_source(app: State<'_, App>, game: String, link: String) -> Option<String> {
    app.pw.parse_link(&game, &link).ok().map(|spec| spec.source)
}

#[tauri::command]
async fn parse_link(app: State<'_, App>, id: String, link: String) -> CmdResult<Linked> {
    let profile = profile_ref(&id)?;
    let loaded = app.pw.load_profile(&profile).map_err(msg)?;
    let spec = app.pw.parse_link(&loaded.game, &link).map_err(msg)?;
    let choices = app.pw.file_choices(&profile, &spec).await.map_err(msg)?;
    Ok(Linked {
        source: spec.source,
        id: spec.id,
        version: spec.version,
        choices,
    })
}

/// The files mod `mod_id` from `source` could be added to profile `id` as,
/// when there's a choice, like a Nexus mod with a plugin and a preloader.
#[tauri::command]
async fn file_choices(
    app: State<'_, App>,
    id: String,
    source: String,
    mod_id: String,
) -> CmdResult<Vec<FileChoice>> {
    let spec = ModSpec {
        source,
        id: mod_id,
        version: None,
    };
    app.pw
        .file_choices(&profile_ref(&id)?, &spec)
        .await
        .map_err(msg)
}

/// The versions mod `mod_id` from `source` could be added to profile `id`
/// at, newest first, for the Add mods tab's options; none when the source
/// doesn't list versions.
#[tauri::command]
async fn mod_versions(
    app: State<'_, App>,
    id: String,
    source: String,
    mod_id: String,
) -> CmdResult<Option<Vec<UiVersion>>> {
    let pw = &app.pw;
    if !pw.lists_versions(&source).map_err(msg)? {
        return Ok(None);
    }
    let loaded = pw.load_profile(&profile_ref(&id)?).map_err(msg)?;
    let lookup = pw.lookup(&loaded).map_err(msg)?;
    let versions = pw.versions(&lookup, &source, &mod_id).await.map_err(msg)?;
    let summary = pw
        .known_summary(&loaded.game, &source, &mod_id)
        .and_then(|k| k.summary);
    let names: Vec<&str> = [
        Some(mod_id.as_str()),
        summary.as_ref().map(|s| s.name.as_str()),
    ]
    .into_iter()
    .flatten()
    .collect();
    Ok(Some(ui_versions(
        &versions,
        &VersionLabels::new(pw, &lookup),
        &names,
    )))
}

/// A search of one source, from the Add mods tab.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Search {
    game: String,
    source: String,
    text: String,
    /// A sort's id, or what it orders by (see `SearchSort::find`).
    sort: Option<String>,
    /// Category ids; mods must be in at least one of them.
    categories: Vec<String>,
    /// Category ids; mods in any of them are left out.
    excluded_categories: Vec<String>,
    /// Kinds of mod (see `GameDef::kinds`); mods must be one of them, for
    /// sources that can tell. Empty for any kind.
    #[serde(default)]
    kinds: Vec<String>,
    page: u32,
    /// The profile mods are being found for, if one's open: only those
    /// that run on what it runs on are shown, for sources that can tell.
    #[serde(default)]
    profile: Option<String>,
}

/// A page of search results, with which of them are hidden.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FoundPage {
    #[serde(flatten)]
    page: SearchPage,
    /// The ids of the items hidden from the Add mods tab: by the registry's
    /// `hidden` entry for the source, or by the user (see `set_mod_hidden`).
    hidden: Vec<String>,
}

#[tauri::command]
async fn search(app: State<'_, App>, query: Search) -> CmdResult<FoundPage> {
    search_with(&app, query, None).await
}

/// [`search`] for mods that could replace one of profile `id`'s once it's
/// switched to `picks` (as `plan_profile_env` takes them): only those that
/// run on what it'd run on, for sources that can tell.
#[tauri::command]
async fn search_profile_replacement(
    app: State<'_, App>,
    id: String,
    picks: std::collections::BTreeMap<String, Option<String>>,
    query: Search,
) -> CmdResult<FoundPage> {
    search_with(&app, query, Some((profile_ref(&id)?, picks))).await
}

/// [`search`], or with `switching` (a profile and the env picks it's being
/// switched to), [`search_profile_replacement`].
async fn search_with(
    app: &App,
    query: Search,
    switching: Option<(
        ProfileRef,
        std::collections::BTreeMap<String, Option<String>>,
    )>,
) -> CmdResult<FoundPage> {
    let Search {
        game,
        source,
        text,
        sort,
        categories,
        excluded_categories,
        kinds,
        page,
        profile,
    } = query;
    let profile = profile.as_deref().map(profile_ref).transpose()?;
    let query = SearchQuery {
        text: Some(text),
        sort,
        categories,
        excluded_categories,
        kinds,
        page,
    };
    // a broken entry just hides nothing; the registry test catches it
    let defaults = HiddenMods::of(&app.pw.registry(), &source).unwrap_or_default();
    // and so does what the game does itself, which nobody needs to add
    let provided = app.pw.provided(&game).unwrap_or_default();
    let page = match &switching {
        None => match &profile {
            Some(profile) => app.pw.search_for(profile, &source, &query).await,
            None => app.pw.search(&game, &source, &query).await,
        },
        Some((profile, picks)) => {
            app.pw
                .search_for_migration(profile, picks, &source, &query)
                .await
        }
    }
    .map_err(msg)?;
    let prefs = themes::GuiPrefs::load(&app.pw.paths().config).unwrap_or_default();
    let chosen = prefs.hidden_mods.get(&game);
    let hidden = page
        .items
        .iter()
        .filter(|item| {
            let key = format!("{}:{}", item.source, item.id);
            chosen
                .and_then(|c| c.get(&key).copied())
                .unwrap_or_else(|| defaults.hides(&item.id) || provided.provides(&key))
        })
        .map(|item| item.id.clone())
        .collect();
    Ok(FoundPage { page, hidden })
}

/// Hides mod `key` (`source:id`) of `game` from the Add mods tab, or shows
/// it again, even if the registry hides it by default.
#[tauri::command]
fn set_mod_hidden(app: State<'_, App>, game: String, key: String, hidden: bool) -> CmdResult<()> {
    let config = &app.pw.paths().config;
    let mut file = themes::GuiPrefs::load(config)?;
    file.hidden_mods
        .entry(game)
        .or_default()
        .insert(key, hidden);
    Ok(file.save(config)?)
}

/// The categories `source`'s searches for `game` can be narrowed by.
#[tauri::command]
async fn search_categories(
    app: State<'_, App>,
    game: String,
    source: String,
) -> CmdResult<Vec<Category>> {
    app.pw.search_categories(&game, &source).await.map_err(msg)
}

/// Locks and deploys profile `id` in one go, without asking first. With
/// `verify`, every deployed file is read to check it hasn't changed, like `patchwork deploy --verify`. `cancel_job` stops it.
/// With `for_play`, Play is deploying it, so for a game set to have mods
/// only while it's played from patchwork, it's only for this play.
#[tauri::command]
async fn deploy(
    handle: AppHandle,
    app: State<'_, App>,
    id: String,
    verify: Option<bool>,
    for_play: Option<bool>,
) -> CmdResult<Deployed> {
    let _work = app.work.start()?;
    let job = Job::start(&app).await;
    let check = if verify == Some(true) {
        Check::Full
    } else {
        Check::Quick
    };
    let r = profile_ref(&id)?;
    // Updates queued while they wait on downloads are done first, so
    // deploying is when those are downloaded.
    if !app.pw.waiting_updates(&r).map_err(msg)?.is_empty() {
        app.pw
            .finish_updates(&r)
            .await
            .map_err(lock_msg(&handle, &r))?;
    }
    let plan = app.pw.plan_deploy_checked(&r, check, &job.0).await;
    release_memory();
    let mut plan = match plan {
        Ok(plan) => plan,
        Err(patchwork_core::Error::Cancelled) => return Ok(Deployed::Cancelled { partway: false }),
        Err(e) => return Err(lock_msg(&handle, &r)(e)),
    };
    // taken back out once the game's exited, if it's set to be
    if for_play == Some(true) {
        app.pw.for_play(&mut plan).map_err(msg)?;
    }
    apply_cancellable(handle, plan, job.0.clone()).await
}

/// How a deploy or undeploy went.
#[derive(Serialize)]
#[serde(
    tag = "outcome",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum Deployed {
    Done {
        /// How many files were placed or removed.
        changes: usize,
        /// How many files are deployed now.
        files: usize,
        /// The ones that were already in place.
        unchanged: usize,
        warnings: Vec<String>,
    },
    /// Called off by `cancel_job`, `partway` through changing files in the
    /// game, or before anything changed.
    Cancelled { partway: bool },
}

/// The deploy, undeploy or keep-up-to-date pass that's running, which
/// `cancel_job` stops, holding its turn at the game's files (`App::jobs`)
/// until it's dropped.
struct Job<'a>(
    Cancel,
    &'a App,
    #[allow(dead_code)] tokio::sync::MutexGuard<'a, ()>,
);

impl<'a> Job<'a> {
    /// Starts a job once the one running (a pass keeping profiles up to
    /// date, say) has finished.
    async fn start(app: &'a App) -> Self {
        let turn = app.jobs.lock().await;
        Self::with(app, turn)
    }

    /// Starts a job, unless one's running.
    fn try_start(app: &'a App) -> Option<Self> {
        let turn = app.jobs.try_lock().ok()?;
        Some(Self::with(app, turn))
    }

    fn with(app: &'a App, turn: tokio::sync::MutexGuard<'a, ()>) -> Self {
        let cancel = Cancel::default();
        *app.job.lock().unwrap() = Some(cancel.clone());
        Job(cancel, app, turn)
    }
}

impl Drop for Job<'_> {
    fn drop(&mut self) {
        let mut job = self.1.job.lock().unwrap();
        if job.as_ref().is_some_and(|c| c.same(&self.0)) {
            *job = None;
        }
    }
}

/// Stops the deploy or undeploy that's running, if there is one, before
/// the next file. One that's still working out what to deploy hasn't
/// changed anything yet.
#[tauri::command]
fn cancel_job(app: State<'_, App>) {
    if let Some(cancel) = &*app.job.lock().unwrap() {
        cancel.cancel();
    }
}

/// Applies `plan` off the async runtime's threads, stopping before the
/// next file once `cancel` is cancelled.
async fn apply_cancellable(
    handle: AppHandle,
    plan: DeployPlan,
    cancel: Cancel,
) -> CmdResult<Deployed> {
    tauri::async_runtime::spawn_blocking(move || {
        let app = handle.state::<App>();
        let (changes, unchanged) = (plan.ops.len(), plan.unchanged);
        let warnings = plan.warnings.clone();
        let result = app.pw.apply_cancellable(&plan, &cancel);
        drop(plan);
        release_memory();
        match result {
            Ok(state) => Ok(Deployed::Done {
                changes,
                files: state.files.len(),
                unchanged,
                warnings,
            }),
            Err(patchwork_core::Error::Cancelled) => Ok(Deployed::Cancelled { partway: true }),
            Err(e) => Err(tr!("deploy-failed-partway", error = e.to_string()).into()),
        }
    })
    .await
    .map_err(msg)?
}

/// Hands memory freed since the last call back to the OS. Building a deploy
/// can take gigabytes (converting Hitman's entities, say), and glibc keeps
/// what's freed in its per-thread arenas instead, so the GUI would hold on
/// to all of it until it quits.
fn release_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: malloc_trim only releases free memory; it has no preconditions.
    unsafe {
        libc::malloc_trim(0);
    }
}

/// Works out how to take everything patchwork deployed back out of `game`,
/// or out of wherever profile `id` is deployed to (its instance, if it has
/// one), like `patchwork undeploy`, to be confirmed with `apply_plan` as
/// well.
#[tauri::command]
fn plan_undeploy(app: State<'_, App>, game: String, id: Option<String>) -> CmdResult<PlanSummary> {
    let target = match id {
        Some(id) => {
            let loaded = app.pw.load_profile(&profile_ref(&id)?).map_err(msg)?;
            app.pw.deploy_target(&loaded).map_err(msg)?
        }
        None => DeployTarget::Game(game),
    };
    let plan = app.pw.plan_undeploy(&target).map_err(msg)?;
    Ok(hold_plan(&app, plan))
}

/// Keeps `plan` for `apply_plan` and summarises it for the UI.
fn hold_plan(app: &App, plan: DeployPlan) -> PlanSummary {
    let summary = PlanSummary::of(&plan);
    *app.plan.lock().unwrap() = Some(plan);
    summary
}

/// Applies the plan from `plan_undeploy`. `cancel_job` stops it.
#[tauri::command]
async fn apply_plan(handle: AppHandle, app: State<'_, App>) -> CmdResult<Deployed> {
    let _work = app.work.start()?;
    let job = Job::start(&app).await;
    let plan = app
        .plan
        .lock()
        .unwrap()
        .take()
        .ok_or_else(|| tr!("undeploy-nothing-waiting"))?;
    apply_cancellable(handle, plan, job.0.clone()).await
}

/// Starts the game of the profile `id` the way `option` says (by id), or
/// the default way, like `patchwork launch --no-deploy`: deploying first
/// is up to the UI. Says how it was started, with a warning if Steam is
/// needed and isn't running.
///
/// With `vanilla`, it starts the game with nothing of patchwork's in it,
/// for a profile deployed to the game's own folder: the UI undeploys
/// first, and this refuses if anything's still deployed there. The
/// profile isn't marked played, and nothing the game changes is read back
/// into it.
#[tauri::command]
async fn launch_game(
    handle: AppHandle,
    app: State<'_, App>,
    id: String,
    option: Option<String>,
    vanilla: Option<bool>,
) -> CmdResult<Launched> {
    let _work = app.work.start()?;
    let vanilla = vanilla.unwrap_or(false);
    let r = profile_ref(&id)?;
    let loaded = app.pw.load_profile(&r).map_err(msg)?;
    let game = loaded.game.clone();
    if vanilla {
        if app.pw.uses_instance(&loaded).map_err(msg)? {
            return Err(tr!("vanilla-instance", profile = loaded.label()).into());
        }
        let target = app.pw.deploy_target(&loaded).map_err(msg)?;
        if !app.pw.deploy_state(&target).map_err(msg)?.files.is_empty() {
            return Err(tr!("vanilla-deployed").into());
        }
    }
    let target = app.pw.deploy_target(&loaded).map_err(msg)?;
    // not set up again under it, nor started twice
    {
        let target = target.clone();
        let check = handle.clone();
        tauri::async_runtime::spawn_blocking(move || {
            check.state::<App>().pw.not_already_running(&target)
        })
        .await
        .map_err(msg)?
        .map_err(msg)?;
    }
    // a profile's own instance has the game set up in it first, or again
    // if something it leaves to Auto has moved on
    let mut moved = Vec::new();
    if !vanilla && app.pw.provision_due(&r).await.map_err(msg)? {
        moved = app.pw.provision(&r).await.map_err(msg)?.moved;
    }
    let launch = app
        .pw
        .plan_profile_launch(&r, option.as_deref(), None)
        .await
        .map_err(msg)?;
    let name = app
        .pw
        .profile_launch_options(&loaded)
        .map_err(msg)?
        .into_iter()
        .flatten()
        .find(|o| o.id == launch.option)
        .map_or(launch.option.clone(), |o| o.name);
    let log = app.pw.paths().launch_log(&game);
    // what's deployed only for this play comes out once the game's exited,
    // which, unless Steam was handed it, is when what's started exits
    if !vanilla {
        let _ = app.pw.play_started(&target);
    }
    let gone = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let handed_over = matches!(launch.via, Via::Steam { .. });
    // it watches the game start for a few seconds, and says if it stops
    // after that
    let exited = {
        let (game, name, profile) = (game.clone(), name.clone(), r.clone());
        let (handle, gone) = (handle.clone(), gone.clone());
        move |status: std::process::ExitStatus, ran: std::time::Duration| {
            if !handed_over {
                gone.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            // what it changed in config files, so synced settings it
            // changed show as out of sync straight away
            if !vanilla && let Err(e) = handle.state::<App>().pw.read_back_for(&profile) {
                eprintln!("couldn't read back settings changed in game: {e}");
            }
            // and what mods wrote in theirs on their first run, which
            // stands in for defaults the files don't name
            if !vanilla && let Err(e) = handle.state::<App>().pw.note_config_defaults(&profile) {
                eprintln!("couldn't note what config files first had: {e}");
            }
            let _ = handle.emit(
                "patchwork://game-exited",
                GameExited {
                    game,
                    profile: profile.to_string(),
                    name,
                    ok: status.success(),
                    status: match status.code() {
                        Some(code) => tr!("launch-exit-code", code = code),
                        None => status.to_string(),
                    },
                    seconds: ran.as_secs(),
                },
            );
        }
    };
    let (launch, started) = tauri::async_runtime::spawn_blocking(move || {
        let started = launch.spawn_then(&log, exited);
        (launch, started)
    })
    .await
    .map_err(msg)?;
    let started = match started {
        Ok(started) => started,
        Err(e) => {
            if !vanilla {
                let (handle, target) = (handle.clone(), target.clone());
                let _ =
                    tauri::async_runtime::spawn_blocking(move || play::failed(&handle, &target))
                        .await;
            }
            return Err(msg(e));
        }
    };
    // only for telling it's running, and the profile overview, so not worth
    // failing over
    let _ = app.pw.record_launch(&target, &launch, &started);
    if !vanilla {
        let _ = app.pw.mark_played(&r);
        if play::deployed_for_play(&app, &target) {
            play::follow(handle.clone(), target, gone);
        }
    }
    let (via, runner) = match &launch.via {
        Via::Steam { .. } => ("steam", ""),
        Via::Direct => ("direct", ""),
        Via::Proton { .. } => ("proton", ""),
        Via::Wine { .. } => ("wine", ""),
        Via::Runner { name } => ("runner", name.as_str()),
        Via::Java { .. } => ("java", ""),
    };
    let mut said = match started.added_overrides.is_empty() {
        true => tr!(
            "launch-started",
            name = name.as_str(),
            via = via,
            runner = runner
        ),
        false => tr!(
            "launch-started-overrides",
            name = name.as_str(),
            via = via,
            runner = runner,
            dlls = patchwork_core::i18n::and_list(&started.added_overrides)
        ),
    };
    if launch.needs_steam() && launch::steam_running() == Some(false) {
        said = tr!("launch-no-steam", started = said);
    }
    Ok(Launched { said, moved })
}

/// Whether profile `id`'s game is running where it's deployed to (its
/// instance, or the game's folder), and its processes.
#[tauri::command]
async fn game_status(
    handle: AppHandle,
    app: State<'_, App>,
    id: String,
) -> CmdResult<patchwork_core::GameStatus> {
    let r = profile_ref(&id)?;
    let target = app
        .pw
        .deploy_target(&app.pw.load_profile(&r).map_err(msg)?)
        .map_err(msg)?;
    tauri::async_runtime::spawn_blocking(move || handle.state::<App>().pw.game_status(&target))
        .await
        .map_err(msg)?
        .map_err(msg)
}

/// Stops profile `id`'s game (see `Patchwork::stop_game`), once the window
/// has said that what it hasn't saved will be lost. Fails if some of it
/// couldn't be ended.
#[tauri::command]
async fn stop_game(handle: AppHandle, app: State<'_, App>, id: String) -> CmdResult<()> {
    let r = profile_ref(&id)?;
    let target = app
        .pw
        .deploy_target(&app.pw.load_profile(&r).map_err(msg)?)
        .map_err(msg)?;
    stop_target(handle, target).await
}

/// Stops the game running in `target`.
pub(crate) async fn stop_target(handle: AppHandle, target: DeployTarget) -> CmdResult<()> {
    let stopped =
        tauri::async_runtime::spawn_blocking(move || handle.state::<App>().pw.stop_game(&target))
            .await
            .map_err(msg)?
            .map_err(msg)?;
    if stopped.left.is_empty() {
        return Ok(());
    }
    let names: Vec<String> = stopped.left.iter().map(|p| p.name.clone()).collect();
    Err(tr!(
        "stop-game-left",
        count = names.len(),
        names = patchwork_core::i18n::and_list(&names)
    )
    .into())
}

/// What `launch_game` did: how it started the game, and what that set up
/// in the profile's instance with a newer value than before, for axes
/// left to Auto.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Launched {
    said: String,
    moved: Vec<patchwork_core::EnvMove>,
}

/// A game `launch_game` started has stopped, sent to the window as
/// `patchwork://game-exited`.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct GameExited {
    game: String,
    /// The profile it was started for, by id.
    profile: String,
    /// How it was started, as the launch option's name.
    name: String,
    /// Whether it says it ended fine.
    ok: bool,
    /// How it ended, like "exit code 1".
    status: String,
    /// How long it ran.
    seconds: u64,
}

/// What a game printed the last time patchwork started it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LaunchLog {
    path: String,
    /// The lines that say why it failed, if it did (see `log_excerpt`).
    excerpt: Vec<String>,
    /// All of it, or its end if it's long.
    text: String,
    /// Whether `text` leaves the start out.
    cut: bool,
    /// The crash report the game says it saved, if it's there (see
    /// `launch::crash_report_path`).
    crash_report: Option<String>,
}

/// The log of the last time `game` was started, if it has been.
#[tauri::command]
async fn launch_log(app: State<'_, App>, game: String) -> CmdResult<Option<LaunchLog>> {
    const MOST: usize = 512 * 1024;
    let path = app.pw.paths().launch_log(&game);
    tauri::async_runtime::spawn_blocking(move || {
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(msg(format!("{}: {e}", path.display()))),
        };
        let all = String::from_utf8_lossy(&bytes);
        let cut = all.len() > MOST;
        let text = if cut {
            let mut start = all.len() - MOST;
            while !all.is_char_boundary(start) {
                start += 1;
            }
            // from the start of a line
            let start = all[start..].find('\n').map_or(start, |i| start + i + 1);
            all[start..].to_owned()
        } else {
            all.clone().into_owned()
        };
        let crash_report = launch::crash_report_path(&all)
            .filter(|p| p.is_file())
            .map(|p| p.display().to_string());
        Ok(Some(LaunchLog {
            path: path.display().to_string(),
            excerpt: launch::log_excerpt(&all),
            text,
            cut,
            crash_report,
        }))
    })
    .await
    .map_err(msg)?
}

/// Opens `game`'s launch log in whatever opens text files.
#[tauri::command]
fn open_launch_log(app: State<'_, App>, game: String) -> CmdResult<()> {
    let path = app.pw.paths().launch_log(&game);
    if !path.is_file() {
        return Err(msg(format!("{} isn't there", path.display())));
    }
    tauri_plugin_opener::open_path(&path, None::<&str>).map_err(msg)
}

/// Opens the crash report `game`'s launch log says it saved, in whatever
/// opens text files. Worked out from the log again, so the window can't
/// open just any file.
#[tauri::command]
fn open_crash_report(app: State<'_, App>, game: String) -> CmdResult<()> {
    let log = app.pw.paths().launch_log(&game);
    let text = std::fs::read(&log).map_err(|e| msg(format!("{}: {e}", log.display())))?;
    let report = launch::crash_report_path(&String::from_utf8_lossy(&text))
        .filter(|p| p.is_file())
        .ok_or_else(|| msg("the game's log doesn't name a crash report that's there"))?;
    tauri_plugin_opener::open_path(&report, None::<&str>).map_err(msg)
}

// Downloads the user has to start themselves (see `patchwork://pending`).

/// Locks the profile, e.g. once the user has seen to its pending downloads.
#[tauri::command]
async fn lock_profile(
    handle: AppHandle,
    app: State<'_, App>,
    id: String,
) -> CmdResult<ProfileDetail> {
    let _work = app.work.start()?;
    let r = profile_ref(&id)?;
    app.pw
        .lock(&r, false)
        .await
        .map_err(lock_msg(&handle, &r))?;
    profile_detail(&app.pw, id)
}

/// Uses a file the user downloaded themselves for a pending download.
#[tauri::command]
fn provide_download(app: State<'_, App>, pending: PendingDownload, path: String) -> CmdResult<()> {
    let _work = app.work.start()?;
    app.pw
        .provide(&pending, std::path::Path::new(&path))
        .map_err(msg)?;
    Ok(())
}

/// Watches the browser's downloads folder for `pending`, in place of what
/// it watched for before (nothing, to stop), taking each file that turns up
/// there (see download_watch.rs). Gives the folder, for choosing a file
/// from.
#[tauri::command]
fn watch_downloads(
    handle: AppHandle,
    app: State<'_, App>,
    pending: Vec<PendingDownload>,
) -> Option<String> {
    app.download_watch.set(&handle, pending);
    let dir = app.pw.paths().browser_downloads.as_ref()?;
    Some(dir.to_string_lossy().into_owned())
}

/// The downloads that have run, newest first, for Activity's Recent.
#[tauri::command]
fn download_history(app: State<'_, App>) -> Vec<DownloadRecord> {
    app.pw.download_history()
}

/// Forgets the downloads that have run.
#[tauri::command]
fn clear_download_history(app: State<'_, App>) -> CmdResult<()> {
    app.pw.clear_download_history().map_err(msg)
}

/// How a link from the browser went, sent to the window as
/// `patchwork://link`. Once patchwork knows which file a link is for, the
/// events say so, and `Downloading` gives the `name` its progress comes
/// under in `patchwork://event`.
#[derive(Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum LinkEvent {
    Downloading {
        file: SourceFile,
        name: String,
    },
    Downloaded {
        file: SourceFile,
    },
    Failed {
        file: Option<SourceFile>,
        message: String,
    },
}

/// Downloads what each link from the browser is for, like Nexus's
/// `nxm://` ones, in the background.
fn accept_links(handle: &AppHandle, links: Vec<tauri::Url>) {
    for link in links {
        let handle = handle.clone();
        tauri::async_runtime::spawn(async move {
            // the key in the link is only good for this download, but
            // still isn't worth printing
            let shown = link.as_str().split('?').next().unwrap_or_default();
            let event = accept_link(&handle, &link).await;
            match &event {
                LinkEvent::Failed { message, .. } => eprintln!("link {shown}: {message}"),
                _ => eprintln!("link {shown}: downloaded"),
            }
            let _ = handle.emit("patchwork://link", event);
        });
    }
}

/// Downloads what `link` is for, telling the window when it starts, and
/// gives how it went.
async fn accept_link(handle: &AppHandle, link: &tauri::Url) -> LinkEvent {
    let failed = |file: Option<&SourceFile>, message: String| LinkEvent::Failed {
        file: file.cloned(),
        message,
    };
    let app = handle.state::<App>();
    let _work = match app.work.start() {
        Ok(work) => work,
        Err(e) => return failed(None, e.to_string()),
    };
    let linked = match app.pw.link_file(link.as_str()).await {
        Ok(Some(linked)) => linked,
        Ok(None) => return failed(None, tr!("link-unknown", link = link.as_str())),
        Err(e) => return failed(None, e.to_string()),
    };
    let _ = handle.emit(
        "patchwork://link",
        LinkEvent::Downloading {
            file: linked.file.clone(),
            name: linked.name.clone(),
        },
    );
    match app.pw.download_linked(&linked).await {
        Ok(()) => LinkEvent::Downloaded { file: linked.file },
        Err(e) => failed(Some(&linked.file), e.to_string()),
    }
}

/// The built-in look. It always loads first, straight from the binary, so
/// changes to it reach everyone; users' own CSS goes in files loaded after it.
const BUILTIN_CSS: &str = include_str!("default.css");

/// The Compact density, for every theme; see its comment.
const COMPACT_CSS: &str = include_str!("compact.css");

/// Written out as `<config>/themes/user.css` when that file doesn't exist,
/// so users can see what there is to change.
const USER_CSS: &str = include_str!("user.css");

/// The CSS to load, in order: `builtin`, then `global`, `density`, `game`
/// and `user`.
#[derive(Serialize)]
struct Theme {
    builtin: &'static str,
    /// The Compact density's rules, which apply only while it's picked.
    density_css: &'static str,
    /// The theme picked for every game, unless `game` takes its place.
    global: Option<AppliedTheme>,
    /// The open game's own theme.
    game: Option<AppliedTheme>,
    /// The open game's colour, between `global` and `game`.
    accent: Option<themes::AccentColors>,
    /// `<config>/themes/user.css`, the user's own changes, last of all.
    user: Option<String>,
    /// Light, dark or as the system is.
    mode: themes::ModePref,
    /// Whether to stop what moves whatever the system says.
    reduce_motion: bool,
    /// How tightly things are packed.
    density: themes::Density,
    /// Whether the expanded sidebar shows the game's picture.
    sidebar_picture: themes::SidebarPicture,
    /// Which way swiping between the game picker and a game goes.
    swipe: themes::Swipe,
    /// The modes the themes in use have looks for; empty for either.
    modes: Vec<themes::Mode>,
    /// Themes or preferences that couldn't be read.
    problems: Vec<String>,
}

#[derive(Serialize)]
struct AppliedTheme {
    id: String,
    name: String,
    css: String,
    /// For the picker's preview, which works out the modes again.
    modes: Vec<themes::Mode>,
    layer: bool,
    /// Its settings and their values, which theme.js turns into CSS.
    options: Vec<theme_options::ThemeOption>,
    values: std::collections::BTreeMap<String, theme_options::OptionValue>,
}

/// The themes there are, and the preferences that pick between them.
#[derive(Serialize)]
struct ThemeList {
    themes: Vec<themes::ThemeInfo>,
    prefs: themes::ThemePrefs,
    problems: Vec<String>,
}

/// The `themes/` folder of each registry layer after the built-in one, in
/// order, ending with the user's own `<config>/themes`.
fn theme_dirs(paths: &Paths) -> Vec<(themes::ThemeOrigin, std::path::PathBuf)> {
    let (layers, _) = patchwork_core::registry::Registry::layers(paths);
    layers
        .into_iter()
        .map(|(origin, dir)| {
            let origin = match origin {
                patchwork_core::registry::Origin::User => themes::ThemeOrigin::User,
                _ => themes::ThemeOrigin::Registry,
            };
            (origin, dir.join("themes"))
        })
        .collect()
}

/// Every theme (writing the files that should be in `<config>/themes`
/// first), the `gui.toml` preferences, and anything that went wrong.
fn load_themes(app: &App) -> (themes::Catalog, themes::ThemePrefs, Vec<String>) {
    let config = &app.pw.paths().config;
    let dir = config.join("themes");
    let mut problems = Vec::new();
    if let Err(e) = write_theme_files(&dir) {
        problems.push(format!(
            "couldn't write the theme files in {}: {e}",
            dir.display()
        ));
    }
    let registry = app.pw.registry();
    let dirs = theme_dirs(app.pw.paths());
    let mut catalog = themes::Catalog::load(&dirs, &|id| registry.game(id).is_ok());
    let prefs = match themes::GuiPrefs::load(config) {
        Ok(p) => p.theme,
        Err(e) => {
            problems.push(e);
            themes::ThemePrefs::default()
        }
    };
    catalog.set_values(&prefs);
    (catalog, prefs, problems)
}

/// The themes to use with `game` open. `pick`, when given, is used as the
/// theme picked for `game` instead of what `gui.toml` says, for a preview:
/// a value of `[theme.games]`, or `""` for none. Async so that it doesn't
/// hold up the window, since opening a game asks for it every time (see
/// theme.js).
#[tauri::command]
async fn theme(
    app: State<'_, App>,
    game: Option<String>,
    pick: Option<String>,
) -> CmdResult<Theme> {
    Ok(theme_for(&app, game, pick))
}

fn theme_for(app: &App, game: Option<String>, pick: Option<String>) -> Theme {
    let (catalog, mut prefs, mut problems) = load_themes(app);
    if let (Some(game), Some(pick)) = (&game, pick) {
        if pick.is_empty() {
            prefs.games.remove(game);
        } else {
            prefs.games.insert(game.clone(), pick);
        }
    }
    let registry = app.pw.registry();
    let accent = game
        .as_deref()
        .and_then(|g| registry.game(g).ok())
        .and_then(|g| g.value.accent.as_ref());
    let resolved = catalog.resolve(&prefs, game.as_deref(), accent);
    problems.extend(catalog.problems.iter().cloned());
    problems.extend(resolved.problems.iter().cloned());
    let applied = |t: &themes::ThemeInfo| AppliedTheme {
        id: t.id.clone(),
        name: t.name.clone(),
        css: t.css.clone(),
        modes: t.modes.clone(),
        layer: t.layer,
        options: t.options.clone(),
        values: t.values.clone(),
    };
    let path = app.pw.paths().config.join("themes").join("user.css");
    let user = match std::fs::read_to_string(&path) {
        Ok(css) => Some(css),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => {
            problems.push(format!("couldn't read {}: {e}", path.display()));
            None
        }
    };
    Theme {
        builtin: BUILTIN_CSS,
        density_css: COMPACT_CSS,
        mode: prefs.mode,
        reduce_motion: prefs.reduce_motion,
        density: prefs.density,
        sidebar_picture: prefs.sidebar_picture,
        swipe: prefs.swipe,
        modes: resolved.modes(),
        global: resolved.global.map(applied),
        game: resolved.game.map(applied),
        accent: resolved.accent,
        user,
        problems,
    }
}

/// Saves the `[theme]` preferences in `gui.toml`.
#[tauri::command]
fn set_theme_prefs(app: State<'_, App>, prefs: themes::ThemePrefs) -> CmdResult<()> {
    let config = &app.pw.paths().config;
    let mut file = themes::GuiPrefs::load(config)?;
    // Keep keys the frontend didn't send back.
    let rest = std::mem::take(&mut file.theme.rest);
    file.theme = themes::ThemePrefs { rest, ..prefs };
    Ok(file.save(config)?)
}

/// Pins `game` to the top of the game picker, or unpins it.
/// Whether the user would hear about a followed mod's new versions, and if
/// not, why not.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Followed {
    /// Why no notification would come, if one wouldn't: `daemon` (it
    /// isn't installed), `check` (the update check is off) or
    /// `notifications` (they're off), as `mods-followed-unheard` takes it.
    unheard: Option<&'static str>,
}

/// Follows the mod `source:id`, or stops following it.
#[tauri::command]
fn set_followed(
    app: State<'_, App>,
    source: String,
    id: String,
    follow: bool,
) -> CmdResult<Followed> {
    let paths = app.pw.paths();
    patchwork_core::follow::set_followed(paths, &source, &id, follow).map_err(msg)?;
    let settings = patchwork_daemon::DaemonSettings::load(paths).map_err(msg)?;
    let updates = settings.task("updates");
    let unheard = if !follow {
        None
    } else if patchwork_daemon::service::installed()
        .map_err(msg)?
        .is_none()
    {
        Some("daemon")
    } else if !settings.on() || updates.enabled == Some(false) {
        Some("check")
    } else if !updates.notifies() {
        Some("notifications")
    } else {
        None
    };
    Ok(Followed { unheard })
}

#[tauri::command]
fn set_favorite(app: State<'_, App>, game: String, favorite: bool) -> CmdResult<()> {
    let config = &app.pw.paths().config;
    let mut file = themes::GuiPrefs::load(config)?;
    if favorite {
        file.favorites.insert(game);
    } else {
        file.favorites.remove(&game);
    }
    Ok(file.save(config)?)
}

/// Every GUI preference and the values picked for them; see prefs.rs.
#[tauri::command]
fn prefs(app: State<'_, App>) -> CmdResult<prefs::Prefs> {
    Ok(prefs::load(&app.pw.paths().config)?)
}

/// A pref's new value, sent to every window as `patchwork://prefs`.
#[derive(Clone, Serialize)]
struct PrefChanged {
    id: String,
    value: prefs::PrefValue,
}

/// Sets pref `id` to `value`, or back to its default for none, and tells
/// every window.
#[tauri::command]
fn set_pref(
    app: State<'_, App>,
    handle: AppHandle,
    id: String,
    value: Option<prefs::PrefValue>,
) -> CmdResult<prefs::PrefValue> {
    let value = prefs::set(&app.pw.paths().config, &id, value)?;
    let _ = handle.emit(
        "patchwork://prefs",
        PrefChanged {
            id,
            value: value.clone(),
        },
    );
    Ok(value)
}

/// Orders `game`'s profiles by `sort`, keeping any order they were dragged
/// to for going back to it.
#[tauri::command]
fn set_profile_sort(app: State<'_, App>, game: String, sort: themes::ProfileSort) -> CmdResult<()> {
    let config = &app.pw.paths().config;
    let mut file = themes::GuiPrefs::load(config)?;
    file.profile_order.entry(game).or_default().sort = sort;
    Ok(file.save(config)?)
}

/// Puts `game`'s profiles in the order `ids` (dragged on its home page), and
/// orders them that way from now on.
#[tauri::command]
fn set_profile_order(app: State<'_, App>, game: String, ids: Vec<String>) -> CmdResult<()> {
    let config = &app.pw.paths().config;
    let mut file = themes::GuiPrefs::load(config)?;
    *file.profile_order.entry(game).or_default() = themes::ProfileOrder {
        sort: themes::ProfileSort::Manual,
        ids,
    };
    Ok(file.save(config)?)
}

#[tauri::command]
fn theme_list(app: State<'_, App>) -> ThemeList {
    let (catalog, prefs, mut problems) = load_themes(&app);
    problems.extend(catalog.problems);
    ThemeList {
        themes: catalog.themes.into_values().collect(),
        prefs,
        problems,
    }
}

/// Writes `user.css` if it's missing, and keeps `builtin.css` (never loaded,
/// just there to read for the ids and classes to target) up to date.
fn write_theme_files(dir: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let user = dir.join("user.css");
    if !user.exists() {
        std::fs::write(user, USER_CSS)?;
    }
    let builtin = dir.join("builtin.css");
    let current = format!("{BUILTIN_HEADER}{BUILTIN_CSS}\n{COMPACT_CSS}");
    if std::fs::read_to_string(&builtin).ok().as_deref() != Some(&current) {
        std::fs::write(builtin, current)?;
    }
    Ok(())
}

const BUILTIN_HEADER: &str = "\
/*
 * A copy of Patchwork's built-in look, for reference. It isn't loaded, and
 * it's replaced whenever Patchwork updates, so edits here are lost; put
 * changes in user.css (or <game>.css) instead.
 */

";

/// Opens patchwork with every extension there is.
fn open(paths: Paths, reporter: impl Reporter + 'static) -> patchwork_core::Result<Patchwork> {
    patchwork_builtin::register(Patchwork::builder(paths))
        .reporter(reporter)
        .open()
}

/// With `$PATCHWORK_HOME` set, the app is one instance per home rather than
/// one in all, so separate homes can run side by side (say, to try syncing
/// between them). Only Linux can be told this; elsewhere it stays one in all.
#[cfg(target_os = "linux")]
fn instance_id(identifier: &str) -> Option<String> {
    use std::hash::{Hash, Hasher};
    let home = std::env::var_os("PATCHWORK_HOME")?;
    let home = std::path::absolute(&home).unwrap_or(home.into());
    // the same binary hashes alike, which is all that's needed
    let mut hasher = std::hash::DefaultHasher::new();
    home.hash(&mut hasher);
    Some(format!("{identifier}.home{:016x}", hasher.finish()))
}

/// Keeps the window on patchwork's own pages: a web page it's asked to go
/// to (a link clicked some way dom.js doesn't catch) opens in the browser
/// instead. Showing sites in the app would give them its commands.
fn stay_in_app<R: tauri::Runtime>() -> tauri::plugin::TauriPlugin<R> {
    tauri::plugin::Builder::new("stay-in-app")
        .on_navigation(|_, url| {
            if !is_web_page(url) {
                return true;
            }
            if let Err(e) = tauri_plugin_opener::open_url(url.as_str(), None::<&str>) {
                eprintln!("couldn't open {url}: {e}");
            }
            false
        })
        .build()
}

/// Whether `url` is a site's page rather than one of patchwork's
/// (`tauri://localhost`, or `http://tauri.localhost` on Windows).
fn is_web_page(url: &tauri::Url) -> bool {
    matches!(url.scheme(), "http" | "https")
        && !url
            .host_str()
            .is_some_and(|host| host == "localhost" || host.ends_with(".localhost"))
}

/// mimalloc rather than the system's allocator: glibc's held on to
/// gigabytes that threads converting Hitman entities had freed, enough to run
/// out of memory.
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() -> std::process::ExitCode {
    // first, as a helper process does nothing else
    if let Some(code) = patchwork_core::worker::serve(&patchwork_builtin::workers()) {
        return code;
    }
    run_app();
    std::process::ExitCode::SUCCESS
}

fn run_app() {
    // where the build said GIO's modules are (see build.rs), so the webview
    // has TLS even when started outside the shell that built it
    if let Some(dir) = option_env!("PATCHWORK_GUI_GIO_MODULE_DIR")
        && std::env::var_os("GIO_MODULE_DIR").is_none()
    {
        // SAFETY: nothing else is running yet to read the environment
        unsafe { std::env::set_var("GIO_MODULE_DIR", dir) };
    }
    if std::env::args().any(|a| a == daemon::FLAG || a == daemon::OLD_FLAG) {
        if let Err(e) = daemon::run(|paths| open(paths, Silent)) {
            eprintln!("error: {e:#}");
            std::process::exit(1);
        }
        return;
    }
    let context = tauri::generate_context!();
    opening::at_startup(&std::env::args().collect::<Vec<_>>());
    let single_instance = tauri_plugin_single_instance::Builder::new().callback(|app, args, _| {
        opening::from_another(app, &args);
        if let Some(window) = app.get_webview_window("main") {
            let _ = window.unminimize();
            let _ = window.set_focus();
        }
    });
    #[cfg(target_os = "linux")]
    let single_instance = match instance_id(&context.config().identifier) {
        Some(id) => single_instance.dbus_id(id),
        None => single_instance,
    };
    tauri::Builder::default()
        // first, so a second launch (say, for an `nxm://` link) hands its
        // link to this one and exits before doing anything else
        .plugin(single_instance.build())
        .plugin(tauri_plugin_deep_link::init())
        // pictures of places left, for Back and Forward to slide in
        .register_uri_scheme_protocol(snapshots::SCHEME, |_, request| {
            snapshots::respond(request.uri().path())
        })
        // the pictures in theme folders
        .register_uri_scheme_protocol(theme_files::SCHEME, |ctx, request| {
            let dirs: Vec<_> = ctx
                .app_handle()
                .try_state::<App>()
                .map(|app| theme_dirs(app.pw.paths()))
                .unwrap_or_default()
                .into_iter()
                .map(|(_, dir)| dir)
                .collect();
            theme_files::respond(&dirs, request.uri().path())
        })
        .setup(|app| {
            let paths = Paths::from_env()?;
            i18n::start(&paths);
            // the daemon has patchwork open while it runs, so it steps aside
            // until the app's closed
            let paused = daemon::pause_for_app(&paths);
            let pw = open(paths, Emit(app.handle().clone()))?;
            let extensions = extensions::Extensions::new(pw.paths());
            app.manage(App {
                pw,
                plan: Mutex::new(None),
                job: Mutex::new(None),
                jobs: Default::default(),
                work: Default::default(),
                details: details::Details::default(),
                sync: Default::default(),
                daemon: daemon::Daemon::new(paused),
                undo: Default::default(),
                signing_in: Default::default(),
                download_watch: Default::default(),
                extensions,
            });
            watch_system_dark(app.handle().clone());
            network::start(app.handle().clone());
            // dev/screenshots/shoot.py: the pictures are of the page alone,
            // without the system's title bar
            if std::env::var("PATCHWORK_BENCH").is_ok_and(|b| b.starts_with("shots"))
                && let Some(window) = app.get_webview_window("main")
            {
                let _ = window.set_decorations(false);
            }
            if std::env::var("PATCHWORK_BENCH")
                .is_ok_and(|b| !["hover", "drag", "shots"].iter().any(|m| b.starts_with(m)))
            {
                // TEMPORARY main-thread probe
                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    let wall = || {
                        std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap()
                            .as_secs_f64()
                            * 1000.0
                    };
                    loop {
                        let sent = std::time::Instant::now();
                        let at = wall();
                        let (tx, rx) = std::sync::mpsc::channel();
                        let _ = handle.run_on_main_thread(move || {
                            let _ = tx.send(());
                        });
                        let _ = rx.recv();
                        let late = sent.elapsed().as_secs_f64() * 1000.0;
                        if late > 20.0 {
                            eprintln!("MAIN stall at={at:.0} for={late:.0}");
                        }
                        std::thread::sleep(std::time::Duration::from_millis(4));
                    }
                });
            }
            sync::start_if_synced(app.handle());
            // games left with mods in after a play that's over
            play::sweep(app.handle().clone());
            let state = app.state::<App>();
            let paths = state.pw.paths();
            let dirs = theme_dirs(paths).into_iter().map(|(_, d)| d).collect();
            theme_watch::start(app.handle().clone(), dirs, &paths.config.join("themes"));

            use tauri_plugin_deep_link::DeepLinkExt;
            let handle = app.handle().clone();
            app.deep_link()
                .on_open_url(move |event| accept_links(&handle, event.urls()));
            // patchwork may have been started by a link, before it was
            // listening for them
            if let Some(links) = app.deep_link().get_current()? {
                accept_links(app.handle(), links);
            }
            links::on_startup(app.handle());
            cli::refresh_copy(&app.state::<App>());
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                std::thread::sleep(READY_TIMEOUT);
                if let Some(window) = handle.get_webview_window("main") {
                    let _ = window.show();
                }
            });
            Ok(())
        })
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(stay_in_app())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            profile_cards,
            all_problems,
            blockers::apply_fix,
            i18n::messages,
            i18n::languages,
            i18n::set_language,
            blockers::preview_undeploy,
            undo::begin_change,
            undo::end_change,
            undo::undo_change,
            undo::forget_changes,
            ready,
            opening::take_place,
            bench_enabled,
            bench_log,
            snapshots::snapshot_keep,
            snapshots::snapshot_drop,
            native_color_picker,
            system_dark,
            network::network_online,
            network::network_check,
            overview,
            profile,
            create_game,
            game_sources,
            create_profile,
            setup::new_profile_axes,
            setup::new_profile_values,
            use_profile,
            remove_profile,
            instance_contents,
            rename_profile,
            duplicate_profile,
            profile_formats,
            export_profile,
            import_profile,
            import_name,
            find_pack,
            set_game_path,
            find_installs,
            accounts::account_groups,
            accounts::start_sign_in,
            accounts::finish_sign_in,
            accounts::cancel_sign_in,
            accounts::remove_account,
            accounts::set_default_account,
            locations::app_folders,
            locations::folder_size,
            locations::open_app_folder,
            locations::open_game_folder,
            locations::open_profile_folder,
            locations::show_mod_files,
            locations::plan_data_move,
            locations::clean_store,
            locations::move_data,
            locations::restart_app,
            extensions::extensions_list,
            extensions::extension_prepare,
            extensions::extension_install,
            extensions::extension_cancel,
            extensions::extension_remove,
            extensions::extension_set_enabled,
            extensions::extension_allow,
            extensions::extensions_restart,
            detect_games,
            game_settings,
            game_env,
            set_game_settings,
            setup::profile_env_values,
            setup::profile_env_readiness,
            setup::profile_env_auto,
            setup::plan_profile_env,
            setup::check_profile_replacement,
            search_profile_replacement,
            setup::set_profile_env,
            setup::follow_game_update,
            setup::set_profile_starting_files,
            setup::copy_profile_starting_files,
            setup::back_up_for_profile_env,
            setup::set_profile_instance,
            keep::set_keep_up_to_date,
            keep::keep_up_to_date_now,
            keep::check_deployed,
            setup::set_profile_runner_setting,
            setup::tool_output,
            setup::capture,
            source_settings,
            set_source_setting,
            check_source_settings,
            set_enabled,
            set_mods_enabled,
            set_priority,
            mod_fields,
            game_fields,
            set_game_edits,
            picture_preview,
            set_mod_edits,
            remove_mod,
            remove_mods,
            copy_mods,
            revert_profile,
            profile_history,
            rollback_profile,
            set_tag_filter,
            add_folder,
            rename_folder,
            remove_folder,
            set_mod_folder,
            set_mods_folder,
            set_personal,
            set_folder_enabled,
            set_folder_optional,
            other_folders,
            use_folder,
            include_set,
            unlink_set,
            list_sorts,
            sort_mods,
            reorder_mods,
            list,
            set_list,
            run_action,
            mod_options,
            options_warnings,
            set_mod_options,
            config_files,
            config_form,
            set_config,
            sync_config_settings,
            make_config_default,
            settle_config_in_game,
            my_settings,
            send_view,
            settings_code,
            read_settings_code,
            look_at_sent,
            received_sent,
            take_sent,
            conflicts,
            refresh_details,
            find_games,
            find_mods,
            set_version,
            set_versions,
            set_replaces,
            set_game_versions,
            set_mod_kind,
            set_profile_channel,
            set_mod_channel,
            set_ignored,
            set_without,
            set_needed,
            set_dependency_enabled,
            set_dependency_version,
            set_dependencies_enabled,
            remove_dependency,
            dismiss_update,
            set_ignore_updates,
            changelog::preview_updates,
            changelog::mod_changelog,
            changelog::mod_changes,
            update_mods,
            download_updates,
            download_missing,
            unqueue_update,
            look_for_needed,
            lock_ahead,
            add_mod,
            file_choices,
            mod_versions,
            parse_link,
            link_source,
            search,
            search_categories,
            deploy,
            cancel_job,
            plan_undeploy,
            apply_plan,
            launch_game,
            launch_log,
            game_status,
            stop_game,
            open_launch_log,
            open_crash_report,
            set_launch_option,
            lock_profile,
            provide_download,
            watch_downloads,
            activity::activity_state,
            activity::save_activity,
            download_history,
            clear_download_history,
            links::handle_links,
            links::link_handler,
            theme,
            theme_list,
            set_theme_prefs,
            set_favorite,
            prefs,
            set_pref,
            set_profile_sort,
            set_profile_order,
            set_mod_hidden,
            selfupdate::check_for_update,
            selfupdate::install_update,
            selfupdate::cancel_update,
            selfupdate::update_check_automatic,
            cli::cli_status,
            daemon::daemon_status,
            daemon::daemon_missed,
            daemon::daemon_install,
            daemon::keep_in_background_blocker,
            daemon::daemon_restart,
            daemon::daemon_uninstall,
            daemon::daemon_tasks,
            daemon::daemon_set_task,
            daemon::daemon_set_notify,
            set_followed,
            daemon::daemon_set_enabled,
            cli::install_cli,
            sync::sync_status,
            sync::sync_share,
            sync::sync_join,
            sync::sync_leave,
            sync::sync_linked,
            sync::sync_link,
            sync::sync_unlink,
            sync::sync_peers,
            sync::sync_name_peer,
            sync::sync_connect,
            sync::sync_set_connect,
            sync::sync_me,
            sync::sync_set_my_name,
            sync::sync_people,
            sync::sync_send_settings,
            sync::sync_overview,
            sync::sync_remove_peers,
            sync::sync_forget_peer,
        ])
        .run(context)
        .expect("error while running patchwork");
}

#[cfg(test)]
mod tests {
    use super::is_web_page;

    #[test]
    fn web_pages_leave_the_app() {
        let page = |u: &str| is_web_page(&u.parse().unwrap());
        assert!(page("https://modrinth.com/mod/sodium"));
        assert!(page("http://example.com/"));
        assert!(!page("tauri://localhost/index.html"));
        assert!(!page("http://tauri.localhost/index.html"));
        assert!(!page("http://pw-theme.localhost/a.png"));
        assert!(!page("about:blank"));
    }
}
