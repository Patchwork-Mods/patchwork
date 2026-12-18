//! Keeping profiles up to date in the background (see
//! [`patchwork_core::keep`]): setting how, and running passes. The daemon
//! pauses while the app's open, so the app runs passes itself: when the
//! games are shown, and when asked to from a card's menu.

use patchwork_core::DeployStatus;
use patchwork_core::Error;
use patchwork_core::keep::{KeepOutcome, KeepUpToDate};
use patchwork_core::profile::ProfileRef;
use serde::Serialize;
use tauri::State;

use crate::{App, CmdResult, Job, ProfileDetail, msg, profile_detail, profile_ref};

/// Sets how profile `id` is kept up to date on this computer.
#[tauri::command]
pub fn set_keep_up_to_date(
    app: State<'_, App>,
    id: String,
    level: KeepUpToDate,
) -> CmdResult<ProfileDetail> {
    app.pw
        .set_keep_up_to_date(&profile_ref(&id)?, level)
        .map_err(msg)?;
    profile_detail(&app.pw, id)
}

/// What a pass for one profile came to.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pass {
    id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    outcome: Option<KeepOutcome>,
    /// Why it couldn't run, if it couldn't (the network's down, say); the
    /// next pass tries again.
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

/// Runs a pass for each of `ids`, or with `None` every profile that's kept
/// up to date here, one after another. Nothing's run while a deploy or
/// another pass is, since they'd be at the same files: then it's `None`.
#[tauri::command]
pub async fn keep_up_to_date_now(
    app: State<'_, App>,
    ids: Option<Vec<String>>,
) -> CmdResult<Option<Vec<Pass>>> {
    let profiles: Vec<ProfileRef> = match ids {
        Some(ids) => ids
            .iter()
            .map(|id| profile_ref(id))
            .collect::<CmdResult<_>>()?,
        None => app
            .pw
            .kept_profiles()
            .map_err(msg)?
            .into_iter()
            .map(|(r, _)| r)
            .collect(),
    };
    if profiles.is_empty() {
        return Ok(Some(Vec::new()));
    }
    let Some(job) = Job::try_start(&app) else {
        return Ok(None);
    };
    let _work = app.work.start()?;
    let mut passes = Vec::new();
    for profile in profiles {
        let (outcome, error) = match app.pw.keep_up_to_date_pass(&profile, &job.0).await {
            Ok(outcome) => (Some(outcome), None),
            Err(Error::Cancelled) => break,
            Err(e) => (None, Some(e.to_string())),
        };
        passes.push(Pass {
            id: profile.to_string(),
            outcome,
            error,
        });
    }
    Ok(Some(passes))
}

/// Where a profile stands once [`check_deployed`] has checked it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Checked {
    id: String,
    deploy_status: DeployStatus,
}

/// Settles whether each of `ids` that's deployed but `unchecked` (a new
/// patchwork or registry since its deploy) would deploy anything new; see
/// [`patchwork_core::Patchwork::check_deployed`]. One that wouldn't is
/// recorded as deployed. Nothing's checked while a deploy or a pass is
/// running, since it'd be at the same files: then it's `None`, and the
/// window asks again next time it shows them.
#[tauri::command]
pub async fn check_deployed(
    app: State<'_, App>,
    ids: Vec<String>,
) -> CmdResult<Option<Vec<Checked>>> {
    let profiles = ids
        .iter()
        .map(|id| profile_ref(id))
        .collect::<CmdResult<Vec<_>>>()?;
    let Some(job) = Job::try_start(&app) else {
        return Ok(None);
    };
    let _work = app.work.start()?;
    let mut checked = Vec::new();
    for (id, profile) in ids.into_iter().zip(profiles) {
        let deploy_status = match app.pw.check_deployed(&profile, &job.0).await {
            Ok(status) => status,
            Err(Error::Cancelled) => break,
            Err(e) => return Err(msg(e)),
        };
        checked.push(Checked { id, deploy_status });
    }
    Ok(Some(checked))
}
