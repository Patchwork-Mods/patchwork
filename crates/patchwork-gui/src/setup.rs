//! How a profile's game is set up to run: what it picks for the game's
//! `[env]` (its mod loader, say) and whether it's deployed to an instance
//! of its own, and its own settings for what starts it there. Also capturing what tools wrote into the game's folder as a
//! mod. These are the CLI's `env`, `instance` and `capture`.

use std::collections::BTreeMap;

use patchwork_core::capture::ToolOutput;
use patchwork_core::keep::KeepUpToDate;
use patchwork_core::profile::Profile;
use patchwork_core::{Captured, Patchwork, ProfileRunner};
use serde::Serialize;
use tauri::{AppHandle, State};

use crate::{App, CmdResult, ProfileDetail, lock_msg, msg, profile_detail, profile_ref};

/// One of the game's `[env]` axes, and what the profile picks for it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiEnvAxis {
    id: String,
    name: String,
    /// What can be picked; empty if it's anything, like a version.
    choices: Vec<String>,
    default: Option<String>,
    picked: Option<String>,
    /// Whether its pick goes in the line under the profile's name.
    summary: bool,
}

/// What the profile's game can be set up with for its `[env]` axis
/// `axis` (one without choices, like `version`), newest first, for the
/// field to suggest; `None` if patchwork can't say.
#[tauri::command]
pub async fn profile_env_values(
    app: State<'_, App>,
    id: String,
    axis: String,
) -> CmdResult<Option<Vec<patchwork_core::provision::EnvValue>>> {
    app.pw
        .env_values(&profile_ref(&id)?, &axis)
        .await
        .map_err(msg)
}

/// Whether a profile is deployed to an instance of its own, for games that
/// can have them.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiInstance {
    on: bool,
    /// What the game's definition says, for "Default (…)".
    default: bool,
    /// Where it is, whether or not it's made yet.
    dir: String,
}

/// What [`ProfileDetail`] says about how the profile's game is set up.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileSetup {
    env: Vec<UiEnvAxis>,
    instance: Option<UiInstance>,
    /// What starts it in its instance and the profile's own settings for
    /// it, if patchwork starts it there itself.
    runner: Option<ProfileRunner>,
    /// Whether the game has somewhere tools write files that can be
    /// captured.
    capture: bool,
    /// How it's kept up to date on this computer (see `keep.rs`).
    keep: KeepUpToDate,
}

pub fn profile_setup(pw: &Patchwork, profile: &Profile) -> CmdResult<ProfileSetup> {
    let registry = pw.registry();
    let game = &registry.game(&profile.game).map_err(msg)?.value;
    let env = game
        .env
        .iter()
        .map(|(id, axis)| UiEnvAxis {
            id: id.to_owned(),
            name: game.env_name(id).unwrap_or_else(|| axis.name.clone()),
            choices: axis.choices.clone(),
            default: axis.default.clone(),
            picked: profile.env.get(id).cloned(),
            summary: axis.summary,
        })
        .collect();
    let uses_instance = pw.uses_instance(profile).map_err(msg)?;
    let instance = game.instances.as_ref().map(|def| UiInstance {
        on: uses_instance,
        default: def.default,
        dir: pw.instance_dir(&profile.reference()).display().to_string(),
    });
    let runner = pw.profile_runner(&profile.reference()).map_err(msg)?;
    Ok(ProfileSetup {
        env,
        instance,
        runner,
        capture: game.capture.is_some(),
        keep: pw.keep_up_to_date(&profile.reference()).map_err(msg)?,
    })
}

/// Picks values for the game's `[env]` axes (`None` goes back to the
/// game's default), then relocks every mod to suit, as `patchwork env`
/// does. The picks are kept even if relocking fails.
#[tauri::command]
pub async fn set_profile_env(
    handle: AppHandle,
    app: State<'_, App>,
    id: String,
    picks: BTreeMap<String, Option<String>>,
) -> CmdResult<ProfileDetail> {
    let _work = app.work.start()?;
    let r = profile_ref(&id)?;
    for (axis, value) in &picks {
        app.pw
            .set_env(
                &r,
                axis,
                value.as_deref().map(str::trim).filter(|v| !v.is_empty()),
            )
            .map_err(msg)?;
    }
    if !picks.is_empty() {
        app.pw.lock(&r, false).await.map_err(lock_msg(&handle))?;
    }
    profile_detail(&app.pw, id)
}

/// Sets whether the profile is deployed to an instance of its own on this
/// machine, or with `None` goes back to the game's default. It has to be
/// undeployed first if that moves where it's deployed.
#[tauri::command]
pub fn set_profile_instance(
    app: State<'_, App>,
    id: String,
    on: Option<bool>,
) -> CmdResult<ProfileDetail> {
    app.pw.set_instance(&profile_ref(&id)?, on).map_err(msg)?;
    profile_detail(&app.pw, id)
}

/// Sets the profile's own setting `key` for what starts it in its
/// instance, or with `None` goes back to the game's.
#[tauri::command]
pub fn set_profile_runner_setting(
    app: State<'_, App>,
    id: String,
    key: String,
    value: Option<toml::Value>,
) -> CmdResult<ProfileDetail> {
    app.pw
        .set_profile_runner_setting(&profile_ref(&id)?, &key, value)
        .map_err(msg)?;
    profile_detail(&app.pw, id)
}

/// What tools have written into the game's folder since the profile was
/// deployed, which capturing would keep.
#[tauri::command]
pub fn tool_output(app: State<'_, App>, id: String) -> CmdResult<ToolOutput> {
    app.pw.tool_output(&profile_ref(&id)?).map_err(msg)
}

/// Moves what tools wrote into the game's folder into the mod called
/// `name`. It's taken out of the game's folder, so the profile has to be
/// deployed again to put it back.
#[tauri::command]
pub async fn capture(app: State<'_, App>, id: String, name: String) -> CmdResult<Captured> {
    let _work = app.work.start()?;
    app.pw
        .capture(&profile_ref(&id)?, name.trim())
        .await
        .map_err(msg)
}
