//! Errors the user can do something about. Most commands that fail just
//! have a message for the status bar, but some fail on something with a fix,
//! like a mod whose file changed since it was locked. Core says what that
//! is with a [`Blocker`], which reaches the window with a label for each of
//! its fixes. `invokeResolving` in state.js asks the user which fix to apply
//! (or just to try again, for a blocker with none), applies it (through
//! [`apply_fix`], or in the window for fixes only it can do), and tries the
//! command that failed again.

use std::any::Any;
use std::fmt;
use std::path::Path;

use patchwork_core::deploy::DeployTarget;
use patchwork_core::fix::{Blocker, Fix, ProfileName};
use serde::{Serialize, Serializer};
use serde_json::json;
use tauri::{AppHandle, State};

use crate::{
    App, CmdResult, Deployed, Job, PlanSummary, apply_cancellable, lock_changes, lock_msg, msg,
    profile_ref,
};

/// Why a command failed: a message, or a [`Blocker`] the user can clear.
#[derive(Debug)]
pub struct CmdError {
    pub message: String,
    pub blocker: Option<Box<Blocker>>,
    /// Whether it was called off ([`patchwork_core::Error::Cancelled`]),
    /// which the window can't tell from the message, that being in the
    /// user's language.
    pub cancelled: bool,
    /// Whether it's waiting on files the user has to download from the
    /// browser ([`patchwork_core::Error::NeedsDownload`], sent to the
    /// window as `patchwork://pending`): not a failure, but a state the
    /// mods' rows show until the files are here.
    pub waiting: bool,
}

impl fmt::Display for CmdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl From<String> for CmdError {
    fn from(message: String) -> Self {
        Self {
            message,
            blocker: None,
            cancelled: false,
            waiting: false,
        }
    }
}

impl From<&str> for CmdError {
    fn from(message: &str) -> Self {
        message.to_owned().into()
    }
}

/// A plain message goes to the window as just its text, as every command's
/// errors did before blockers, so only `run` has to know about them, and
/// `invoke` about cancelling.
impl Serialize for CmdError {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match &self.blocker {
            Some(blocker) => json!({ "message": self.message, "blocker": blocker }).serialize(s),
            None if self.cancelled => {
                json!({ "message": self.message, "cancelled": true }).serialize(s)
            }
            None if self.waiting => {
                json!({ "message": self.message, "waiting": true }).serialize(s)
            }
            None => s.serialize_str(&self.message),
        }
    }
}

impl From<patchwork_core::Error> for CmdError {
    fn from(e: patchwork_core::Error) -> Self {
        Self::from_core(&e)
    }
}

impl CmdError {
    /// `e`'s message, with its blocker if it has one.
    pub fn from_core(e: &patchwork_core::Error) -> Self {
        Self {
            message: e.to_string(),
            blocker: e.blocker().map(Box::new),
            cancelled: matches!(e, patchwork_core::Error::Cancelled),
            waiting: false,
        }
    }

