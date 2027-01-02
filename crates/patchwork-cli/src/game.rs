//! `patchwork game`: setting up games, their paths, settings and runners.

use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use clap::Subcommand;
use patchwork_core::Patchwork;
use patchwork_core::deploy::{DeployTarget, RootId, RootOrigin};
use patchwork_core::edits::game::{GAME_FIELDS, game_field};
use patchwork_core::game_setup::Installed;
use patchwork_core::launch::{self};
use patchwork_core::locate::Locator;

use crate::common::{field_changes, game_install, print_fields, print_setting};
use crate::help;

#[derive(Subcommand)]
pub(crate) enum GameCommand {
    /// List the games patchwork knows, and where each is installed.
    List,
    /// Show a game's definition.
    Show {
        /// The game's id, from `patchwork game list`.
        id: String,
    },
    /// Say where a game is installed.
    SetPath {
        /// The game's id, from `patchwork game list`.
        id: String,
        /// The game's folder.
        path: PathBuf,
    },
    /// Install what a game needs before its mods work, like Celeste's Everest.
    ///
    /// Without `--install`, says whether it's installed. With it, installs
    /// it, or updates it to the newest version (or another, with
    /// `--version`).
    ///
    /// This changes the game's own files, which undeploying doesn't take
    /// back out. A profile can pick the version it uses with `env` (for
    /// Celeste, `patchwork env everest 1.6722.0`), and deploying it asks for
    /// that version to be installed.
    #[command(after_help = help::examples(&[
        ("See whether Everest is installed, then install it", "patchwork game setup celeste"),
        ("", "patchwork game setup celeste --install"),
    ]))]
    Setup {
        /// The game's id, from `patchwork game list`.
        id: String,
        /// Install it (or update it), rather than only saying whether it's
        /// installed.
        #[arg(long)]
        install: bool,
        /// Which of the game's setups, by id (`celeste.everest`); defaults
        /// to its first.
        #[arg(long)]
        setup: Option<String>,
        /// The version to install, newer or older than what's there, as
        /// `patchwork env <axis> --list` lists them; the newest if left
        /// out.
        #[arg(long, requires = "install")]
        version: Option<String>,
    },
    /// Find installed games.
    ///
    /// Looks in every Steam library, and in GOG Galaxy, the Epic Games
    /// Launcher, Heroic and Legendary. Only lists what it finds, unless
    /// given `--set`.
    #[command(after_help = help::examples(&[
        ("Set up every game that's found", "patchwork game detect --set"),
        ("Look for one game", "patchwork game detect skyrim-se"),
    ]))]
    Detect {
        /// The game to look for, by id; every game if left out.
        id: Option<String>,
        /// Use what's found, if it's in one place. Without a game, this sets
        /// up every game that's found and isn't set up yet.
        #[arg(long)]
        set: bool,
    },
    /// List a game's settings.
    ///
    /// How mods are linked into it, its deployer's settings, how it's
    /// started, and where its other folders are. `patchwork game set`
    /// changes them.
    Settings {
        /// The game's id, from `patchwork game list`.
        id: String,
    },
    /// List what can run a game, and each one's settings.
    Runners {
        /// The game's id, from `patchwork game list`.
        id: String,
    },
    /// Change one of a game's settings.
    ///
    /// `patchwork game settings` lists them, and `patchwork game unset` goes
    /// back to the game's own.
    #[command(after_help = format!("{}\n\n{}", help::list("Settings", &[
        ("prefix", "The Wine prefix a Windows game runs in"),
        ("root.<id>", "Where one of the game's other folders is"),
        ("launch", "The way to start it by default (see `patchwork launch --list`)"),
        ("exe", "The program it starts, in the game's folder or from here"),
        ("runner", "What to run it with (see `patchwork game runners`)"),
        ("dll_overrides", "Wine DLL overrides of your own, as `WINEDLLOVERRIDES` takes them"),
        ("play_only", "true to have mods in only while it's played from patchwork (`patchwork launch`)"),
        ("runner.<runner>.<setting>", "One of a runner's settings (see `patchwork game runners`)"),
        ("...", "And the deployer's, as `patchwork game settings` lists them"),
    ]), help::examples(&[
        ("Run a game in a Wine prefix of your own", "patchwork game set skyrim-se prefix ~/Games/prefixes/skyrim"),
        ("Override DLLs for a game run in Wine", "patchwork game set skyrim-se dll_overrides \"dxgi=n,b;mscoree=\""),
        ("Start the game from Steam without mods", "patchwork game set skyrim-se play_only true"),
    ])))]
    Set {
        /// The game's id, from `patchwork game list`.
        id: String,
        /// The setting.
        key: String,
        /// What to set it to.
        value: String,
    },
    /// Go back to what the game's definition says for a setting.
    Unset {
        /// The game's id, from `patchwork game list`.
        id: String,
        /// The setting, as `patchwork game settings` lists it.
        key: String,
    },
    /// Make a new Wine prefix for a Windows game, and run it there from now on.
    ///
    /// A prefix that's there already is used as it is.
    MakePrefix {
        /// The game's id, from `patchwork game list`.
        id: String,
        /// Where to make it; in patchwork's data folder if left out.
        path: Option<PathBuf>,
    },
    /// Change how a game is shown: its name, picture or color.
    ///
    /// Changes go in your own file for it, `<config>/games/<id>.toml`.
    /// With no changes, lists what can be changed.
    #[command(after_help = help::examples(&[
        ("Give a game a shorter name", "patchwork game edit skyrim-se --set name=Skyrim"),
    ]))]
    Edit {
        /// The game's id, from `patchwork game list`.
        id: String,
        /// Change a field, as FIELD=VALUE.
        #[arg(long, value_name = "FIELD=VALUE")]
        set: Vec<String>,
        /// Go back to what the game's definition says for a field.
        #[arg(long, value_name = "FIELD")]
        reset: Vec<String>,
    },
}

