//! How a profile's game is set up to run: what it picks for the game's
//! `[env]` (its mod loader, say) and whether it's deployed to an instance
//! of its own, and its own settings for what starts it there. Also capturing what tools wrote into the game's folder as a
//! mod. These are the CLI's `env`, `instance` and `capture`.

use std::collections::BTreeMap;

use patchwork_core::capture::ToolOutput;
use patchwork_core::game::EnvDefs;
use patchwork_core::keep::KeepUpToDate;
use patchwork_core::profile::Profile;
use patchwork_core::{
    Captured, MigrationPlan, ModAction, Patchwork, ProfileRunner, Replacement, ReplacementCheck,
    StartingFiles,
};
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
    /// What it runs on now: `picked`, or for Auto, what its instance was
    /// last set up with, or what's installed (see `Patchwork::env_current`).
    /// `None` if that isn't known, or there's nothing to pick yet.
    current: Option<String>,
    /// Whether it can be left to Auto. The game's version can't, where
    /// patchwork sets the game up in the profile's own instance.
    auto: bool,
    /// Whether it goes in the line under the profile's name.
    summary: bool,
    /// The axis it's shown after there, if not by itself.
    with: Option<String>,
}

/// What setting the profile up in its own instance would use for each axis
/// it leaves to Auto, where that's looked up: the newest stable mod
/// loader, say (see `Patchwork::env_auto`). Empty if it isn't set up by
/// patchwork. It may ask the internet.
#[tauri::command]
pub async fn profile_env_auto(
    app: State<'_, App>,
    id: String,
) -> CmdResult<BTreeMap<String, String>> {
    app.pw.env_auto(&profile_ref(&id)?).await.map_err(msg)
}

/// The `[env]` axes a new profile of `game` is asked to pick as it's made,
/// like Minecraft's version and mod loader (see `Patchwork::new_profile_axes`).
#[tauri::command]
pub fn new_profile_axes(
    app: State<'_, App>,
    game: String,
) -> CmdResult<Vec<patchwork_core::NewProfileAxis>> {
    app.pw.new_profile_axes(&game).map_err(msg)
}

/// What a new profile of `game` can pick for `axis`, given `picks` for the
/// others, and what to start on (see `Patchwork::new_profile_values`). It
/// may ask the internet.
#[tauri::command]
pub async fn new_profile_values(
    app: State<'_, App>,
    game: String,
    axis: String,
    picks: BTreeMap<String, String>,
) -> CmdResult<patchwork_core::NewProfileValues> {
    app.pw
        .new_profile_values(&game, &picks, &axis)
        .await
        .map_err(msg)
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

/// For each of `candidates` (an axis and values it could be given), how
/// many of the profile's mods are ready for it (see
/// `Patchwork::env_readiness`), for the settings to show next to each.
#[tauri::command]
pub async fn profile_env_readiness(
    app: State<'_, App>,
    id: String,
    candidates: BTreeMap<String, Vec<String>>,
) -> CmdResult<BTreeMap<String, BTreeMap<String, patchwork_core::Readiness>>> {
    app.pw
        .env_readiness(&profile_ref(&id)?, &candidates)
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
    /// Its starting files, if it has any (a modpack's settings).
    starting_files: Option<StartingFiles>,
}

pub fn profile_setup(pw: &Patchwork, profile: &Profile) -> CmdResult<ProfileSetup> {
    let registry = pw.registry();
    let game = &registry.game(&profile.game).map_err(msg)?.value;
    // what it's on is only shown, so not worth failing over
    let mut current = pw.env_current(profile).unwrap_or_default();
    let set_up_here = pw.can_provision(game) && pw.uses_instance(profile).map_err(msg)?;
    let env = game
        .env
        .iter()
        .map(|(id, axis)| UiEnvAxis {
            id: id.to_owned(),
            name: game.env_name(id).unwrap_or_else(|| axis.name.clone()),
            choices: axis.choices.clone(),
            default: axis.default.clone(),
            picked: profile.env.get(id).cloned(),
            current: current.remove(id),
            auto: !(set_up_here && id == EnvDefs::VERSION),
            summary: axis.summary,
            with: axis.with.clone(),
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
        // only shown, so not worth failing over
        starting_files: pw.starting_files(&profile.reference()).unwrap_or(None),
    })
}

/// Sets the profile's starting files to the tree `hash`, or with `None`
/// forgets them (what's in its instance stays). Like the CLI's
/// `starting-files forget`.
#[tauri::command]
pub fn set_profile_starting_files(
    app: State<'_, App>,
    id: String,
    hash: Option<String>,
) -> CmdResult<ProfileDetail> {
    let hash = hash
        .map(|h| h.parse())
        .transpose()
        .map_err(|_| "not a hash".to_owned())?;
    app.pw
        .set_starting_files(&profile_ref(&id)?, hash)
        .map_err(msg)?;
    profile_detail(&app.pw, id)
}

/// Copies the profile's starting files into its instance where they're
/// missing, returning how many it copied.
#[tauri::command]
pub fn copy_profile_starting_files(app: State<'_, App>, id: String) -> CmdResult<usize> {
    app.pw.copy_starting_files(&profile_ref(&id)?).map_err(msg)
}

/// What switching the profile to `picks` (for each axis, a value, or
/// `None` for the game's default) would do to its mods, for the Switch
/// dialog to show, with what it'd suggest doing about the ones that don't
/// fit (`actions`). Nothing's saved.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvPlan {
    #[serde(flatten)]
    plan: MigrationPlan,
    /// Whether it changes what the profile runs on at all.
    changes_env: bool,
    actions: BTreeMap<String, ModAction>,
    /// The folders its notes offer to back up, for
    /// `back_up_for_profile_env`.
    backup: Vec<String>,
}

