//! Undo and redo for the main window (see undo.js): each change it can
//! take back is a `begin_change` before and an `end_change` after, which
//! keeps what changed to profiles and sets in between (see
//! [`patchwork_core::Checkpoint`]) under the number `begin_change` gave it.
//! undo.js keeps the order and what each was; this only keeps the files.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

use patchwork_core::{Checkpoint, Edit};
use tauri::State;

use crate::{App, CmdResult, msg};

/// How many changes are kept to undo, in case undo.js loses track of some
/// without forgetting them.
const KEPT: usize = 1000;

#[derive(Default)]
pub struct Undo(Mutex<Changes>);

#[derive(Default)]
struct Changes {
    next: u64,
    /// The changes begun and not yet ended.
    begun: HashMap<u64, Checkpoint>,
    /// The ended ones that changed something, oldest first.
    edits: BTreeMap<u64, Edit>,
}

impl Undo {
    fn lock(&self) -> std::sync::MutexGuard<'_, Changes> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Notes how things are before a change, returning its number.
#[tauri::command]
pub fn begin_change(app: State<'_, App>) -> CmdResult<u64> {
    let checkpoint = app.pw.checkpoint().map_err(msg)?;
    let mut changes = app.undo.lock();
    changes.next += 1;
    let n = changes.next;
    changes.begun.insert(n, checkpoint);
    Ok(n)
}

/// Keeps what change `n` did, returning whether it did anything.
#[tauri::command]
pub fn end_change(app: State<'_, App>, n: u64) -> CmdResult<bool> {
    let Some(before) = app.undo.lock().begun.remove(&n) else {
        return Ok(false);
    };
    let Some(edit) = app.pw.edit_since(&before).map_err(msg)? else {
        return Ok(false);
    };
    let mut changes = app.undo.lock();
    changes.edits.insert(n, edit);
    while changes.edits.len() > KEPT {
        changes.edits.pop_first();
    }
    Ok(true)
}

/// Undoes change `n`, or with `redo` does it again.
#[tauri::command]
pub fn undo_change(app: State<'_, App>, n: u64, redo: bool) -> CmdResult<()> {
    let edit = app
        .undo
        .lock()
        .edits
        .get(&n)
        .cloned()
        .ok_or_else(|| msg("That change is too old to undo now"))?;
    match redo {
        true => app.pw.redo_edit(&edit),
        false => app.pw.undo_edit(&edit),
    }
    .map_err(msg)
}

/// Lets go of changes that can't be undone any more.
#[tauri::command]
pub fn forget_changes(app: State<'_, App>, changes: Vec<u64>) {
    let mut kept = app.undo.lock();
    for n in changes {
        kept.edits.remove(&n);
    }
}
