//! `patchwork set`: shared sets of mods that several profiles include,
//! each shown in them as a linked folder. They're made by `patchwork folder
//! use`, and go once only one profile has them.

use anyhow::Result;
use clap::Subcommand;
use patchwork_core::Patchwork;

use crate::common::selected;

#[derive(Subcommand)]
pub(crate) enum SetCommand {
    /// List the game's sets, and which profiles include each.
    List,
    /// Include a set in the profile, as a linked folder.
    ///
    /// Changing what's in it changes the set, for every profile that
    /// includes it; only turning its mods on or off is the profile's own.
    Include {
        /// The set, by name (see `set list`).
        set: String,
        /// The profile's own mod it goes after; after all of them if left
        /// out.
        #[arg(long)]
        after: Option<String>,
        /// In a synced profile, include it just for you: its mods go only
        /// to your own computers, not everyone who has the profile.
        #[arg(long)]
        personal: bool,
    },
    /// Copy a set's mods into the profile as a folder of its own.
    ///
    /// Unlike including it, changing them afterwards doesn't change the
    /// set.
    Copy {
        /// The set, by name (see `set list`).
        set: String,
    },
    /// Stop the profile including a set.
    ///
    /// Its mods stay, as a folder of the profile's own, unless `--remove`.
    /// A set only one profile has left becomes that one's own folder again.
    Unlink {
        /// The set, by name.
        set: String,
        /// Take the set's mods out of the profile too.
        #[arg(long)]
        remove: bool,
    },
    /// Keep a set the profile includes just for you.
    ///
    /// Its mods aren't synced to everyone who has the profile, only to your
    /// own computers.
    Personal {
        /// The set, by name.
        set: String,
    },
    /// Rename a set, for every profile that includes it.
    Rename {
        /// The set, by name.
        set: String,
        /// Its new name.
        name: String,
    },
    /// Delete a set that no profile includes.
    ///
    /// Sets go by themselves once no profile has them; this is for ones
    /// left over from older versions of patchwork, from before they did.
    Remove {
        /// The set, by name.
        set: String,
    },
}

pub(crate) fn run(pw: &Patchwork, command: SetCommand, explicit: &Option<String>) -> Result<()> {
    let (profile, loaded) = selected(pw, explicit)?;
    let game = &loaded.game;
    match command {
        SetCommand::List => {
            let sets = pw.sets(game)?;
            if sets.is_empty() {
                println!("{game} has no sets");
            }
            let mut includers = pw.includers()?;
            for set in sets {
                let including: Vec<String> = includers
                    .remove(&set.id)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|(_, label)| label)
                    .collect();
                let mark = if loaded.include(set.id).is_some() {
                    '*'
                } else {
                    ' '
                };
                println!("{mark} {} ({} mods)", set.name, set.mods.len());
                for m in &set.mods {
                    println!("    {}", m.name);
                }
                if !including.is_empty() {
                    println!("    included by {}", including.join(", "));
                }
            }
        }
        SetCommand::Include {
            set,
            after,
            personal,
        } => {
            let set = pw.find_set(game, &set)?;
            pw.include_set(&profile, set.id, after.as_deref(), personal)?;
            let personal = pw
                .load_profile(&profile)?
                .include(set.id)
                .is_some_and(|i| i.personal);
            if personal {
                println!(
                    "{} now includes {} just for you, on your own computers only",
                    loaded.label(),
                    set.name
                );
            } else {
                println!("{} now includes {}", loaded.label(), set.name);
            }
        }
        SetCommand::Copy { set } => {
            let set = pw.find_set(game, &set)?;
            pw.copy_set(&profile, set.id)?;
            println!("copied {} into {}", set.name, loaded.label());
        }
        SetCommand::Unlink { set, remove } => {
            // one that's missing goes by its id
            let missing = loaded
                .includes
                .iter()
                .find(|i| i.linked.is_none() && i.set.to_string() == set);
            if let Some(include) = missing {
                pw.unlink_set(&profile, include.set, false)?;
                println!(
                    "{} no longer includes the missing set {set}",
                    loaded.label()
                );
                return Ok(());
            }
            let set = pw.find_set(game, &set)?;
            pw.unlink_set(&profile, set.id, !remove)?;
            if remove {
                println!("took {} and its mods out of {}", set.name, loaded.label());
            } else {
                println!("{}'s mods are now {}'s own", set.name, loaded.label());
            }
        }
        SetCommand::Personal { set } => {
            let set = pw.find_set(game, &set)?;
            pw.include_personally(&profile, set.id)?;
            println!(
                "{} includes {} just for you now, on your own computers only",
                loaded.label(),
                set.name
            );
        }
        SetCommand::Rename { set, name } => {
            let found = pw.find_set(game, &set)?;
            pw.rename_set(found.id, &name)?;
            println!("renamed {} to {}", found.name, name.trim());
        }
        SetCommand::Remove { set } => {
            let found = pw.find_set(game, &set)?;
            pw.remove_set(found.id)?;
            println!("removed set {}", found.name);
        }
    }
    Ok(())
}