/// Works out an [`EnvPlan`] for the Switch dialog.
#[tauri::command]
pub async fn plan_profile_env(
    app: State<'_, App>,
    id: String,
    picks: BTreeMap<String, Option<String>>,
) -> CmdResult<EnvPlan> {
    let plan = app
        .pw
        .plan_migration(&profile_ref(&id)?, &picks)
        .await
        .map_err(msg)?;
    let actions = plan.default_actions(&ModAction::Disable);
    Ok(EnvPlan {
        changes_env: plan.changes_env(),
        backup: plan.backup(),
        plan,
        actions,
    })
}

/// Whether `found`, a mod the user picked in the Switch dialog, could
/// replace the profile's mod `name` once it's switched to `picks` (as
/// `plan_profile_env` takes them), with the version it'd get if so.
#[tauri::command]
pub async fn check_profile_replacement(
    app: State<'_, App>,
    id: String,
    picks: BTreeMap<String, Option<String>>,
    name: String,
    found: Replacement,
) -> CmdResult<ReplacementCheck> {
    app.pw
        .check_replacement(&profile_ref(&id)?, &picks, &name, found)
        .await
        .map_err(msg)
}

/// Copies `folders` (an [`EnvPlan`]'s `backup`) from where the profile's
/// deployed into patchwork's backups before it's switched, returning
/// where they went, or `None` if there was nothing to copy.
#[tauri::command]
pub async fn back_up_for_profile_env(
    app: State<'_, App>,
    id: String,
    folders: Vec<String>,
) -> CmdResult<Option<String>> {
    let _work = app.work.start()?;
    let r = profile_ref(&id)?;
    // a big instance's worlds can take a while to copy
    let dir =
        tokio::task::block_in_place(|| app.pw.back_up_for_migration(&r, &folders)).map_err(msg)?;
    Ok(dir.map(|d| d.display().to_string()))
}

/// Switches the profile to `picks` (as `plan_profile_env` takes them),
/// doing `actions` to the mods they name, then relocks every mod to suit,
/// as `patchwork env` does. If relocking fails, the profile's left as it
/// was.
#[tauri::command]
pub async fn set_profile_env(
    handle: AppHandle,
    app: State<'_, App>,
    id: String,
    picks: BTreeMap<String, Option<String>>,
    actions: Option<BTreeMap<String, ModAction>>,
) -> CmdResult<ProfileDetail> {
    let _work = app.work.start()?;
    let r = profile_ref(&id)?;
    if !picks.is_empty() {
        app.pw
            .migrate(&r, &picks, &actions.unwrap_or_default())
            .await
            .map_err(lock_msg(&handle, &r))?;
    }
    profile_detail(&app.pw, id)
}

/// Moves the profile's mods to versions that fit the version of the game
/// installed now, for a game that's updated since it was deployed (see
/// core's `Patchwork::game_update`), doing `actions` to the mods they
/// name, as the Switch dialog showed with `plan_profile_env` and no picks.
/// Deploying is the window's to do after. If relocking fails, the
/// profile's left as it was.
#[tauri::command]
pub async fn follow_game_update(
    handle: AppHandle,
    app: State<'_, App>,
    id: String,
    actions: BTreeMap<String, ModAction>,
) -> CmdResult<ProfileDetail> {
    let _work = app.work.start()?;
    let r = profile_ref(&id)?;
    app.pw
        .migrate(&r, &BTreeMap::new(), &actions)
        .await
        .map_err(lock_msg(&handle, &r))?;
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
