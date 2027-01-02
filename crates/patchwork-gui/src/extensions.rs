//! Extensions installed rather than built in (WebAssembly components):
//! Settings → Extensions, for installing them from the registry, a link or
//! a file, updating, turning off, removing, and letting them fetch from
//! more sites. Installing goes through `patchwork_builtin::extensions`, in
//! two steps so the window can ask about the sites a component fetches
//! from before it's kept.
//!
//! Extensions are loaded when patchwork opens, so what changes here takes
//! effect after a restart, which the window offers
//! ([`extensions_restart`]). What was loaded is what `installed.toml` said
//! then ([`Extensions::new`]), which tells the window what's waiting on
//! one.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

use patchwork_builtin::extensions::{self as ext, Prepared, Wanted};
use patchwork_core::Patchwork;
use patchwork_core::ext::install::{self, Installed, InstalledExt, Listing, Origin};
use patchwork_core::paths::Paths;
use patchwork_core::registry::Registry;
use serde::Serialize;
use tauri::{AppHandle, Manager, State};

use crate::{App, CmdResult, msg};

/// What the GUI keeps about installed extensions.
pub struct Extensions {
    /// `installed.toml` as it was when patchwork opened, which is what
    /// [`patchwork_builtin::register`] loaded from.
    at_start: Installed,
    /// The component [`extension_prepare`] got, waiting for
    /// [`extension_install`] or [`extension_cancel`].
    prepared: Mutex<Option<Prepared>>,
}

