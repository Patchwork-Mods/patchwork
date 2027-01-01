//! `patchwork extension`: extensions installed from the registry, a link or
//! a file, rather than built in (WebAssembly components).

use std::io::{IsTerminal, Write};
use std::path::PathBuf;

use anyhow::{Result, bail};
use clap::Subcommand;
use patchwork_builtin::extensions::{self, Prepared, Wanted};
use patchwork_core::Patchwork;
use patchwork_core::ext::install::{self, Installed, Listing, Origin};
use patchwork_core::hash::ContentHash;

#[derive(Subcommand)]
pub(crate) enum ExtensionCommand {
    /// List installed extensions and those the registry offers (the
    /// default with no command).
    List,
    /// Install an extension: one the registry lists, by id, or a `.wasm`
    /// file, by link or path.
    ///
    /// If it fetches from the internet, you're asked first which sites it
    /// can fetch from. It's loaded the next time patchwork starts.
    Install {
        /// An id from `patchwork extension list`, an https link, or a file.
        what: String,
        /// Don't ask; allow the sites it fetches from.
        #[arg(long, short)]
        yes: bool,
    },
    /// Update extensions installed from the registry.
    Update {
        /// Only this one.
        id: Option<String>,
        /// Don't ask about sites a new version fetches from; allow them.
        #[arg(long, short)]
        yes: bool,
    },
    /// Remove an installed extension. What it keeps for profiles stays in
    /// them.
    Remove { id: String },
    /// Turn an installed extension back on.
    Enable { id: String },
    /// Keep an installed extension without loading it.
    Disable { id: String },
    /// Let an installed extension fetch from sites it wants to that
    /// weren't allowed when it was installed.
    Allow {
        id: String,
        #[arg(long, short)]
        yes: bool,
    },
    /// For extension authors: print the registry listing
    /// (`extensions/<id>.toml`) for a `.wasm` file that will be
    /// downloadable from `url`. Its id, hosts and hash come from the file.
    Listing {
        file: PathBuf,
        /// Where the file will be downloaded from (https).
        #[arg(long)]
        url: String,
        #[arg(long)]
        version: String,
        /// Its name, for people.
        #[arg(long)]
        name: String,
        #[arg(long, default_value = "")]
        description: String,
        /// A game it's for, by id; give it again for each one.
        #[arg(long = "game")]
        games: Vec<String>,
        #[arg(long)]
        homepage: Option<String>,
    },
}

pub(crate) async fn run(pw: &Patchwork, command: Option<ExtensionCommand>) -> Result<()> {
    let paths = pw.paths();
    match command.unwrap_or(ExtensionCommand::List) {
        ExtensionCommand::List => list(pw),
        ExtensionCommand::Install { what, yes } => {
            let wanted = wanted(pw, &what)?;
            let prepared = extensions::prepare(paths, wanted).await?;
            confirm_and_finish(pw, prepared, yes)
        }
        ExtensionCommand::Update { id, yes } => update(pw, id, yes).await,
        ExtensionCommand::Remove { id } => {
            install::remove(paths, &id)?;
            println!("removed {id}");
            Ok(())
        }
        ExtensionCommand::Enable { id } => {
            install::set_enabled(paths, &id, true)?;
            println!("{id} is on; it's loaded the next time patchwork starts");
            Ok(())
        }
        ExtensionCommand::Disable { id } => {
            install::set_enabled(paths, &id, false)?;
            println!("{id} is off");
            Ok(())
        }
        ExtensionCommand::Allow { id, yes } => {
            let hosts = extensions::hosts_to_allow(paths, &id)?;
            if hosts.is_empty() {
                println!("{id} fetches only from sites it's allowed to");
                return Ok(());
            }
            if !yes && !ask(&format!("let {id} fetch from {}?", hosts.join(", ")))? {
                bail!("nothing changed");
            }
            install::allow_hosts(paths, &id, &hosts)?;
            println!("{id} can fetch from {}", hosts.join(", "));
            Ok(())
        }
        ExtensionCommand::Listing {
            file,
            url,
            version,
            name,
            description,
            games,
            homepage,
        } => {
            if !url.starts_with("https://") {
                bail!("the link has to be https");
            }
            let (id, hosts) = extensions::describe(&file)?;
            install::check_id(&id)?;
            let listing = Listing {
                id,
                name,
                description,
                version,
                url,
                hash: ContentHash::of_file(&file)?,
                hosts,
                games,
                homepage,
            };
            print!("{}", toml::to_string(&listing)?);
            Ok(())
        }
    }
}