pub(crate) async fn run(pw: &Patchwork, command: GameCommand) -> Result<()> {
    match command {
        GameCommand::Edit { id, set, reset } => {
            let changes = field_changes(set, reset, |f| game_field(f).map(|f| f.kind))?;
            let changed = !changes.is_empty();
            if changed {
                pw.set_game_edits(&id, changes)?;
            }
            let ids: Vec<_> = GAME_FIELDS.iter().map(|f| f.id).collect();
            print_fields(&pw.game_fields(&id)?, changed, &ids);
        }
        GameCommand::List => {
            for entry in pw.registry().games() {
                let game = &entry.value;
                let installed = match pw.game_install(&game.id)? {
                    Some(install) => install.path.display().to_string(),
                    None => "not set up".to_owned(),
                };
                let hidden = if game.hidden { " (hidden)" } else { "" };
                let wip = if game.wip.is_on() { " (WIP)" } else { "" };
                println!(
                    "{}  {}{wip}{hidden} [{}]  {installed}",
                    game.id,
                    game.name,
                    entry.origins()
                );
            }
        }
        GameCommand::Show { id } => {
            let registry = pw.registry();
            let entry = registry.game(&id)?;
            println!(
                "# origin: {}, hash: {}",
                entry.origins(),
                entry.hash.short()
            );
            print!("{}", toml::to_string_pretty(&entry.value)?);
            if let Some(env) = pw.game_env(&DeployTarget::Game(id))? {
                println!("# installed: {env}");
            }
        }
        GameCommand::Setup {
            id,
            install: true,
            setup,
            version,
        } => {
            let done = pw
                .set_up_game(&id, setup.as_deref(), version.as_deref())
                .await?;
            println!("installed {} {}", done.name, done.version);
        }
        GameCommand::Setup { id, setup, .. } => {
            let setups = pw.game_setups(&id)?;
            if setups.is_empty() && pw.game_install(&id)?.is_none() {
                bail!("{id} isn't set up; run `patchwork game set-path {id} <dir>` first");
            }
            if setups.is_empty() {
                println!("{id} doesn't need anything installed into its folder");
            }
            for s in setups
                .iter()
                .filter(|s| setup.as_ref().is_none_or(|id| *id == s.id))
            {
                match &s.installed {
                    Installed::Missing => println!(
                        "{} ({}): not installed; run `patchwork game setup {id} --install`",
                        s.name, s.id
                    ),
                    Installed::Present { version } => println!(
                        "{} ({}): installed{}",
                        s.name,
                        s.id,
                        version
                            .as_ref()
                            .map(|v| format!(", {v}"))
                            .unwrap_or_default()
                    ),
                }
            }
        }
        GameCommand::SetPath { id, path } => {
            let install = pw.set_game_path(&id, &path)?;
            println!("{id} is installed at {}", install.path.display());
        }
        GameCommand::Detect { id: Some(id), set } => {
            let registry = pw.registry();
            let def = &registry.game(&id)?.value;
            let found = Locator::scan().find(def);
            if found.is_empty() {
                bail!(
                    "couldn't find where {} is installed; run `patchwork game set-path {id} <dir>` to say",
                    def.name
                );
            }
            for found in &found {
                println!("{}  ({})", found.path.display(), found.origin);
            }
            if set {
                let [found] = found.as_slice() else {
                    bail!(
                        "{} is in more than one place; pick one with `patchwork game set-path {id} <dir>`",
                        def.name
                    );
                };
                let install = pw.set_game_path(&id, &found.path)?;
                println!("{id} is installed at {}", install.path.display());
            }
        }
        GameCommand::Detect { id: None, set } => {
            let locator = Locator::scan();
            let mut any = false;
            for entry in pw.registry().games().filter(|e| !e.value.hidden) {
                let game = &entry.value;
                let found = locator.find(game);
                if found.is_empty() {
                    continue;
                }
                any = true;
                let current = pw.game_install(&game.id)?.map(|i| i.path);
                for found in &found {
                    let mark = if current.as_ref() == Some(&found.path) {
                        "  (set up)"
                    } else {
                        ""
                    };
                    println!(
                        "{}  {}  ({}){mark}",
                        game.id,
                        found.path.display(),
                        found.origin
                    );
                }
                // never moves a game that's already set up
                if set
                    && current.is_none()
                    && let [found] = found.as_slice()
                {
                    pw.set_game_path(&game.id, &found.path)?;
                    println!("  set up {}", game.name);
                }
            }
            if !any {
                println!("no known games were found");
            }
        }
        GameCommand::Settings { id } => {
            let registry = pw.registry();
            let def = &registry.game(&id)?.value;
            let install = pw.game_install(&id)?;
            let link = install.as_ref().and_then(|i| i.link);
            let set = if link.is_some() { "" } else { " (default)" };
            let link = toml::Value::try_from(link.unwrap_or(def.link))?;
            println!("link = {link}{set}");
            for setting in pw.deployer_settings(&id)? {
                print_setting(&setting);
            }
            if let Some(launch) = install.as_ref().and_then(|i| i.launch.as_ref()) {
                println!("launch = {}", toml::Value::from(launch.as_str()));
            }
            if let Some(install) = &install {
                let (exe, how) = match install.exe_path() {
                    Some(exe) => (Some(exe), ""),
                    None => (launch::usual_program(def, &install.path), " (default)"),
                };
                if let Some(exe) = exe {
                    let exe = toml::Value::from(exe.display().to_string());
                    println!("exe = {exe}{how}");
                }
            }
            if let Some(o) = install.as_ref().and_then(|i| i.dll_overrides.as_ref()) {
                println!("dll_overrides = {}", toml::Value::from(o.as_str()));
            }
            if install.as_ref().is_some_and(|i| i.play_only) {
                println!("play_only = true");
            }
            if let Some(choices) = pw.runner_choices(&id)? {
                print_picked_runner(&choices);
                for runner in &choices.runners {
                    for setting in runner.settings.iter().filter(|s| s.origin.is_some()) {
                        print!("runner.{}.", runner.id);
                        print_setting(setting);
                    }
                }
            }
            let Some(roots) = pw.resolve_roots(&DeployTarget::Game(id.clone()))? else {
                return Ok(());
            };
            let set_prefix = install.as_ref().and_then(|i| i.prefix.as_ref());
            if let Some(prefix) = roots.prefix() {
                let how = if set_prefix.is_some() { "" } else { " (found)" };
                println!(
                    "prefix = {}{how}",
                    toml::Value::from(prefix.display().to_string())
                );
            }
            for (root, resolved) in roots.iter() {
                let allow: Vec<_> = resolved.allow.iter().map(|a| a.as_str()).collect();
                let allow = allow.join(", ");
                match &resolved.path {
                    Ok(path) => {
                        let how = match resolved.origin {
                            RootOrigin::Set => "",
                            RootOrigin::Definition => " (default)",
                            RootOrigin::Prefix => " (in the prefix)",
                        };
                        let path = toml::Value::from(path.display().to_string());
                        println!("root.{root} = {path}{how}  # for {allow}");
                    }
                    Err(why) => println!("# root.{root} isn't set: {why}"),
                }
            }
        }
        GameCommand::MakePrefix { id, path } => {
            println!("making a Wine prefix for {id}…");
            let install = pw.make_prefix(&id, path.as_deref())?;
            if let Some(prefix) = &install.prefix {
                println!("{id} runs in {}", prefix.display());
            }
        }
        GameCommand::Runners { id } => {
            let choices = pw.runner_choices(&id)?.with_context(|| {
                format!("patchwork doesn't know where {id} is installed; run `patchwork game set-path {id} <dir>` first")
            })?;
            print_picked_runner(&choices);
            for runner in &choices.runners {
                match &runner.unavailable {
                    Some(why) => println!("{}  {}  [unavailable: {why}]", runner.id, runner.name),
                    None => println!("{}  {}", runner.id, runner.name),
                }
                for setting in &runner.settings {
                    print!("  ");
                    print_setting(setting);
                }
            }
        }
        GameCommand::Set { id, key, value } => {
            let mut install = game_install(pw, &id)?;
            if key == "link" {
                install.link = Some(toml::Value::String(value).try_into()?);
            } else if key == "prefix" {
                install.prefix = Some(PathBuf::from(value));
            } else if key == "launch" {
                install.launch = Some(value);
            } else if key == "exe" {
                // from here if it's here, else in the game's folder
                let exe = PathBuf::from(value);
                install.exe = Some(match exe.exists() {
                    true => std::path::absolute(&exe)?,
                    false => exe,
                });
            } else if key == "runner" {
                install.runner = Some(value);
            } else if key == "dll_overrides" {
                install.dll_overrides = Some(value);
            } else if key == "play_only" {
                install.play_only = parse_bool(&value)?;
                let registry = pw.registry();
                let def = &registry.game(&id)?.value;
                if install.play_only && def.instances.as_ref().is_some_and(|i| i.default) {
                    bail!(
                        "{id}'s profiles have folders of their own, which only patchwork starts, so their mods are only there while it's played from patchwork already"
                    );
                }
            } else if let Some(rest) = key.strip_prefix("runner.") {
                let (runner, setting) = runner_setting_key(rest)?;
                let choices = pw
                    .runner_choices(&id)?
                    .unwrap_or_else(|| unreachable!("game_install found that it's set up"));
                let Some(found) = choices.runners.iter().find(|r| r.id == runner) else {
                    bail!("no runner named `{runner}`; see `patchwork game runners {id}`");
                };
                let Some(spec) = found.settings.iter().find(|s| s.spec.key == setting) else {
                    let keys: Vec<_> = found.settings.iter().map(|s| s.spec.key).collect();
                    if keys.is_empty() {
                        bail!("the runner `{runner}` doesn't have any settings");
                    }
                    bail!(
                        "the runner `{runner}` has no setting `{setting}`; it has {}",
                        keys.join(", ")
                    );
                };
                install
                    .runners
                    .entry(runner.to_owned())
                    .or_default()
                    .insert(setting.to_owned(), spec.spec.parse(&value)?);
            } else if let Some(root) = key.strip_prefix("root.") {
                let root = RootId::new(root).map_err(anyhow::Error::msg)?;
                install.roots.insert(root, PathBuf::from(value));
            } else {
                let settings = pw.deployer_settings(&id)?;
                let Some(setting) = settings.iter().find(|s| s.spec.key == key) else {
                    let keys: Vec<_> = [
                        "link",
                        "prefix",
                        "root.<id>",
                        "launch",
                        "exe",
                        "runner",
                        "runner.<runner>.<setting>",
                        "dll_overrides",
                        "play_only",
                    ]
                    .into_iter()
                    .chain(settings.iter().map(|s| s.spec.key))
                    .collect();
                    bail!("{id} has no setting `{key}`; it has {}", keys.join(", "));
                };
                install
                    .deployer
                    .insert(key.clone(), setting.spec.parse(&value)?);
            }
            pw.set_game_install(&id, install)?;
            println!("set {key} for {id}");
        }
        GameCommand::Unset { id, key } => {
            let mut install = game_install(pw, &id)?;
            let root = key.strip_prefix("root.").and_then(|r| RootId::new(r).ok());
            if key == "link" {
                install.link = None;
            } else if key == "prefix" {
                if install.prefix.take().is_none() {
                    bail!("prefix isn't set for {id}");
                }
            } else if key == "launch" {
                if install.launch.take().is_none() {
                    bail!("launch isn't set for {id}");
                }
            } else if key == "exe" {
                if install.exe.take().is_none() {
                    bail!("exe isn't set for {id}");
                }
            } else if key == "runner" {
                if install.runner.take().is_none() {
                    bail!("runner isn't set for {id}");
                }
            } else if key == "dll_overrides" {
                if install.dll_overrides.take().is_none() {
                    bail!("dll_overrides isn't set for {id}");
                }
            } else if key == "play_only" {
                if !std::mem::take(&mut install.play_only) {
                    bail!("play_only isn't set for {id}");
                }
            } else if let Some(rest) = key.strip_prefix("runner.") {
                let (runner, setting) = runner_setting_key(rest)?;
                let set = install.runners.get_mut(runner);
                if set.and_then(|s| s.remove(setting)).is_none() {
                    bail!("{key} isn't set for {id}");
                }
                if install.runners[runner].is_empty() {
                    install.runners.remove(runner);
                }
            } else if let Some(root) = root {
                if install.roots.remove(&root).is_none() {
                    bail!("{key} isn't set for {id}");
                }
            } else if install.deployer.remove(&key).is_none() {
                bail!("{key} isn't set for {id}");
            }
            pw.set_game_install(&id, install)?;
            println!("{key} is back to {id}'s default");
        }
    }
    Ok(())
}

/// The runner and setting in what follows `runner.` in a setting's key.
fn runner_setting_key(key: &str) -> Result<(&str, &str)> {
    key.split_once('.').with_context(|| {
        format!("`runner.{key}` isn't a setting; expected `runner.<runner>.<setting>`")
    })
}

fn print_picked_runner(choices: &launch::RunnerChoices) {
    let name = |id: &str| {
        choices
            .runners
            .iter()
            .find(|r| r.id == id)
            .map_or_else(|| id.to_owned(), |r| r.name.clone())
    };
    match (&choices.picked, &choices.automatic) {
        (Some(picked), _) => println!("runner = {}", toml::Value::from(picked.as_str())),
        (None, Some(id)) => println!(
            "runner = {} (automatic: {})",
            toml::Value::from(id.as_str()),
            name(id)
        ),
        (None, None) => println!("runner = (automatic, but nothing can run it right now)"),
    }
}

/// A yes-or-no setting's value.
fn parse_bool(value: &str) -> Result<bool> {
    match value.to_ascii_lowercase().as_str() {
        "true" | "yes" | "on" | "1" => Ok(true),
        "false" | "no" | "off" | "0" => Ok(false),
        _ => bail!("`{value}` isn't true or false"),
    }
}
