//! What Activity keeps between runs, in `<data>/activity.json` rather than
//! the webview's storage, so it's in patchwork's home with everything else
//! (and goes where `$PATCHWORK_HOME` says).
//!
//! The window decides what's in it (see ui/activitystore.js): it's an
//! object whose top-level keys the scripts each own, like activity.js's
//! `events` and `seen` and downloads.js's `settled`. Saving sends only the
//! keys that changed, which replace the ones in the file and leave the rest.

use std::path::PathBuf;
use std::sync::Mutex;

use serde_json::{Map, Value};
use tauri::State;

use crate::{App, CmdResult, msg};

/// Saves don't interleave, so one script's keys never undo another's.
static WRITE: Mutex<()> = Mutex::new(());

fn file(app: &App) -> PathBuf {
    app.pw.paths().data.join("activity.json")
}

fn load(app: &App) -> Option<Map<String, Value>> {
    match patchwork_core::fsutil::read_json::<Value>(&file(app)) {
        Ok(Some(Value::Object(kept))) => Some(kept),
        Ok(None) => None,
        // only for showing, so one that can't be read starts afresh
        Ok(Some(_)) | Err(_) => Some(Map::new()),
    }
}

/// What Activity kept, or `null` if it's never kept anything here (so the
/// window can bring over what an older build kept in its own storage).
#[tauri::command]
pub fn activity_state(app: State<'_, App>) -> Option<Map<String, Value>> {
    load(&app)
}

/// Replaces the keys in `changed` (a `null` removes one), keeping the rest.
#[tauri::command]
pub fn save_activity(app: State<'_, App>, changed: Map<String, Value>) -> CmdResult<()> {
    let _write = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let mut kept = load(&app).unwrap_or_default();
    for (key, value) in changed {
        if value.is_null() {
            kept.remove(&key);
        } else {
            kept.insert(key, value);
        }
    }
    patchwork_core::fsutil::write_json(&file(&app), &Value::Object(kept)).map_err(msg)
}
