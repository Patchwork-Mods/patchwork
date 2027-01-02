//! Launching the game, and taking the mods back out after it for a game
//! set to have them only while it's played from patchwork (see
//! `docs/design/play-only.md`).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::{Context, Result};
use patchwork_core::deploy::DeployTarget;
use patchwork_core::launch::{LaunchOption, Via};
use patchwork_core::profile::{Profile, ProfileRef};
use patchwork_core::{AfterPlay, DeployStatus, Patchwork};

use crate::common::selected;
use crate::deploy::finish;

pub(crate) fn print_launch_options(options: &[LaunchOption]) {
    for option in options {
        let default = if option.default { " (default)" } else { "" };
        match &option.unavailable {
            Some(why) => println!("{}  {}  [unavailable: {why}]", option.id, option.name),
            None => println!("{}  {}{default}", option.id, option.name),
        }
    }
}

#[derive(clap::Args)]
pub(crate) struct Launch {
    /// Which way to start it, from `--list`. Defaults to the game's
    /// default one.
    option: Option<String>,
    /// What to run it with this time, from `game runners`, instead of
    /// what's picked for the game.
    #[arg(long)]
    runner: Option<String>,
    /// List the ways the game can be started.
    #[arg(long, conflicts_with_all = ["option", "runner", "dry_run", "no_deploy"])]
    list: bool,
    /// Show the command that would start the game without running it.
    #[arg(long)]
    dry_run: bool,
    /// Start the game with whatever's deployed now.
    #[arg(long)]
    no_deploy: bool,
    /// For a game set to have mods only while it's played from patchwork
    /// (`game set <game> play_only true`), don't wait for it to exit to take
    /// them back out: the app, the daemon, or the next `launch`, `deploy`
    /// or `status` does that instead.
    #[arg(long)]
    no_wait: bool,
}

/// `patchwork launch`.
pub(crate) async fn launch(pw: &Patchwork, explicit: &Option<String>, args: Launch) -> Result<()> {
    let Launch {
        option,
        runner,
        list,
        dry_run,
        no_deploy,
        no_wait,
    } = args;
    let (profile, loaded) = selected(pw, explicit)?;
    let options = pw.profile_launch_options(&loaded)?.with_context(|| {
        format!(
            "patchwork doesn't know where {} is installed; run `patchwork game set-path {} <dir>`",
            loaded.game, loaded.game
        )
    })?;
    if list {
        print_launch_options(&options);
        return Ok(());
    }
    // not set up again under it, nor started twice
    let target = pw.deploy_target(&loaded)?;
    match pw.not_already_running(&target) {
        Err(e) if dry_run => eprintln!("warning: {e}; it wouldn't be started again"),
        r => r?,
    }
    if let Some(why) = options
        .iter()
        .find(|o| o.default)
        .and_then(|o| o.unavailable.as_ref())
        && option.is_none()
        && pw.uses_instance(&loaded)?
    {
        // says why it can't, before anything's deployed for nothing
        anyhow::bail!("can't launch {}: {why}", loaded.label());
    }
    if !no_deploy && pw.deploy_status(&profile)? != DeployStatus::Deployed {
        // only for this play, unless a deploy by hand kept them in
        let state = pw.deploy_state(&target)?;
        let kept_in = state.profile == Some(profile.to_string()) && state.play.is_none();
        let for_play = !kept_in && pw.plays_only(&target)?;
        if dry_run {
            let only = if for_play { ", for this play only" } else { "" };
            println!("would deploy {} first{only}", loaded.label());
        } else {
            let mut plan = pw.plan_deploy(&profile).await?;
            if for_play {
                pw.for_play(&mut plan)?;
            }
            finish(pw, &plan, false)?;
        }
    }
    if pw.provision_due(&profile).await? {
        if dry_run {
            println!(
                "would set the game up in {}'s instance first",
                loaded.label()
            );
            return Ok(());
        }
        set_up(pw, &profile, &loaded).await?;
    }
    let launch = pw
        .plan_profile_launch(&profile, option.as_deref(), runner.as_deref())
        .await?;
    let name = options
        .iter()
        .find(|o| o.id == launch.option)
        .map_or(launch.option.as_str(), |o| o.name.as_str());
    // who it's signed in as, for games patchwork starts itself
    let name = match pw
        .profile_accounts(&loaded)?
        .and_then(|g| g.accounts.into_iter().find(|a| a.default))
    {
        Some(account) => format!("{name} as {}", account.name),
        None => name.to_owned(),
    };
    if dry_run {
        println!(
            "would start {name} {}, in {}:",
            launch.via,
            launch.cwd.display()
        );
        println!("{launch}");
        if let Some(o) = &launch.prefix_overrides {
            println!(
                "after setting these DLL overrides for Wine in {}: {}",
                o.prefix.display(),
                patchwork_core::launch::dll::format_overrides(&o.dlls)
            );
        }
        return Ok(());
    }
    if launch.needs_steam() && patchwork_core::launch::steam_running() == Some(false) {
        eprintln!("warning: Steam doesn't look to be running, and the game may need it");
    }
    // a play's over once the game's exited, which, unless Steam was handed
    // it, is when what's started exits
    pw.play_started(&target)?;
    let gone = Arc::new(AtomicBool::new(false));
    let started = {
        let gone = gone.clone();
        let handed_over = matches!(launch.via, Via::Steam { .. });
        launch.spawn_then(&pw.paths().launch_log(&loaded.game), move |_, _| {
            if !handed_over {
                gone.store(true, Ordering::Relaxed);
            }
        })
    };
    let started = match started {
        Ok(started) => started,
        Err(e) => {
            // what was deployed for it comes straight back out
            if let Ok(AfterPlay::Undeployed) = pw.end_play(&target) {
                eprintln!("took the mods back out, since the game didn't start");
            }
            return Err(e.into());
        }
    };
    // so `patchwork status` and `stop` can follow it
    if let Err(e) = pw.record_launch(&target, &launch, &started) {
        eprintln!("warning: couldn't note that the game was started: {e}");
    }
    // only for the GUI's profile overview, so not worth failing over
    if let Err(e) = pw.mark_played(&profile) {
        eprintln!("warning: couldn't note when the game was played: {e}");
    }
    if !started.added_overrides.is_empty() {
        println!(
            "set DLL overrides for {} in the game's Wine prefix",
            started.added_overrides.join(", ")
        );
    }
    println!("started {name} {}", launch.via);
    if pw.deploy_state(&target)?.play.is_some() {
        if no_wait {
            println!(
                "the mods come back out once the game's exited, the next time the app, the daemon, or `patchwork launch`, `deploy` or `status` runs"
            );
        } else {
            wait_then_undeploy(pw, &target, &gone).await?;
        }
    }
    Ok(())
}

