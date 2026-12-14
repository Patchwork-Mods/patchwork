//! Keeping profiles in step with the user's other computers, and sharing
//! them with friends or for others to follow (see `patchwork_sync`). While
//! patchwork's open, and once there's anything to sync, the iroh node runs
//! in the background and tells the window `patchwork://synced` whenever a
//! sync changes a profile, so it can show it. Synced changes are never
//! deployed. Changing how this computer connects to others
//! ([`patchwork_sync::Connect`]) starts the node again.

use std::sync::Arc;

use patchwork_sync::{Connect, Link, Node, Outcome, Role};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

use patchwork_core::profile::ProfileRef;

use crate::{App, CmdResult, msg, profile_ref};

/// How long [`wait_for_files`] waits for another machine to send them.
const FILES_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

/// How long joining waits for the profile to arrive.
const JOIN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

#[derive(Default)]
pub struct Sync {
    node: tokio::sync::Mutex<Option<Running>>,
}

/// The node, and what keeps profiles in step with it in the background.
struct Running {
    node: Arc<Node>,
    task: tauri::async_runtime::JoinHandle<()>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Synced {
    profile: Option<String>,
    changed: bool,
    warnings: Vec<String>,
    /// How many lots of settings someone sent arrived.
    received: usize,
}

/// Sent as `patchwork://joined` once a joined profile's files and mods
/// have been fetched.
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct JoinFinished {
    profile: String,
    /// What it's called.
    label: String,
    /// What didn't work, like mods that couldn't be downloaded.
    warnings: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Joined {
    /// Saved here, with its files and mods still coming: see
    /// [`JoinFinished`].
    Profile { id: String },
    /// Linked to the user's other computers, whose profiles arrive in the
    /// background.
    Devices { profiles: usize },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncStatus {
    /// Whether this machine can change the profile, or only follows it.
    writable: bool,
}

/// Starts the node if any profile is synced; otherwise it waits until one
/// is shared or joined.
pub fn start_if_synced(handle: &AppHandle) {
    let app = handle.state::<App>();
    let dir = app.pw.paths().sync();
    let synced = patchwork_sync::synced_profiles(&dir).is_ok_and(|s| !s.is_empty())
        || patchwork_sync::devices_linked(&dir).unwrap_or(false);
    if synced {
        let handle = handle.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(e) = node(&handle).await {
                emit(&handle, Err(e));
            }
        });
    }
}

/// The node, started (along with its background syncing) the first time.
async fn node(handle: &AppHandle) -> CmdResult<Arc<Node>> {
    let app = handle.state::<App>().inner();
    let mut running = app.sync.node.lock().await;
    if let Some(running) = &*running {
        return Ok(running.node.clone());
    }
    let node = Arc::new(Node::spawn(&app.pw.paths().sync()).await.map_err(msg)?);
    let task = {
        let (handle, node) = (handle.clone(), node.clone());
        tauri::async_runtime::spawn(async move {
            let app = handle.state::<App>();
            if let Err(e) = node.run(&app.pw, |outcome| emit(&handle, outcome)).await {
                emit(&handle, Err(e));
            }
        })
    };
    *running = Some(Running {
        node: node.clone(),
        task,
    });
    Ok(node)
}

/// Stops the node, once what it's in the middle of is done, closing its
/// files. Whatever's using it at the time fails.
async fn stop_node(app: &App) -> anyhow::Result<()> {
    // held until its files are closed, so no other node opens them first
    let mut running = app.sync.node.lock().await;
    let Some(stopping) = running.take() else {
        return Ok(());
    };
    stopping.node.stop_running();
    let _ = stopping.task.await;
    stopping.node.stop().await
}

fn emit(handle: &AppHandle, outcome: Result<Outcome, impl std::fmt::Display>) {
    let synced = match outcome {
        Ok(mut o) => {
            if o.moved {
                o.warnings.push(tr!("sync-moved"));
            }
            Synced {
                profile: Some(o.profile.to_string()),
                changed: o.applied.is_some_and(|a| a.changed),
                warnings: o.warnings,
                received: o.received_sent,
            }
        }
        Err(e) => Synced {
            profile: None,
            changed: false,
            warnings: vec![tr!("sync-failed", error = e.to_string())],
            received: 0,
        },
    };
    let _ = handle.emit("patchwork://synced", synced);
}

/// Whether the profile is synced, and how.
#[tauri::command]
pub fn sync_status(app: State<'_, App>, id: String) -> CmdResult<Option<SyncStatus>> {
    let r = profile_ref(&id)?;
    let synced = patchwork_sync::synced_profiles(&app.pw.paths().sync()).map_err(msg)?;
    Ok(synced
        .into_iter()
        .find(|s| s.profile == r.uuid)
        .map(|s| SyncStatus {
            writable: s.writable,
        }))
}

/// A ticket for friends to join the profile with (`writable`), or for
/// others to follow it.
#[tauri::command]
pub async fn sync_share(
    handle: AppHandle,
    app: State<'_, App>,
    id: String,
    writable: bool,
) -> CmdResult<String> {
    let node = node(&handle).await?;
    node.share(
        &app.pw,
        &profile_ref(&id)?,
        writable,
        patchwork_sync::Addresses::Included,
    )
    .await
    .map_err(msg)
}

/// Joins a profile shared from another computer, or links this one to the
/// user's others. A joined profile comes back as soon as it's saved here,
/// for the window to open; its files and mods are fetched after, and the
/// window told `patchwork://joined` with what didn't work once they're done.
#[tauri::command]
pub async fn sync_join(
    handle: AppHandle,
    app: State<'_, App>,
    ticket: String,
) -> CmdResult<Joined> {
    let node = node(&handle).await?;
    let joining = node
        .start_join(&app.pw, &ticket, JOIN_TIMEOUT)
        .await
        .map_err(msg)?;
    Ok(match joining {
        patchwork_sync::Joining::Profile(joined) => {
            let id = joined.profile.to_string();
            let handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                let app = handle.state::<App>();
                let profile = joined.profile.to_string();
                let label = app
                    .pw
                    .load_profile(&joined.profile)
                    .map(|p| p.label().to_string())
                    .unwrap_or_default();
                let warnings = match node.finish_join(&app.pw, joined).await {
                    Ok(outcome) => outcome.warnings,
                    Err(e) => vec![tr!("sync-failed", error = e.to_string())],
                };
                let _ = handle.emit(
                    "patchwork://joined",
                    JoinFinished {
                        profile,
                        label,
                        warnings,
                    },
                );
            });
            Joined::Profile { id }
        }
        patchwork_sync::Joining::Devices { profiles } => Joined::Devices { profiles },
    })
}

