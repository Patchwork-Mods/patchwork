//! Offline mode: keeps `patchwork_core::net`'s idea of whether the internet
//! is there up to date, and tells the window (`patchwork://network`) each
//! time it changes, for the no-connection mark in its headers (see
//! network.js).
//!
//! The internet's checked for at startup, whenever the machine's network
//! interfaces change (Wi-Fi dropping or coming back), every so often while
//! offline, in case it comes back without the interfaces changing (a
//! captive portal signed into, say), and when a request's name lookup
//! fails (see `patchwork_core::net`).

use std::time::Duration;

use n0_watcher::Watcher as _;
use patchwork_core::net;
use tauri::{AppHandle, Emitter};

/// How often the internet's looked for while it's gone.
const OFFLINE_RECHECK: Duration = Duration::from_secs(15);

/// How long after the interfaces change to check, as addresses and routes
/// come up one at a time, and DNS after them.
const SETTLE: Duration = Duration::from_secs(2);

pub fn start(handle: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut changes = net::subscribe();
        // whatever checks find, the window hears
        let emitter = handle.clone();
        tauri::async_runtime::spawn(async move {
            while changes.changed().await.is_ok() {
                let online = *changes.borrow_and_update();
                let _ = emitter.emit("patchwork://network", online);
            }
        });
        net::check().await;
        // without a monitor (it couldn't start), only the timer and failed
        // requests notice
        let monitor = netwatch::netmon::Monitor::new().await.ok();
        let mut interfaces = monitor.as_ref().map(|m| m.interface_state());
        let mut state = net::subscribe();
        loop {
            let changed = async {
                match interfaces.as_mut() {
                    Some(w) => {
                        if w.updated().await.is_err() {
                            std::future::pending::<()>().await;
                        }
                    }
                    None => std::future::pending().await,
                }
            };
            // online, there's nothing to look for until something changes
            let recheck = if net::online() {
                Duration::from_secs(24 * 60 * 60)
            } else {
                OFFLINE_RECHECK
            };
            tokio::select! {
                () = changed => tokio::time::sleep(SETTLE).await,
                () = tokio::time::sleep(recheck) => {}
                // gone offline (a failed request's check, say): start
                // looking for it coming back
                Ok(()) = state.changed() => {
                    state.borrow_and_update();
                    continue;
                }
            }
            net::check().await;
        }
    });
}

/// Whether the internet was there when last checked.
#[tauri::command]
pub fn network_online() -> bool {
    net::online()
}

/// Checks for the internet now, as the no-connection mark's click asks.
#[tauri::command]
pub async fn network_check() -> bool {
    net::check().await
}