/// How often a game that's being waited for is looked for.
const EVERY: Duration = Duration::from_secs(5);

/// Waits for the game in `target` to exit, then takes out what was deployed
/// there only for the play. `gone` is set once the game's over for sure
/// (the process started has exited, for a game not handed to Steam), so it
/// isn't waited for to show up.
async fn wait_then_undeploy(
    pw: &Patchwork,
    target: &DeployTarget,
    gone: &AtomicBool,
) -> Result<()> {
    println!("waiting for the game to exit to take the mods back out (Ctrl+C stops waiting)");
    let ctrl_c = tokio::signal::ctrl_c();
    tokio::pin!(ctrl_c);
    loop {
        tokio::select! {
            _ = tokio::time::sleep(EVERY) => {}
            _ = &mut ctrl_c => {
                eprintln!(
                    "stopped waiting; the mods come back out once the game's exited, the next time the app, the daemon, or `patchwork launch`, `deploy` or `status` runs"
                );
                return Ok(());
            }
        }
        let done = if gone.load(Ordering::Relaxed) {
            pw.end_play(target)
        } else {
            pw.after_play(target)
        };
        match done.context("couldn't take the mods back out after playing")? {
            AfterPlay::Running | AfterPlay::Waiting => {}
            // something else took them out, or deployed over them by hand
            AfterPlay::Nothing => return Ok(()),
            AfterPlay::Unknown => {
                eprintln!(
                    "warning: can't tell whether the game's still running, so the mods stay in for now; `patchwork undeploy` takes them out"
                );
                return Ok(());
            }
            AfterPlay::Undeployed => {
                println!("the game's exited; took the mods back out");
                return Ok(());
            }
        }
    }
}

/// Takes the mods out of games that were deployed for a play that's over,
/// which a closed app, a crash or a restart can leave in, saying so.
pub(crate) fn after_plays(pw: &Patchwork) {
    let done = match pw.after_plays() {
        Ok(done) => done,
        Err(e) => {
            eprintln!("warning: couldn't look for games deployed for a play: {e}");
            return;
        }
    };
    for (target, result) in done {
        match result {
            Ok(AfterPlay::Undeployed) => {
                println!(
                    "took the mods back out of {}, since its play is over",
                    target.game()
                )
            }
            Ok(_) => {}
            Err(e) => eprintln!(
                "warning: couldn't take the mods back out of {} after playing: {e}",
                target.game()
            ),
        }
    }
}

/// `patchwork provision`.
pub(crate) async fn provision(pw: &Patchwork, explicit: &Option<String>) -> Result<()> {
    let (profile, loaded) = selected(pw, explicit)?;
    set_up(pw, &profile, &loaded).await
}

async fn set_up(pw: &Patchwork, profile: &ProfileRef, loaded: &Profile) -> Result<()> {
    let done = pw.provision(profile).await?;
    let fetched = match done.downloaded {
        0 => "nothing needed downloading".to_owned(),
        n => format!(
            "downloaded {n} of its {} files ({:.1} MB)",
            done.files,
            done.bytes as f64 / 1e6
        ),
    };
    println!("set up {} with {}: {fetched}", loaded.label(), done.setup);
    for moved in &done.moved {
        println!(
            "  {} (auto) went from {} to {}",
            moved.name, moved.from, moved.to
        );
    }
    Ok(())
}