impl Extensions {
    /// Called right after patchwork opens.
    pub fn new(paths: &Paths) -> Self {
        Self {
            at_start: Installed::load(paths).unwrap_or_default(),
            prepared: Mutex::new(None),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionList {
    /// Whether this build can run them at all.
    supported: bool,
    installed: Vec<InstalledView>,
    /// What the registry lists that isn't installed.
    available: Vec<ListingView>,
    /// Registry entries that aren't valid listings.
    problems: Vec<String>,
    /// Whether what's installed has changed since patchwork opened, so a
    /// restart would load something different.
    restart: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct InstalledView {
    id: String,
    /// The registry's name for it, if it lists it.
    name: Option<String>,
    description: String,
    version: Option<String>,
    /// `registry`, `link` or `file`.
    from_kind: &'static str,
    /// The link or file it came from.
    from: Option<String>,
    enabled: bool,
    /// Whether it's running now.
    loaded: bool,
    /// Whether it changed (installed, updated, turned on or off, allowed
    /// more sites) since patchwork opened.
    changed: bool,
    hosts: Vec<String>,
    /// Sites it fetches from that it wasn't allowed to, which kept it from
    /// loading.
    wants_hosts: Vec<String>,
    /// The registry's newer version, if it came from there and has one.
    update: Option<String>,
    replaces_builtin: bool,
    games: Vec<String>,
    homepage: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ListingView {
    id: String,
    name: String,
    description: String,
    version: String,
    hosts: Vec<String>,
    /// The games it's for, by name where the registry knows them.
    games: Vec<String>,
    homepage: Option<String>,
    replaces_builtin: bool,
}

/// What matters to loading an installed extension, to tell whether it
/// changed since patchwork opened.
fn load_key(e: &InstalledExt) -> (&patchwork_core::hash::ContentHash, bool, &[String]) {
    (&e.hash, e.enabled, &e.hosts)
}

/// Games' names, for ids the registry knows.
fn game_names(registry: &Registry, ids: &[String]) -> Vec<String> {
    ids.iter()
        .map(|id| {
            registry
                .game(id)
                .map_or_else(|_| id.clone(), |g| g.value.name.clone())
        })
        .collect()
}

fn list(pw: &Patchwork, at_start: &Installed) -> CmdResult<ExtensionList> {
    let paths = pw.paths();
    let registry = pw.registry();
    let (listings, problems) = install::listings(&registry);
    let installed = Installed::load(paths).map_err(msg)?;
    let running: Vec<&str> = pw.extensions().collect();
    let by_id: BTreeMap<&str, &Listing> = listings.iter().map(|l| (l.id.as_str(), l)).collect();
    let supported = ext::supported();

    let mut views = Vec::new();
    for (id, record) in &installed.extensions {
        let before = at_start.get(id);
        let changed = before.map(load_key) != Some(load_key(record));
        let loaded =
            before.is_some_and(|b| b.enabled) && running.contains(&id.as_str()) && supported;
        // left out at startup for want of sites, and still the same file
        let wants_hosts = if supported && record.enabled && !loaded && !changed {
            ext::hosts_to_allow(paths, id).unwrap_or_default()
        } else {
            Vec::new()
        };
        let listing = by_id.get(id.as_str());
        let (from_kind, from) = match &record.from {
            Origin::Registry => ("registry", None),
            Origin::Url(url) => ("link", Some(url.clone())),
            Origin::File(path) => ("file", Some(path.display().to_string())),
        };
        views.push(InstalledView {
            id: id.clone(),
            name: listing.map(|l| l.name.clone()),
            description: listing.map(|l| l.description.clone()).unwrap_or_default(),
            version: record.version.clone(),
            from_kind,
            from,
            enabled: record.enabled,
            loaded,
            changed,
            hosts: record.hosts.clone(),
            wants_hosts,
            update: listing
                .filter(|l| record.from == Origin::Registry && l.hash != record.hash)
                .map(|l| l.version.clone()),
            replaces_builtin: ext::is_builtin(id),
            games: listing
                .map(|l| game_names(&registry, &l.games))
                .unwrap_or_default(),
            homepage: listing.and_then(|l| l.homepage.clone()),
        });
    }
    let available = listings
        .iter()
        .filter(|l| installed.get(&l.id).is_none())
        .map(|l| ListingView {
            id: l.id.clone(),
            name: l.name.clone(),
            description: l.description.clone(),
            version: l.version.clone(),
            hosts: l.hosts.clone(),
            games: game_names(&registry, &l.games),
            homepage: l.homepage.clone(),
            replaces_builtin: ext::is_builtin(&l.id),
        })
        .collect();
    // removed since, or installed since
    let restart = views.iter().any(|v| v.changed)
        || at_start
            .extensions
            .keys()
            .any(|id| installed.get(id).is_none());
    Ok(ExtensionList {
        supported,
        installed: views,
        available,
        problems: problems.iter().map(ToString::to_string).collect(),
        restart,
    })
}

/// Installed extensions and those the registry offers.
#[tauri::command]
pub async fn extensions_list(handle: AppHandle) -> CmdResult<ExtensionList> {
    // looking for the sites one wants can compile it
    tauri::async_runtime::spawn_blocking(move || {
        let app = handle.state::<App>();
        list(&app.pw, &app.extensions.at_start)
    })
    .await
    .map_err(msg)?
}

/// A component got ready to install, for the window to ask about.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparedView {
    id: String,
    name: Option<String>,
    version: Option<String>,
    hosts: Vec<String>,
    /// Of `hosts`, those to ask about: it isn't allowed to fetch from them
    /// yet.
    new_hosts: Vec<String>,
    /// Whether it's an update of an installed one.
    update: bool,
    replaces_builtin: bool,
}

/// What `what` names, as the CLI reads it: a link, a file, or a registry
/// listing's id.
fn wanted(pw: &Patchwork, what: &str) -> CmdResult<Wanted> {
    let what = what.trim();
    if what.starts_with("https://") || what.starts_with("http://") {
        return Ok(Wanted::Url(what.to_owned()));
    }
    let path = PathBuf::from(what);
    if path.is_absolute() && path.is_file() {
        return Ok(Wanted::File(path));
    }
    Ok(Wanted::Listed(
        install::listing(&pw.registry(), what).map_err(msg)?,
    ))
}

/// Gets the extension `what` names (a listing's id, a link or a file) and
/// looks inside it, without keeping it: [`extension_install`] does that
/// once the user has said yes to the sites it fetches from. Updating one
/// from the registry is preparing its id again.
#[tauri::command]
pub async fn extension_prepare(app: State<'_, App>, what: String) -> CmdResult<PreparedView> {
    let _work = app.work.start()?;
    let wanted = wanted(&app.pw, &what)?;
    let name = match &wanted {
        Wanted::Listed(listing) => Some(listing.name.clone()),
        _ => None,
    };
    let prepared = ext::prepare(app.pw.paths(), wanted).await.map_err(msg)?;
    let view = PreparedView {
        id: prepared.id.clone(),
        name,
        version: prepared.version.clone(),
        hosts: prepared.hosts.clone(),
        new_hosts: prepared.new_hosts.clone(),
        update: prepared.update,
        replaces_builtin: prepared.replaces_builtin,
    };
    *app.extensions.prepared.lock().unwrap() = Some(prepared);
    Ok(view)
}

/// Keeps the extension [`extension_prepare`] got, as `id` (which has to be
/// the one it got), allowed to fetch from the sites it said.
#[tauri::command]
pub fn extension_install(app: State<'_, App>, id: String) -> CmdResult<()> {
    let prepared = app.extensions.prepared.lock().unwrap().take();
    let Some(prepared) = prepared.filter(|p| p.id == id) else {
        return Err(tr!("extension-nothing-prepared", id = id.as_str()).into());
    };
    ext::finish(app.pw.paths(), prepared).map_err(msg)
}

/// Forgets what [`extension_prepare`] got.
#[tauri::command]
pub fn extension_cancel(app: State<'_, App>) {
    app.extensions.prepared.lock().unwrap().take();
}

#[tauri::command]
pub fn extension_remove(app: State<'_, App>, id: String) -> CmdResult<()> {
    install::remove(app.pw.paths(), &id).map_err(msg)
}

#[tauri::command]
pub fn extension_set_enabled(app: State<'_, App>, id: String, enabled: bool) -> CmdResult<()> {
    install::set_enabled(app.pw.paths(), &id, enabled).map_err(msg)
}

/// Lets installed extension `id` fetch from `hosts` too: the sites the
/// list said it wants, which the user said yes to.
#[tauri::command]
pub fn extension_allow(app: State<'_, App>, id: String, hosts: Vec<String>) -> CmdResult<()> {
    install::allow_hosts(app.pw.paths(), &id, &hosts).map_err(msg)
}

/// Restarts the app to load what changed, unless something's running
/// that that would cut off.
#[tauri::command]
pub fn extensions_restart(handle: AppHandle, app: State<'_, App>) -> CmdResult<()> {
    if app.work.busy() {
        return Err(tr!("extensions-restart-busy").into());
    }
    handle.restart();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_since_opening_ask_for_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::rooted(dir.path());
        let pw = Patchwork::builder(paths.clone()).open().unwrap();
        let at_start = Installed::load(&paths).unwrap();
        let listed = list(&pw, &at_start).unwrap();
        assert!(listed.installed.is_empty());
        assert!(!listed.restart);

        // installed since patchwork opened: not loaded, and waiting on a restart
        install::install(&paths, "x", b"x", Origin::Registry, None, vec![]).unwrap();
        let listed = list(&pw, &at_start).unwrap();
        let x = &listed.installed[0];
        assert!(x.changed && !x.loaded && x.enabled);
        assert_eq!(x.from_kind, "registry");
        assert!(listed.restart);

        // as it was when patchwork opened, turning it off is a change
        let at_start = Installed::load(&paths).unwrap();
        assert!(!list(&pw, &at_start).unwrap().restart);
        install::set_enabled(&paths, "x", false).unwrap();
        assert!(list(&pw, &at_start).unwrap().restart);

        // and so is removing it
        install::remove(&paths, "x").unwrap();
        let listed = list(&pw, &at_start).unwrap();
        assert!(listed.installed.is_empty() && listed.restart);
    }
}