/// Whether this computer is linked to the user's others.
#[tauri::command]
pub fn sync_linked(app: State<'_, App>) -> CmdResult<bool> {
    patchwork_sync::devices_linked(&app.pw.paths().sync()).map_err(msg)
}

/// A ticket to link another of the user's computers to this one.
#[tauri::command]
pub async fn sync_link(handle: AppHandle, app: State<'_, App>) -> CmdResult<String> {
    let node = node(&handle).await?;
    node.link_devices(&app.pw).await.map_err(msg)
}

/// Stops linking this computer to the user's others.
#[tauri::command]
pub async fn sync_unlink(handle: AppHandle) -> CmdResult<()> {
    let node = node(&handle).await?;
    node.unlink_devices().await.map_err(msg)
}

/// Stops syncing the profile here.
#[tauri::command]
pub async fn sync_leave(handle: AppHandle, app: State<'_, App>, id: String) -> CmdResult<()> {
    let node = node(&handle).await?;
    node.leave(&app.pw, &profile_ref(&id)?).await.map_err(msg)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Peers {
    /// This computer's id, so people can tell which of them is which.
    me: String,
    /// How this computer may connect to others.
    connect: Connect,
    peers: Vec<PeerInfo>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PeerInfo {
    id: String,
    /// What the user calls it here, if they've named it.
    name: Option<String>,
    /// What the person at it goes by, if they've said: see
    /// [`patchwork_sync::PeerLink::goes_by`].
    goes_by: Option<String>,
    role: Role,
    /// Whether it's connected right now.
    online: bool,
    /// How it's connected: straight to it or through a relay, and the
    /// round trip in milliseconds.
    link: Option<Link>,
    /// When it was last connected for this: now, while it's online.
    last_seen: Option<jiff::Timestamp>,
}

/// The other computers syncing the profile `id` (those that can change
/// it, then any that only follow it), or the user's other computers
/// without one, with the names they've been given here, what the people
/// at them go by, and how each is connected right now.
#[tauri::command]
pub async fn sync_peers(handle: AppHandle, id: Option<String>) -> CmdResult<Peers> {
    let node = node(&handle).await?;
    let profile = id.as_deref().map(profile_ref).transpose()?;
    let peers = node.connections(profile.as_ref()).await.map_err(msg)?;
    let mut names = node.peer_names().map_err(msg)?;
    let connect = patchwork_sync::connect(&handle.state::<App>().pw.paths().sync()).map_err(msg)?;
    Ok(Peers {
        me: node.id().to_string(),
        connect,
        peers: peers
            .into_iter()
            .map(|p| {
                let id = p.id.to_string();
                PeerInfo {
                    name: names.remove(&id),
                    id,
                    role: p.role,
                    online: p.online,
                    link: p.link,
                    last_seen: p.last_seen,
                    goes_by: p.goes_by,
                }
            })
            .collect(),
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Removed {
    /// How many of those staying were told where the profile went.
    told: usize,
    /// How many couldn't be reached yet; they're told once they and a
    /// computer syncing the profile are online at once.
    to_tell: usize,
}

/// Stops listing the computer `peer` (an id, as `sync_peers` gives it)
/// among those syncing profile `id`, or the user's other computers without
/// one, on this computer, until it's back online.
#[tauri::command]
pub async fn sync_forget_peer(
    handle: AppHandle,
    id: Option<String>,
    peer: String,
) -> CmdResult<()> {
    let node = node(&handle).await?;
    let profile = id.as_deref().map(profile_ref).transpose()?;
    let peer = peer
        .parse()
        .map_err(|_| format!("`{peer}` isn't a computer's id"))?;
    node.forget_peer(profile.as_ref(), &peer).await.map_err(msg)
}

/// Stops the computers `peers` (ids, as `sync_peers` gives them) syncing
/// profile `id` with anyone else. Everyone else moves to a new document;
/// whoever follows the profile needs a new ticket.
#[tauri::command]
pub async fn sync_remove_peers(
    handle: AppHandle,
    app: State<'_, App>,
    id: String,
    peers: Vec<String>,
) -> CmdResult<Removed> {
    let peers = peers
        .iter()
        .map(|p| {
            p.parse()
                .map_err(|_| format!("`{p}` isn't a computer's id").into())
        })
        .collect::<CmdResult<Vec<_>>>()?;
    let node = node(&handle).await?;
    let removed = node
        .remove_peers(&app.pw, &profile_ref(&id)?, &peers)
        .await
        .map_err(msg)?;
    Ok(Removed {
        told: removed.told,
        to_tell: removed.to_tell,
    })
}

/// Calls the computer `peer` `name` here, or forgets its name if `name`'s
/// blank. Names aren't synced.
#[tauri::command]
pub fn sync_name_peer(app: State<'_, App>, peer: String, name: String) -> CmdResult<()> {
    let peer = peer
        .parse()
        .map_err(|_| format!("`{peer}` isn't a computer's id"))?;
    patchwork_sync::set_peer_name(&app.pw.paths().sync(), &peer, &name).map_err(msg)
}

/// Waits for `profile`'s local mods from other machines to arrive, which
/// they do in the background once one that has them is online. Fails if
/// they haven't within [`FILES_TIMEOUT`].
pub async fn wait_for_files(handle: &AppHandle, profile: &ProfileRef) -> CmdResult<()> {
    node(handle).await?;
    let app = handle.state::<App>();
    let until = std::time::Instant::now() + FILES_TIMEOUT;
    loop {
        let missing = app.pw.missing_local_files(profile)?;
        if missing.is_empty() {
            return Ok(());
        }
        if std::time::Instant::now() >= until {
            let names: Vec<_> = missing.iter().map(|m| m.name.as_str()).collect();
            return Err(tr!(
                "sync-files-missing",
                count = names.len(),
                names = patchwork_core::i18n::and_list(&names)
            )
            .into());
        }
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }
}

/// Stops syncing for good, closing the node's files, for moving the data
/// folder they're in. The app restarts afterwards.
pub async fn stop(app: &App) {
    if let Err(e) = stop_node(app).await {
        eprintln!("couldn't stop syncing: {e:#}");
    }
}

/// How this computer may connect to others, for every profile it syncs.
#[tauri::command]
pub fn sync_connect(app: State<'_, App>) -> CmdResult<Connect> {
    patchwork_sync::connect(&app.pw.paths().sync()).map_err(msg)
}

/// Sets how this computer may connect to others, starting the node again
/// if it's running so it takes effect straight away.
#[tauri::command]
pub async fn sync_set_connect(handle: AppHandle, connect: Connect) -> CmdResult<()> {
    let app = handle.state::<App>();
    patchwork_sync::set_connect(&app.pw.paths().sync(), connect).map_err(msg)?;
    let was_running = app.sync.node.lock().await.is_some();
    if was_running {
        stop_node(&app).await.map_err(msg)?;
        node(&handle).await?;
    }
    Ok(())
}

/// What of profile `id` goes to everyone it's synced with, what only to
/// the user's own computers, and which mods' settings it syncs.
#[tauri::command]
pub fn sync_overview(app: State<'_, App>, id: String) -> CmdResult<patchwork_core::SyncOverview> {
    app.pw.sync_overview(&profile_ref(&id)?).map_err(msg)
}

// Sending settings over sync (see patchwork_sync::sending and send.js).

/// Who's at this computer, as the people they sync with see them.
#[tauri::command]
pub fn sync_me(app: State<'_, App>) -> CmdResult<patchwork_sync::Who> {
    patchwork_sync::me(&app.pw.paths().sync()).map_err(msg)
}

/// Goes by `name` from now on (none if it's blank).
#[tauri::command]
pub fn sync_set_my_name(app: State<'_, App>, name: String) -> CmdResult<()> {
    patchwork_sync::set_my_name(&app.pw.paths().sync(), &name).map_err(msg)
}

/// The people who can change profile `id`, other than the user, to send
/// settings to.
#[tauri::command]
pub async fn sync_people(handle: AppHandle, id: String) -> CmdResult<Vec<patchwork_sync::Person>> {
    let node = node(&handle).await?;
    node.people(&profile_ref(&id)?).await.map_err(msg)
}

/// Sends `files`' settings from profile `id`, with `note`, to `to` over
/// sync. They go as soon as whoever they're for is online.
#[tauri::command]
pub async fn sync_send_settings(
    handle: AppHandle,
    id: String,
    files: Vec<patchwork_core::sent::SentFile>,
    note: Option<String>,
    to: patchwork_sync::To,
) -> CmdResult<()> {
    let node = node(&handle).await?;
    let app = handle.state::<App>();
    let profile = profile_ref(&id)?;
    let sent = app
        .pw
        .sent_from(&profile, crate::to_send(files), note)
        .map_err(msg)?;
    node.send(&profile, to, sent).map_err(msg)?;
    Ok(())
}
