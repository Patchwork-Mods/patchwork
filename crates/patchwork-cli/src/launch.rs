//! Launching the game.

use anyhow::{Context, Result};
use patchwork_core::launch::LaunchOption;
use patchwork_core::profile::{Profile, ProfileRef};
use patchwork_core::{DeployStatus, Patchwork};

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
}

/// `patchwork launch`.
pub(crate) async fn launch(pw: &Patchwork, explicit: &Option<String>, args: Launch) -> Result<()> {
    let Launch {
        option,
        runner,
        list,
        dry_run,
        no_deploy,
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
        if dry_run {
            println!("would deploy {} first", loaded.label());
        } else {
            let plan = pw.plan_deploy(&profile).await?;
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
    let started = launch.spawn(&pw.paths().launch_log(&loaded.game))?;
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
    Ok(())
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
