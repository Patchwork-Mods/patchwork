//! `patchwork profile`: making, picking, importing and exporting profiles.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::Subcommand;
use patchwork_core::cancel::Cancel;
use patchwork_core::keep::{KeepOutcome, KeepUpToDate, SkippedUpdate};
use patchwork_core::{ImportOptions, Patchwork};

use crate::common::selected;
use crate::help;

#[derive(Subcommand)]
pub(crate) enum ProfileCommand {
    /// Make a profile, and switch to it.
    New {
        /// The profile, as `<game>/<name>` (in quotes if the name has
        /// spaces). `patchwork game list` lists the games' ids.
        profile: String,
        /// What it picks for one of the game's env axes, as `<axis>=<value>`
        /// (`version=1.21.1`, `loader=neoforge`); may be given more than
        /// once. What it has to have picked and isn't given is picked for
        /// it (Minecraft's latest release); `patchwork env` changes them
        /// later.
        #[arg(long = "env", value_name = "AXIS=VALUE")]
        env: Vec<String>,
    },
    /// List profiles.
    List,
    /// Switch to a profile, so other commands act on it.
    Use {
        /// The profile, as `<game>/<name>`.
        profile: String,
    },
    /// Delete a profile, with its lockfile and deploy history.
    ///
    /// A deployed profile has to be undeployed first.
    Remove {
        /// The profile, as `<game>/<name>`.
        profile: String,
    },
    /// Rename a profile.
    ///
    /// It stays a profile for the same game. A synced one is only renamed
    /// for you (and your linked computers), unless you `--suggest` the name
    /// to everyone it's shared with; each of them is asked whether to take
    /// it. Renaming it to the name someone suggested takes it, and to its
    /// own name keeps that.
    Rename {
        /// The profile, as `<game>/<name>`.
        profile: String,
        /// Its new name, without the game.
        name: String,
        /// Suggest the name to everyone the profile's shared with.
        #[arg(long)]
        suggest: bool,
    },
    /// Copy a profile, mods and all, to a new name for the same game.
    Copy {
        /// The profile, as `<game>/<name>`.
        profile: String,
        /// The copy's name, without the game.
        name: String,
    },
    /// Export the profile to share it.
    #[command(after_help = help::examples(&[
        ("Export it as a patchwork zip", "patchwork profile export"),
        ("As an r2modman profile", "patchwork profile export --format r2modman"),
        ("As a list of links, printed", "patchwork profile export --format urls"),
    ]))]
    Export {
        /// The format, from `patchwork profile formats`.
        #[arg(short, long, default_value = "patchwork")]
        format: String,
        /// Where to write it; `-` for stdout. Files default to
        /// `<name>.<ext>`, and text (codes, links) to stdout.
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// Import a profile from a file, a code or a list of links, and switch to it.
    #[command(after_help = help::examples(&[
        ("Import an r2modman profile", "patchwork profile import ~/Downloads/friends.r2z"),
        ("Import a Modrinth modpack from its page", "patchwork profile import https://modrinth.com/modpack/fabulously-optimized --game minecraft"),
        ("Import a file of mod links, for a game", "patchwork profile import - --game lethal-company < links.txt"),
    ]))]
    Import {
        /// A file, a Thunderstore profile code, a modpack's link, or a list
        /// of links; `-` reads it from stdin.
        input: String,
        /// The format, from `patchwork profile formats`; worked out from the
        /// input if not given.
        #[arg(short, long)]
        format: Option<String>,
        /// The game it's for, if the format doesn't say.
        #[arg(long)]
        game: Option<String>,
        /// What to call it, instead of the name it was shared with.
        #[arg(long)]
        name: Option<String>,
        /// Update the profile if it's already here, rather than failing.
        #[arg(long)]
        replace: bool,
        /// For a link to a modpack (with `--game`): the version of it to
        /// import. The one the link pins, or else the newest release, if
        /// not given.
        #[arg(long)]
        pack_version: Option<String>,
    },
    /// List the formats profiles can be exported to and imported from.
    Formats,
    /// Show or set how the profile is kept up to date in the background.
    ///
    /// On this computer only. The daemon does it while it's running and the
    /// app's closed, never while the game is.
    Keep {
        /// `off`; `deploy` to deploy it again whenever it's out of date; or
        /// `update` to also move mods that aren't pinned to their newest
        /// versions first. Without it, shows what's set.
        level: Option<KeepUpToDate>,
        /// Keep it up to date now, once, rather than waiting for the
        /// daemon.
        #[arg(long)]
        now: bool,
    },
}

