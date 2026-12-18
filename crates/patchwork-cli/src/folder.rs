//! `patchwork folder`: groups of the profile's mods.

use anyhow::{Result, bail};
use clap::Subcommand;
use patchwork_core::Patchwork;
use patchwork_core::set::{FolderSource, OtherFolder};

use crate::common::selected;

#[derive(Subcommand)]
pub(crate) enum FolderCommand {
    /// List the profile's folders and what's in each.
    List,
    /// Make a folder, and put mods in it.
    ///
    /// It goes where the first of them is in the load order; a folder's
    /// mods are always kept together.
    Add {
        /// The folder's name.
        name: String,
        /// Mods to put in it.
        mods: Vec<String>,
    },
    /// List the folders the game's other profiles have, for `folder use`.
    Others,
    /// Use another profile's folder in this one too.
    ///
    /// It's the same folder in both: adding, removing or reordering its
    /// mods changes it in every profile that has it, while turning them on
    /// or off is each profile's own.
    Use {
        /// The folder, by name (see `folder others`).
        folder: String,
        /// The profile it's from, by name, if more than one has a folder
        /// called that.
        #[arg(long)]
        from: Option<String>,
        /// Copy its mods in as a folder of this profile's own instead, which
        /// changes apart from the other's.
        #[arg(long)]
        copy: bool,
        /// In a synced profile, use it just for you: its mods go only to
        /// your own computers, not everyone who has the profile.
        #[arg(long, conflicts_with = "copy")]
        personal: bool,
    },
    /// Save someone's change to a shared folder in every profile that has it.
    ///
    /// For when someone you sync a profile with changes a folder that other
    /// profiles of yours share. `folder keep` keeps the change to this
    /// profile instead.
    Everywhere {
        /// The folder, by name.
        folder: String,
    },
    /// Keep someone's change to a shared folder to this profile.
    ///
    /// For when someone you sync a profile with changes a folder that other
    /// profiles of yours share. The folder stays as it was in the others.
    /// `folder everywhere` saves the change in all of them instead.
    Keep {
        /// The folder, by name.
        folder: String,
    },
    /// Rename a folder, in every profile that shares it.
    Rename {
        /// The folder, by name.
        folder: String,
        /// Its new name.
        name: String,
    },
    /// Remove a folder, leaving its mods where they are.
    Remove {
        /// The folder, by name.
        folder: String,
    },
    /// Put a mod at the end of a folder, or take it out of its folder.
    Put {
        /// The mod, by name.
        name: String,
        /// The folder; without it, the mod is taken out of the one it's in.
        folder: Option<String>,
    },
    /// Keep mods of a synced profile to yourself.
    ///
    /// They go in its Personal folder, and are synced only to your own
    /// linked computers. `folder publish` puts them back.
    Personal {
        /// The mods, by name.
        #[arg(required = true)]
        mods: Vec<String>,
    },
    /// Share personal mods with everyone who has the profile again.
    Publish {
        /// The mods, by name.
        #[arg(required = true)]
        mods: Vec<String>,
    },
    /// Make a synced profile's folder optional, for each person to turn on.
    ///
    /// Everyone gets its mods, but each person turns them on for themselves
    /// (with `folder on`). They stay as they are for you.
    Optional {
        /// The folder, by name.
        folder: String,
    },
    /// Make an optional folder required again.
    ///
    /// Everyone gets its mods on or off as you have them.
    Required {
        /// The folder, by name.
        folder: String,
    },
    /// Turn on every mod in a folder (in an optional one, just for you).
    On {
        /// The folder, by name.
        folder: String,
    },
    /// Turn off every mod in a folder (in an optional one, just for you).
    Off {
        /// The folder, by name.
        folder: String,
    },
}

