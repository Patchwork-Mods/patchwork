//! Accounts: signing in for games patchwork starts itself (Settings →
//! Accounts, and a launch's "Sign in…" fix). Nothing here knows about any
//! one kind of account: extensions describe how to sign in as data (see
//! [`patchwork_core::account`]), and accounts.js shows that.

use std::sync::Mutex;

use patchwork_core::account::{AccountGroup, AccountInfo, SignIn};
use patchwork_core::cancel::Cancel;
use tauri::State;

use crate::{App, CmdResult, msg};

/// Calls off the sign-in that's waiting for the user, if there is one.
#[derive(Default)]
pub struct SigningIn(Mutex<Option<Cancel>>);

/// Every extension with accounts: its kinds, its accounts and the games
/// they're for.
#[tauri::command]
pub fn account_groups(app: State<'_, App>) -> CmdResult<Vec<AccountGroup>> {
    app.pw.account_groups().map_err(msg)
}

/// Starts signing in with kind `kind` (`<extension>.<name>`). The window
/// shows the user what it says to do, then calls `finish_sign_in`.
#[tauri::command]
pub async fn start_sign_in(app: State<'_, App>, kind: String) -> CmdResult<SignIn> {
    app.pw.start_sign_in(&kind).await.map_err(msg)
}

/// Waits for the user to finish signing in, and saves the account.
/// `cancel_sign_in` stops waiting. A new sign-in calls off one already
/// waiting.
#[tauri::command]
pub async fn finish_sign_in(
    app: State<'_, App>,
    kind: String,
    started: SignIn,
) -> CmdResult<AccountInfo> {
    let cancel = Cancel::default();
    if let Some(old) = app.signing_in.0.lock().unwrap().replace(cancel.clone()) {
        old.cancel();
    }
    let result = app.pw.finish_sign_in(&kind, &started, &cancel).await;
    let mut current = app.signing_in.0.lock().unwrap();
    if current.as_ref().is_some_and(|c| c.same(&cancel)) {
        *current = None;
    }
    result.map_err(msg)
}

/// Stops waiting for the sign-in `finish_sign_in` is waiting for.
#[tauri::command]
pub fn cancel_sign_in(app: State<'_, App>) {
    if let Some(cancel) = app.signing_in.0.lock().unwrap().take() {
        cancel.cancel();
    }
}

/// Signs out of extension `ext`'s account `id`.
#[tauri::command]
pub fn remove_account(app: State<'_, App>, ext: String, id: String) -> CmdResult<()> {
    app.pw.remove_account(&ext, &id).map_err(msg)
}

/// Makes extension `ext`'s account `id` the one its games start with.
#[tauri::command]
pub fn set_default_account(app: State<'_, App>, ext: String, id: String) -> CmdResult<()> {
    app.pw.set_default_account(&ext, &id).map_err(msg)
}