pub(crate) async fn run(
    pw: &Patchwork,
    command: ProfileCommand,
    explicit: &Option<String>,
) -> Result<()> {
    match command {
        ProfileCommand::New { profile, env } => {
            let Some((game, name)) = profile.split_once('/') else {
                bail!("`{profile}` isn't a valid profile; expected `<game>/<name>`");
            };
            let mut picks = std::collections::BTreeMap::new();
            for pick in &env {
                let Some((axis, value)) = pick.split_once('=') else {
                    bail!("`{pick}` isn't an env pick; expected `<axis>=<value>`");
                };
                picks.insert(axis.trim().to_owned(), value.trim().to_owned());
            }
            let created = pw.create_profile_with(game, name, &picks)?;
            pw.start_env(&created).await?;
            pw.use_profile(&created)?;
            let loaded = pw.load_profile(&created)?;
            println!("created {} and switched to it", loaded.label());
            if let Some(version) = loaded.env.get("version") {
                println!(
                    "  for version {version}; `patchwork env version <version>` picks another"
                );
            }
        }
        ProfileCommand::List => {
            let current = pw.current_profile()?;
            for (profile, loaded) in pw.profiles()? {
                let mark = if Some(&profile) == current.as_ref() {
                    '*'
                } else {
                    ' '
                };
                println!("{mark} {}", loaded.label());
            }
        }
        ProfileCommand::Use { profile } => {
            pw.use_profile(&pw.find_profile(&profile)?)?;
            println!("switched to {profile}");
        }
        ProfileCommand::Remove { profile } => {
            let found = pw.find_profile(&profile)?;
            let instance = pw.instance_contents(&found)?;
            pw.remove_profile(&found)?;
            println!("removed {profile}");
            if let Some(instance) = instance {
                println!(
                    "and its instance folder, {} ({:.1} MB)",
                    instance.dir.display(),
                    instance.bytes as f64 / 1e6
                );
            }
        }
        ProfileCommand::Rename {
            profile,
            name,
            suggest,
        } => {
            let found = pw.find_profile(&profile)?;
            pw.rename_profile(&found, &name, suggest)?;
            println!("renamed {profile} to {}", pw.load_profile(&found)?.label());
        }
        ProfileCommand::Copy { profile, name } => {
            let copy = pw.duplicate_profile(&pw.find_profile(&profile)?, &name)?;
            println!("copied {profile} to {}", pw.load_profile(&copy)?.label());
        }
        ProfileCommand::Export { format, output } => {
            let (profile, loaded) = selected(pw, explicit)?;
            let extension = pw.format(&format)?.extension();
            let output = output.or_else(|| {
                extension.map(|ext| PathBuf::from(format!("{}.{ext}", file_stem(&loaded.name))))
            });
            let bytes = pw.export_profile(&profile, &format).await?;
            match output {
                Some(path) if path != Path::new("-") => {
                    std::fs::write(&path, bytes)
                        .with_context(|| format!("writing {}", path.display()))?;
                    eprintln!("exported {} to {}", loaded.label(), path.display());
                }
                _ => std::io::stdout().write_all(&bytes)?,
            }
        }
        ProfileCommand::Import {
            input,
            format,
            game,
            name,
            replace,
            pack_version,
        } => {
            let bytes = if input == "-" {
                let mut bytes = Vec::new();
                std::io::stdin().read_to_end(&mut bytes)?;
                bytes
            } else if Path::new(&input).is_file() {
                std::fs::read(&input).with_context(|| format!("reading {input}"))?
            } else {
                input.into_bytes()
            };
            let options = ImportOptions {
                format: format.as_deref(),
                game: game.as_deref(),
                name: name.as_deref(),
                replace,
                pack_version: pack_version.as_deref(),
                env: None,
            };
            let imported = pw.import_profile(&bytes, &options).await?;
            pw.use_profile(&imported.profile)?;
            let verb = if imported.replaced {
                "updated"
            } else {
                "imported"
            };
            println!(
                "{verb} {} ({} mods, from {}) and switched to it; run `patchwork deploy` to install them",
                imported.label, imported.mods, imported.format
            );
        }
        ProfileCommand::Formats => {
            for format in pw.formats() {
                println!("{:<18} {}", format.id(), format.description());
            }
        }
        ProfileCommand::Keep { level, now } => {
            let (profile, loaded) = selected(pw, explicit)?;
            let label = loaded.label();
            if let Some(level) = level {
                pw.set_keep_up_to_date(&profile, level)?;
            }
            let level = pw.keep_up_to_date(&profile)?;
            println!("{label}: {}", describe_level(level));
            if level != KeepUpToDate::Off
                && let Some(fix) = patchwork_daemon::autodeploy::background_off(pw.paths())?
            {
                let issue = patchwork_daemon::autodeploy::background_issue(fix.clone());
                println!("{}", issue.message);
                println!("to fix it, run `{}`", fix.command(None));
            }
            if now {
                if level == KeepUpToDate::Off {
                    bail!("{label} isn't kept up to date; pass `deploy` or `update` to turn it on");
                }
                let outcome = pw.keep_up_to_date_pass(&profile, &Cancel::never()).await?;
                print_outcome(&label, &outcome);
                if let Some(record) = pw.keep_record(&profile)? {
                    print_skipped(&label, &record.skipped);
                }
            } else if let Some(record) = pw.keep_record(&profile)? {
                print!(
                    "last checked {}: ",
                    record.checked.strftime("%Y-%m-%d %H:%M")
                );
                print_outcome(&label, &record.outcome);
                if let Some(at) = record.last_change {
                    println!("last deployed by itself {}", at.strftime("%Y-%m-%d %H:%M"));
                }
                print_skipped(&label, &record.skipped);
            }
        }
    }
    Ok(())
}