/// What `what` names: a listed id, a link, or a file.
fn wanted(pw: &Patchwork, what: &str) -> Result<Wanted> {
    if what.starts_with("https://") || what.starts_with("http://") {
        return Ok(Wanted::Url(what.to_owned()));
    }
    let path = PathBuf::from(what);
    if path.is_file() {
        return Ok(Wanted::File(path));
    }
    Ok(Wanted::Listed(install::listing(&pw.registry(), what)?))
}

/// Asks the user about the hosts `prepared` would fetch from, if any are
/// new, then installs it.
fn confirm_and_finish(pw: &Patchwork, prepared: Prepared, yes: bool) -> Result<()> {
    let id = prepared.id.clone();
    if prepared.replaces_builtin {
        println!("{id} takes the place of the extension of that name built into patchwork");
    }
    if !prepared.new_hosts.is_empty() && !yes {
        let hosts = prepared.new_hosts.join(", ");
        let question = match prepared.update {
            true => format!("the new version of {id} wants to fetch from {hosts} too. Allow it?"),
            false => format!("{id} fetches from {hosts}. Allow it?"),
        };
        if !ask(&question)? {
            bail!("{id} wasn't installed");
        }
    }
    let verb = if prepared.update {
        "updated"
    } else {
        "installed"
    };
    let version = prepared
        .version
        .as_ref()
        .map(|v| format!(" {v}"))
        .unwrap_or_default();
    extensions::finish(pw.paths(), prepared)?;
    println!("{verb} {id}{version}; it's loaded the next time patchwork starts");
    Ok(())
}

/// A yes or no from the terminal; no without one.
fn ask(question: &str) -> Result<bool> {
    if !std::io::stdin().is_terminal() {
        bail!("{question} (give --yes to allow it without asking)");
    }
    eprint!("{question} [y/N] ");
    std::io::stderr().flush()?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    Ok(matches!(line.trim(), "y" | "Y" | "yes" | "Yes"))
}

async fn update(pw: &Patchwork, only: Option<String>, yes: bool) -> Result<()> {
    let registry = pw.registry();
    let (listings, _) = install::listings(&registry);
    let installed = Installed::load(pw.paths())?;
    if let Some(id) = &only
        && installed.get(id).is_none()
    {
        bail!("no extension `{id}` is installed");
    }
    let updates: Vec<Listing> = installed
        .updates(&listings)
        .filter(|(id, ..)| only.as_deref().is_none_or(|o| o == *id))
        .map(|(.., listing)| listing.clone())
        .collect();
    if updates.is_empty() {
        println!("nothing to update");
        return Ok(());
    }
    for listing in updates {
        let prepared = extensions::prepare(pw.paths(), Wanted::Listed(listing)).await?;
        confirm_and_finish(pw, prepared, yes)?;
    }
    Ok(())
}

fn list(pw: &Patchwork) -> Result<()> {
    if !extensions::supported() {
        println!("(this build of patchwork can't run extensions compiled to WebAssembly)");
    }
    let registry = pw.registry();
    let (listings, problems) = install::listings(&registry);
    for problem in problems {
        eprintln!("warning: {problem}");
    }
    let installed = Installed::load(pw.paths())?;
    let loaded: Vec<&str> = pw.extensions().collect();
    if !installed.extensions.is_empty() {
        println!("installed:");
        for (id, ext) in &installed.extensions {
            let version = ext
                .version
                .as_ref()
                .map(|v| format!(" {v}"))
                .unwrap_or_default();
            let from = &ext.from;
            let state = match (ext.enabled, loaded.contains(&id.as_str())) {
                (false, _) => " (off)",
                (true, false) => " (not loaded)",
                (true, true) => "",
            };
            let update = listings
                .iter()
                .find(|l| l.id == *id && ext.from == Origin::Registry && l.hash != ext.hash)
                .map(|l| format!(", {} available", l.version))
                .unwrap_or_default();
            println!("  {id}{version}{state} from {from}{update}");
            if !ext.hosts.is_empty() {
                println!("    fetches from {}", ext.hosts.join(", "));
            }
        }
    }
    let available: Vec<&Listing> = listings
        .iter()
        .filter(|l| installed.get(&l.id).is_none())
        .collect();
    if !available.is_empty() {
        println!("available:");
        for listing in available {
            println!("  {} {}: {}", listing.id, listing.version, listing.name);
            if !listing.description.is_empty() {
                println!("    {}", listing.description);
            }
            if !listing.hosts.is_empty() {
                println!("    fetches from {}", listing.hosts.join(", "));
            }
        }
    }
    if installed.extensions.is_empty() && listings.is_empty() {
        println!("no extensions are installed, and the registry lists none");
    }
    Ok(())
}
