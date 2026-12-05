//! `patchwork profile`: making, picking, importing and exporting profiles.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::Subcommand;
use patchwork_core::{ImportOptions, Patchwork};

use crate::common::selected;

#[derive(Subcommand)]
pub(crate) enum ProfileCommand {
    /// Create a profile (as <game>/<name>, quoted if the name has spaces) and
    /// switch to it.
    New { profile: String },
    /// List profiles.
    List,
    /// Switch to a profile.
    Use { profile: String },
    /// Delete a profile, along with its lockfile and its deploy history. A
    /// deployed profile has to be undeployed first.
    Remove { profile: String },
    /// Rename a profile; it stays for the same game.
    Rename { profile: String, name: String },
    /// Copy a profile, mods and all, to a new name for the same game.
    Copy { profile: String, name: String },
    /// Export the profile to share it (see `profile formats`).
    Export {
        #[arg(short, long, default_value = "patchwork")]
        format: String,
        /// Where to write it; `-` for stdout. Files default to
        /// `<name>.<ext>`, and text (codes, links) to stdout.
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// Import a profile from a file, a code or a list of links (`-` reads
    /// stdin), and switch to it.
    Import {
        input: String,
        /// Worked out from the input if not given.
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
}

pub(crate) async fn run(
    pw: &Patchwork,
    command: ProfileCommand,
    explicit: &Option<String>,
) -> Result<()> {
    match command {
        ProfileCommand::New { profile } => {
            let Some((game, name)) = profile.split_once('/') else {
                bail!("`{profile}` isn't a valid profile; expected `<game>/<name>`");
            };
            let created = pw.create_profile(game, name)?;
            pw.use_profile(&created)?;
            let label = pw.load_profile(&created)?.label();
            println!("created {label} and switched to it");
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
        ProfileCommand::Rename { profile, name } => {
            let found = pw.find_profile(&profile)?;
            pw.rename_profile(&found, &name)?;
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
    }
    Ok(())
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