fn describe_level(level: KeepUpToDate) -> &'static str {
    match level {
        KeepUpToDate::Off => "not kept up to date (off)",
        KeepUpToDate::Deploy => "kept deployed (deploy)",
        KeepUpToDate::Update => "updated and kept deployed (update)",
    }
}

fn print_skipped(label: &str, skipped: &[SkippedUpdate]) {
    for s in skipped {
        let to =
            s.to.as_deref()
                .map(|v| format!(" to {v}"))
                .unwrap_or_default();
        println!("couldn't update {}{to}: {}", s.name, s.error);
        if let Some(fix) = s.blocker.as_ref().and_then(|b| b.fix()) {
            println!("  to fix it, run `{}`", fix.command(Some(label)));
        }
    }
}

fn print_outcome(label: &str, outcome: &KeepOutcome) {
    println!("{}", outcome.describe(label));
    match outcome {
        KeepOutcome::Deployed { updated, .. } | KeepOutcome::WaitingForGame { updated } => {
            for u in updated {
                let v = |v: &Option<String>| v.clone().unwrap_or_else(|| "?".to_owned());
                println!("  ~ {} {} -> {}", u.name, v(&u.from), v(&u.to));
            }
        }
        KeepOutcome::NeedsYou { blocker } => {
            println!("{}", blocker.detail);
            for fix in &blocker.fixes {
                println!("to fix it, run `{}`", fix.command(Some(label)));
            }
        }
        _ => {}
    }
}

/// `name` as a file name that works everywhere: profile names can have
/// characters Windows doesn't allow in one.
fn file_stem(name: &str) -> String {
    name.chars()
        .map(|c| {
            if matches!(c, '<' | '>' | ':' | '"' | '\\' | '|' | '?' | '*') {
                '-'
            } else {
                c
            }
        })
        .collect::<String>()
        .trim_end_matches(['.', ' '])
        .to_owned()
}