pub(crate) fn run(pw: &Patchwork, command: FolderCommand, explicit: &Option<String>) -> Result<()> {
    let (profile, loaded) = selected(pw, explicit)?;
    match command {
        FolderCommand::List => {
            if loaded.shown_folders().next().is_none() {
                println!("{} has no folders", loaded.label());
            }
            for f in loaded.shown_folders() {
                let mods: Vec<_> = loaded
                    .mods
                    .iter()
                    .filter(|m| m.folder == Some(f.id))
                    .collect();
                let off = mods.iter().filter(|m| !m.enabled).count();
                let off = if f.optional {
                    match mods.len() - off {
                        0 => ", optional, off for you".to_owned(),
                        on => format!(", optional, {on} on for you"),
                    }
                } else if off > 0 {
                    format!(", {off} disabled")
                } else {
                    String::new()
                };
                let shared = if f.id == loaded.id {
                    format!(", only on {}", personal_place(pw))
                } else if let Some(include) = loaded.include(f.id) {
                    let others: Vec<String> = pw
                        .profiles_including(f.id)?
                        .iter()
                        .filter(|p| **p != profile)
                        .filter_map(|p| pw.load_profile(p).ok().map(|l| l.name))
                        .collect();
                    let only = if include.personal {
                        format!(", only on {}", personal_place(pw))
                    } else {
                        String::new()
                    };
                    format!(", shared with {}{only}", others.join(", "))
                } else {
                    String::new()
                };
                println!("{} ({} mods{off}{shared})", f.name, mods.len());
                for m in mods {
                    println!("  {}", m.name);
                }
            }
        }
        FolderCommand::Others => {
            let others = pw.other_folders(&profile)?;
            if others.is_empty() {
                println!("{}'s other profiles have no folders", loaded.game);
            }
            for f in others {
                println!("{} ({} mods, {})", f.name, f.mods.len(), whose(&f));
                for m in &f.mods {
                    println!("  {m}");
                }
                if !f.already.is_empty() {
                    println!(
                        "  {} has {} of its own already",
                        loaded.label(),
                        f.already.join(", ")
                    );
                }
                if f.personal {
                    println!(
                        "  you follow {}, so used here it'd only be on {}",
                        loaded.label(),
                        personal_place(pw)
                    );
                }
            }
        }
        FolderCommand::Use {
            folder,
            from,
            copy,
            personal,
        } => {
            let found = other_folder(pw.other_folders(&profile)?, &folder, from.as_deref())?;
            pw.use_folder(&profile, &found.source, !copy, personal)?;
            // a set keeps the id of the folder it was made from
            let id = match found.source {
                FolderSource::Set { set } => set,
                FolderSource::Folder { folder, .. } => folder,
            };
            let personal = pw
                .load_profile(&profile)?
                .include(id)
                .is_some_and(|i| i.personal);
            if copy {
                println!("copied {} into {}", found.name, loaded.label());
            } else {
                let only = if personal {
                    format!(", only on {}", personal_place(pw))
                } else {
                    String::new()
                };
                println!(
                    "{} now shares {} with {}{only}",
                    loaded.label(),
                    found.name,
                    found.profiles.join(", ")
                );
            }
        }
        FolderCommand::Everywhere { folder } => {
            pw.use_folder_everywhere(&profile, &folder)?;
            println!("{folder} is the same in every profile that has it again");
        }
        FolderCommand::Keep { folder } => {
            pw.keep_folder_here(&profile, &folder)?;
            println!(
                "{folder} is {}'s own now; the other profiles keep it as it was",
                loaded.label()
            );
        }
        FolderCommand::Add { name, mods } => {
            let folder = pw.add_folder(&profile, &name, &mods)?;
            println!("added folder {}", folder.name);
        }
        FolderCommand::Rename { folder, name } => {
            pw.rename_folder(&profile, &folder, &name)?;
            println!("renamed {folder} to {}", name.trim());
        }
        FolderCommand::Remove { folder } => {
            pw.remove_folder(&profile, &folder)?;
            println!("removed folder {folder}; its mods are still in the profile");
        }
        FolderCommand::Put { name, folder } => {
            pw.set_mod_folder(&profile, &name, folder.as_deref())?;
            match folder {
                Some(folder) => println!("put {name} in {folder}"),
                None => println!("took {name} out of its folder"),
            }
        }
        FolderCommand::Personal { mods } => {
            pw.set_personal(&profile, &mods, true)?;
            println!("{} only on {} now", is_are(&mods), personal_place(pw));
        }
        FolderCommand::Publish { mods } => {
            pw.set_personal(&profile, &mods, false)?;
            println!("{} synced to everyone now", is_are(&mods));
        }
        FolderCommand::Optional { folder } => {
            pw.set_folder_optional(&profile, &folder, true)?;
            println!(
                "{folder} is optional now: everyone gets its mods, and turns them on for \
                 themselves"
            );
        }
        FolderCommand::Required { folder } => {
            pw.set_folder_optional(&profile, &folder, false)?;
            println!("{folder} is required now: everyone has its mods as you do");
        }
        FolderCommand::On { folder } => {
            pw.set_folder_enabled(&profile, &folder, true)?;
            match loaded.find_folder(&folder).is_ok_and(|f| f.optional) {
                true => println!("enabled the mods in {folder}, just for you"),
                false => println!("enabled the mods in {folder}"),
            }
        }
        FolderCommand::Off { folder } => {
            pw.set_folder_enabled(&profile, &folder, false)?;
            match loaded.find_folder(&folder).is_ok_and(|f| f.optional) {
                true => println!("disabled the mods in {folder}, just for you"),
                false => println!("disabled the mods in {folder}"),
            }
        }
    }
    Ok(())
}

/// Where a folder another profile has is, for listing it.
fn whose(f: &OtherFolder) -> String {
    match f.profiles.as_slice() {
        [] => "in no profile".to_owned(),
        [one] => format!("from {one}"),
        all => format!("shared by {}", all.join(", ")),
    }
}

/// The folder of `others` called `name`, from the profile `from` if given.
fn other_folder(others: Vec<OtherFolder>, name: &str, from: Option<&str>) -> Result<OtherFolder> {
    let mut found: Vec<OtherFolder> = others
        .into_iter()
        .filter(|f| f.name.eq_ignore_ascii_case(name))
        .filter(|f| from.is_none_or(|from| f.profiles.iter().any(|p| p.eq_ignore_ascii_case(from))))
        .collect();
    match found.len() {
        0 => match from {
            Some(from) => bail!("{from} has no folder named `{name}` to use here"),
            None => bail!("no other profile has a folder named `{name}` to use here"),
        },
        1 => Ok(found.remove(0)),
        _ => {
            let all: Vec<String> = found.iter().map(whose).collect();
            bail!(
                "more than one profile has a folder named `{name}` ({}); say which with --from",
                all.join("; ")
            )
        }
    }
}

/// `mods` and "is" or "are".
fn is_are(mods: &[String]) -> String {
    match mods {
        [one] => format!("{one} is"),
        _ => format!("{} are", mods.join(", ")),
    }
}

/// Where a synced profile's personal mods are kept: this computer, or all
/// of the person's linked ones (see `patchwork_sync`'s devices document).
fn personal_place(pw: &Patchwork) -> &'static str {
    if patchwork_sync::devices_linked(&pw.paths().sync()).unwrap_or(false) {
        "your linked computers"
    } else {
        "this computer"
    }
}