    /// `e`'s message, with its blocker if it's (or wraps) a core error that
    /// has one.
    pub fn from_display(e: &(impl fmt::Display + 'static)) -> Self {
        let any = e as &dyn Any;
        let core = any.downcast_ref::<patchwork_core::Error>().or_else(|| {
            any.downcast_ref::<anyhow::Error>()
                .and_then(|e| e.downcast_ref())
        });
        match core {
            Some(core) => Self::from_core(core),
            None => e.to_string().into(),
        }
    }
}

/// Applies `fix` for the profile `id` (what the command it's for was
/// working on), for the fixes that don't need the window. Fails on the
/// rest, which state.js applies itself.
#[tauri::command]
pub async fn apply_fix(
    handle: AppHandle,
    app: State<'_, App>,
    id: Option<String>,
    fix: Fix,
) -> CmdResult<()> {
    let profile = || match &id {
        Some(id) => profile_ref(id),
        None => Err("that fix is for a profile, but none was given".into()),
    };
    match fix {
        Fix::AcceptChanged { keys, .. } => {
            let _work = app.work.start()?;
            app.pw.accept_changed(&profile()?, &keys).await?;
        }
        Fix::UpdateMods { keys, .. } => {
            let _work = app.work.start()?;
            let r = profile()?;
            let before = app.pw.load_lock(&r)?;
            let after = crate::lock_queueing(&handle, &app.pw, &r, &keys).await?;
            lock_changes(&app, before, after);
        }
        Fix::RemoveMods { names } => {
            let r = profile()?;
            for name in names {
                app.pw.remove_mod(&r, &name)?;
            }
        }
        Fix::DisableDependency { key, .. } => {
            app.pw.set_dependency_enabled(&profile()?, &key, false)?
        }
        Fix::EnableDependency { key, .. } => {
            app.pw.set_dependency_enabled(&profile()?, &key, true)?
        }
        // the window tries again and deploys after a Redeploy
        Fix::Undeploy { game, instance } | Fix::Redeploy { game, instance, .. } => {
            let target = undeploy_target(game, instance)?;
            let _work = app.work.start()?;
            let job = Job::start(&app).await;
            let plan = app.pw.plan_undeploy(&target)?;
            let cancel = job.0.clone();
            if let Deployed::Cancelled { .. } = apply_cancellable(handle, plan, cancel).await? {
                return Err(tr!("undeploy-stopped-partway").into());
            }
        }
        Fix::StopGame { game, instance } => {
            crate::stop_target(handle, undeploy_target(game, instance)?).await?;
        }
        Fix::SetGamePath { game, path } => {
            app.pw.set_game_path(&game, Path::new(&path))?;
        }
        Fix::MakePrefix { game, path, .. } => {
            let _work = app.work.start()?;
            // Wine takes a while to make one
            tokio::task::block_in_place(|| app.pw.make_prefix(&game, path.as_deref()))?;
        }
        Fix::SetPrefix { game, path } => {
            let install = app
                .pw
                .game_install(&game)?
                .ok_or_else(|| format!("{game} isn't set up"))?;
            app.pw.set_game_install(
                &game,
                patchwork_core::GameInstall {
                    prefix: Some(path),
                    ..install
                },
            )?;
        }
        Fix::SetUpGame {
            game,
            setup,
            version,
            ..
        } => {
            let _work = app.work.start()?;
            app.pw
                .set_up_game(&game, Some(&setup), version.as_deref())
                .await?;
        }
        Fix::Lock => {
            let _work = app.work.start()?;
            let r = profile()?;
            app.pw
                .lock(&r, false)
                .await
                .map_err(lock_msg(&handle, &r))?;
        }
        Fix::Sync => crate::sync::wait_for_files(&handle, &profile()?).await?,
        Fix::UseEverywhere { folder, .. } => app.pw.use_folder_everywhere(&profile()?, &folder)?,
        Fix::KeepHere { folder, .. } => app.pw.keep_folder_here(&profile()?, &folder)?,
        Fix::MakeRequired {
            profile, folder, ..
        } => {
            let profile = profile
                .parse()
                .map_err(|_| format!("`{profile}` isn't a profile's id"))?;
            app.pw.set_folder_optional(&profile, &folder, false)?
        }
        Fix::UseSharedName { .. } => app.pw.take_shared_name(&profile()?)?,
        Fix::KeepOwnName { .. } => app.pw.keep_own_name(&profile()?)?,
        Fix::ForgetSet { set } => app.pw.unlink_set(&profile()?, parse_set(&set)?, false)?,
        Fix::AcceptRequirement {
            key,
            dependency_key,
            req,
            ..
        } => app
            .pw
            .set_accepted(&profile()?, &key, &dependency_key, Some(req))?,
        Fix::GoWithout { left_out, .. } => {
            let r = profile()?;
            for l in left_out {
                app.pw.set_without(&r, &l.key, &l.dependency_key, true)?;
            }
        }
        Fix::ShareInGame => app.pw.share_in_game(&profile()?, None)?,
        Fix::DismissSent { id } => app.pw.sent_done(&profile()?, id)?,
        // the window deploys after, for an issue's
        Fix::PutBack { .. } => app.pw.put_back_in_game(&profile()?, None)?,
        Fix::KeepInBackground {
            install,
            turn_on,
            enable,
        } => crate::daemon::keep_in_background(&app, install, turn_on, enable).await?,
        Fix::SetAsideStrays { paths, .. } => {
            app.pw.set_aside_strays(&profile()?, &paths)?;
        }
        Fix::KeepStrays { paths, .. } => app.pw.keep_strays(&profile()?, &paths)?,
        Fix::AddNeeded { id, mods, .. } => {
            let _work = app.work.start()?;
            let r = profile()?;
            let added = app.pw.add_needed(&r, &id, &mods).await?;
            // so it's downloaded and checked again straight away; it's
            // added either way, so trying the fix again wouldn't help
            if let Err(e) = crate::lock_queueing(&handle, &app.pw, &r, &[]).await {
                return Err(tr!(
                    "add-needed-not-locked",
                    name = added.name,
                    error = e.to_string()
                )
                .into());
            }
        }
        Fix::NotNeeded { id, mods } => {
            app.pw.set_not_needed(&profile()?, &id, &mods, true)?;
        }
        Fix::Deploy
        | Fix::Migrate
        | Fix::GoBack { .. }
        | Fix::ChooseGamePath { .. }
        | Fix::OpenPage { .. }
        | Fix::ChoosePrefix { .. }
        | Fix::UpdatePatchwork
        | Fix::ProfileSettings
        | Fix::SourceSettings { .. }
        | Fix::SignIn { .. }
        | Fix::LookAtSent { .. }
        | Fix::ImportReplacing { .. }
        | Fix::ImportAs { .. }
        | Fix::SearchMods { .. } => {
            return Err(format!("`{}` is done by the window", fix.label()).into());
        }
    }
    Ok(())
}

/// A set's id, as a fix or the window gives it.
pub(crate) fn parse_set(id: &str) -> CmdResult<uuid::Uuid> {
    id.parse()
        .map_err(|_| format!("`{id}` isn't a set's id").into())
}

/// What [`Fix::Undeploy`] (or [`Fix::Redeploy`]) would take out, for the blocker's dialog to list
/// before the user picks it. Unlike `plan_undeploy`, it isn't kept for
/// `apply_plan`: `apply_fix` plans it again.
#[tauri::command]
pub fn preview_undeploy(app: State<'_, App>, fix: Fix) -> CmdResult<PlanSummary> {
    let (Fix::Undeploy { game, instance } | Fix::Redeploy { game, instance, .. }) = fix else {
        return Err("only an undeploy can be previewed".into());
    };
    let plan = app
        .pw
        .plan_undeploy(&undeploy_target(game, instance)?)
        .map_err(msg)?;
    Ok(PlanSummary::of(&plan))
}

/// Where [`Fix::Undeploy`] undeploys from.
fn undeploy_target(game: String, instance: Option<ProfileName>) -> CmdResult<DeployTarget> {
    Ok(match instance {
        Some(p) => DeployTarget::Instance {
            game,
            profile: profile_ref(&p.id)?,
        },
        None => DeployTarget::Game(game),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_error_reaches_the_window_as_its_message() {
        let e = CmdError::from("nope");
        assert_eq!(serde_json::to_value(&e).unwrap(), json!("nope"));
    }

    #[test]
    fn a_core_blocker_reaches_the_window_with_its_fix() {
        let e = patchwork_core::Error::invalid("other");
        assert!(CmdError::from_core(&e).blocker.is_none());
        let e = patchwork_core::Error::blocked(
            "m",
            "t",
            "d",
            Fix::ChooseGamePath {
                game: "g".to_owned(),
            },
        );
        let value = serde_json::to_value(CmdError::from_display(&e)).unwrap();
        assert_eq!(value["message"], "m");
        assert_eq!(value["blocker"]["title"], "t");
        assert_eq!(value["blocker"]["fixes"][0]["type"], "chooseGamePath");
        assert_eq!(value["blocker"]["fixes"][0]["label"], "Choose folder…");
        let wrapped = anyhow::Error::from(e);
        assert!(CmdError::from_display(&wrapped).blocker.is_some());
    }
}
