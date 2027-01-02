use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Result;
use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use patchwork_core::Patchwork;
use patchwork_core::event::{Event, Progress, Reporter, Stage};
use patchwork_core::paths::Paths;

mod account;
mod common;
mod config;
mod daemon;
mod data;
mod deploy;
mod deps;
mod extension;
mod folder;
mod game;
mod help;
mod launch;
mod mods;
mod options;
mod profile;
mod selfupdate;
mod set;
mod sync;

use crate::account::AccountCommand;
use crate::common::MoveTo;
use crate::config::ConfigCommand;
use crate::daemon::DaemonCommand;
use crate::data::DataCommand;
use crate::deploy::{OrderCommand, print_op};
use crate::game::GameCommand;
use crate::profile::ProfileCommand;
use crate::selfupdate::self_update;
use crate::sync::SyncCommand;

#[derive(Parser)]
#[command(
    name = "patchwork",
    version,
    about = "A mod manager for many games, with profiles you can share and sync",
    styles = help::STYLES,
    after_long_help = help::examples(&[
        ("Find where your games are installed", "patchwork game detect --set"),
        ("Make a profile for a game, and switch to it", "patchwork profile new lethal-company/main"),
        ("Find a mod, and add it", "patchwork search more company"),
        ("", "patchwork add thunderstore:notnotnotswipez-MoreCompany"),
        ("Put the profile's mods in the game, and start it", "patchwork deploy"),
        ("", "patchwork launch"),
        ("More about any command", "patchwork help add"),
    ]),
)]
pub(crate) struct Cli {
    /// The profile to act on, as <game>/<name>, rather than the current one
    /// (see `profile use`).
    #[arg(
        short,
        long,
        global = true,
        value_name = "GAME/NAME",
        help_heading = "Global options"
    )]
    profile: Option<String>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Find games, say where they're installed, and change their settings.
    #[command(subcommand, after_help = help::examples(&[
        ("Find installed games, and set up the ones found", "patchwork game detect --set"),
        ("Say where a game is yourself", "patchwork game set-path skyrim-se ~/Games/Skyrim"),
        ("See a game's settings", "patchwork game settings skyrim-se"),
    ]))]
    Game(GameCommand),
    /// Make, switch between, copy, import and export profiles.
    ///
    /// A profile is a list of mods for one game, named `<game>/<name>`. The
    /// one you're using (see `profile use`) is what other commands act on,
    /// unless they're given `--profile`.
    #[command(subcommand, after_help = help::examples(&[
        ("Make a profile, and switch to it", "patchwork profile new lethal-company/main"),
        ("A Minecraft profile for a version and loader", "patchwork profile new minecraft/survival --env version=1.21.1 --env loader=fabric"),
        ("Switch to another profile", "patchwork profile use \"lethal-company/with friends\""),
        ("Import an r2modman profile", "patchwork profile import ~/Downloads/friends.r2z"),
    ]))]
    Profile(ProfileCommand),
    /// Settings for mod sources, such as API keys.
    ///
    /// Some sources need an API key before they can be searched or
    /// downloaded from, like Nexus Mods and CurseForge.
    #[command(subcommand, after_help = help::examples(&[
        ("See every source's settings", "patchwork config list"),
        ("Set Nexus Mods' API key (you're asked for it)", "patchwork config set nexus.api_key"),
        ("Check that it works", "patchwork config check nexus"),
    ]))]
    Config(ConfigCommand),
    /// Sign in to the accounts games need, like Minecraft's.
    ///
    /// For games patchwork starts itself. With no command, lists your
    /// accounts.
    #[command(after_help = help::examples(&[
        ("Sign in with a Microsoft account", "patchwork account add microsoft"),
        ("Play offline under a name", "patchwork account add minecraft.offline --name Steve"),
    ]))]
    Account {
        #[command(subcommand)]
        command: Option<AccountCommand>,
    },
    /// Install extensions that add to what patchwork can do, such as
    /// support for more games, without a new build of patchwork.
    ///
    /// With no command, lists the installed ones and those the registry
    /// offers. They're WebAssembly components, which can only fetch from
    /// the sites you allow when you install them.
    #[command(after_help = help::examples(&[
        ("See what's installed and what can be", "patchwork extension"),
        ("Install one the registry lists", "patchwork extension install celeste"),
        ("Install one from a file", "patchwork extension install ~/Downloads/my-game.wasm"),
        ("Update them", "patchwork extension update"),
    ]))]
    Extension {
        #[command(subcommand)]
        command: Option<extension::ExtensionCommand>,
    },
    /// Add a mod to the profile.
    ///
    /// Give the mod as `source:id` (`patchwork search` shows each mod's), a
    /// link to its page or to a download, or a local file. If it has
    /// several files to pick from, like a GitHub release, you're asked
    /// which.
    #[command(after_help = help::examples(&[
        ("By its id, as `patchwork search` shows it", "patchwork add thunderstore:notnotnotswipez-MoreCompany"),
        ("From a link to its page", "patchwork add https://modrinth.com/mod/sodium"),
        ("A library a mod's files need (`patchwork status` says)", "patchwork add --needed irons_lib"),
        ("From a GitHub repo (asks which of its release's files)", "patchwork add https://github.com/owner/repo"),
        ("From a file you downloaded", "patchwork add ~/Downloads/SomeMod.zip"),
    ]))]
    Add(mods::Add),
    /// Search for mods for the profile's game.
    ///
    /// With no text, lists the most popular mods (or the newest, and so on,
    /// with `--sort`). Each result shows the `source:id` to give `patchwork
    /// add`.
    #[command(after_help = help::examples(&[
        ("Search by name", "patchwork search more company"),
        ("The newest mods on one source", "patchwork search --source thunderstore --sort newest"),
        ("Only one kind of mod", "patchwork search --kind shader"),
        ("List a source's categories and sorts", "patchwork search --source modrinth --list-categories"),
    ]))]
    Search(mods::Search),
    /// Remove a mod from the profile.
    ///
    /// Removing a dependency (see `patchwork deps`) means every mod that
    /// needs it goes without it.
    Remove {
        /// The mod or dependency, by name.
        name: String,
    },
    /// Turn a mod on, or a dependency that was turned off.
    Enable {
        /// The mod or dependency, by name.
        name: String,
    },
    /// Turn a mod off without removing it.
    ///
    /// A dependency (see `patchwork deps`) can be turned off too: it stays
    /// locked, but isn't deployed.
    Disable {
        /// The mod or dependency, by name.
        name: String,
    },
    /// Keep a mod at one version, so updates leave it alone.
    ///
    /// `patchwork versions` lists the versions there are. A dependency (see
    /// `patchwork deps`) can be pinned too: every mod that needs it gets
    /// that version.
    Pin {
        /// The mod or dependency, by name.
        name: String,
        /// The version, as `patchwork versions` lists it.
        version: String,
    },
    /// Let a pinned mod or dependency update again.
    Unpin {
        /// The mod or dependency, by name.
        name: String,
    },
    /// Get a notification when a mod has a new version.
    ///
    /// With no mod, lists the ones you follow. Notifications come from the
    /// daemon's update check (see `patchwork daemon`).
    Follow {
        /// The mod, by name.
        name: Option<String>,
    },
    /// Stop getting notifications for a mod's new versions.
    Unfollow {
        /// The mod, by name.
        name: String,
    },
    /// List the versions a mod can be pinned to.
    ///
    /// Newest first, marking the one it gets when it isn't pinned, and each
    /// beta or alpha.
    Versions {
        /// The mod or dependency, by name.
        name: String,
    },
    /// Show or set whether mods update to betas or alphas.
    ///
    /// A channel is the least stable kind of version mods move to on their
    /// own: `release` (the default), `beta` or `alpha`. This sets the
    /// profile's, or with `--mod`, one mod's.
    #[command(after_help = help::examples(&[
        ("Let the profile's mods update to betas", "patchwork channel beta"),
        ("Let one mod update to alphas", "patchwork channel alpha --mod Sodium"),
        ("Have it follow the profile's channel again", "patchwork channel --mod Sodium --reset"),
    ]))]
    Channel(mods::ChannelArgs),
    /// Show or set which versions of the game a mod works with.
    ///
    /// Setting them replaces what the mod's source says.
    #[command(after_help = help::examples(&[
        ("Say a mod works with 1.5.97, or 1.6.640 and newer", "patchwork supports EngineFixes 1.5.97 \">=1.6.640\""),
        ("Go back to what its source says", "patchwork supports EngineFixes --reset"),
    ]))]
    Supports(deps::Supports),
    /// Show or set what kind of mod one is, which decides where it goes.
    ///
    /// Setting it replaces what the mod's source says.
    #[command(after_help = help::examples(&[
        ("See the kinds the game has", "patchwork kind Faithful"),
        ("Treat a mod as a resource pack", "patchwork kind Faithful resourcepack"),
    ]))]
    Kind(deps::Kind),
    /// Show or pick what the profile runs on, like its game version or loader.
    ///
    /// Each game has its own axes: Minecraft's are `version` and `loader`,
    /// for example. Picking a value relocks every mod to suit it, so try
    /// `--dry-run` first to see what would change.
    #[command(after_help = help::examples(&[
        ("Show what the profile runs on", "patchwork env"),
        ("See the loaders, and how many of the profile's mods are ready for each", "patchwork env loader --list"),
        ("See what switching would do, then switch", "patchwork env version 1.21.4 --dry-run"),
        ("", "patchwork env version 1.21.4"),
        ("Switch, using Embeddium in place of Sodium", "patchwork env loader neoforge --replace Sodium=modrinth:embeddium"),
    ]))]
    Env(options::Env),
    /// Show or pick whether the profile is deployed to a folder of its own.
    ///
    /// A profile deployed to an instance gets a folder of its own, rather
    /// than going in the game's folder. Only for games that have instances
    /// (Minecraft, say), and only on this computer.
    Instance {
        /// `on` or `off`.
        #[arg(
            value_name = "on|off",
            value_parser = clap::builder::BoolishValueParser::new(),
            hide_possible_values = true
        )]
        value: Option<bool>,
        /// Go back to the game's default.
        #[arg(long, conflicts_with = "value")]
        reset: bool,
    },
    /// Show, copy in again or forget the profile's starting files.
    ///
    /// Starting files are what a modpack brings besides its mods, like its
    /// settings. They're copied into a new instance wherever it doesn't
    /// have the file already.
    StartingFiles {
        /// What to do with them; without it, they're listed.
        #[arg(value_enum)]
        action: Option<options::StartingFilesAction>,
    },
    /// Show or change what starts the profile, like Java's memory.
    ///
    /// These are the profile's own settings for what starts it in its
    /// instance, on this computer only. What isn't set here is the game's
    /// (see `patchwork game runners`).
    #[command(after_help = help::examples(&[
        ("Give Minecraft 6 GB", "patchwork runner memory 6G"),
        ("Go back to the game's setting", "patchwork runner memory --reset"),
    ]))]
    Runner {
        /// The setting; without it, they're all listed.
        key: Option<String>,
        /// What to set it to; without it, it's shown.
        value: Option<String>,
        /// Go back to the game's setting.
        #[arg(long, requires = "key", conflicts_with = "value")]
        reset: bool,
    },
    /// Show or pick a mod's options, like its FOMOD installer's.
    ///
    /// Until some are picked, a mod gets the defaults, like the options its
    /// installer recommends.
    #[command(alias = "installer", after_help = help::examples(&[
        ("See the choices, and what's picked", "patchwork options \"Some Mod\""),
        ("Pick an option in a group", "patchwork options \"Some Mod\" --pick \"Textures=2K\""),
        ("Go back to the defaults", "patchwork options \"Some Mod\" --reset"),
    ]))]
    Options(options::Options),
    /// Show or change settings in mods' config files.
    ///
    /// Config files are the ones mods and their loaders make, like the one
    /// BepInEx makes for each mod. Without a file, lists the config files
    /// there are.
    ///
    /// The profile keeps only the settings you change, and deploying
    /// applies them. Settings changed in game are kept too. On a synced
    /// profile, settings can be kept in sync for everyone, and sent to
    /// people as a code or over sync.
    #[command(after_help = help::examples(&[
        ("List the config files, or just one mod's", "patchwork settings"),
        ("", "patchwork settings --mod MoreCompany"),
        ("Show a file's settings, then change one", "patchwork settings MoreCompany.cfg"),
        ("", "patchwork settings MoreCompany.cfg --set General/MaxPlayers=16"),
        ("Send a file's settings to someone as a code", "patchwork settings MoreCompany.cfg --send"),
        ("Take settings someone sent you", "patchwork settings --take <code>"),
    ]))]
    Settings(options::Settings),
    /// Show a mod's changelog, newest first.
    Changelog {
        /// The mod, by name.
        name: String,
        /// Only show what's changed since the version it's locked at.
        #[arg(long)]
        new: bool,
    },
    /// List the profile's mods, in load order.
    ///
    /// Mods are listed in the order they're in, which is the load order
    /// apart from mods given a priority (`--load-order` applies those too).
    List {
        /// Only list mods matching this, best match first. Mods are found by
        /// name, and by author and description once their details have been
        /// fetched (by sorting by tags, say). Close misspellings still match.
        query: Vec<String>,
        /// List them in the order they load in, with priorities applied:
        /// later mods win when two provide the same file.
        #[arg(long, conflicts_with = "query")]
        load_order: bool,
    },
    /// Group mods into folders, to turn them on or off together.
    ///
    /// A folder can be shared between a game's profiles (`folder use`). In
    /// a synced profile, mods can be kept to yourself (`folder personal`),
    /// and a folder can be made optional, so each person turns it on for
    /// themselves (`folder optional`).
    #[command(subcommand, after_help = help::examples(&[
        ("Make a folder with two mods in it", "patchwork folder add \"Quality of life\" ShipLoot LateCompany"),
        ("Turn every mod in it off", "patchwork folder off \"Quality of life\""),
        ("Use another profile's folder in this one too", "patchwork folder others"),
        ("", "patchwork folder use \"Quality of life\""),
    ]))]
    Folder(folder::FolderCommand),
    /// Manage the sets behind folders that several profiles share.
    ///
    /// `patchwork folder use` makes a set when it adds another profile's
    /// folder to this one. Each profile that includes the set shows it as a
    /// linked folder, and it goes once only one profile has it.
    #[command(subcommand)]
    Set(set::SetCommand),
    /// Move a mod in the load order.
    ///
    /// When two mods provide the same file, the later one wins. This order
    /// counts among mods with the same priority (see `patchwork priority`),
    /// and a mod's dependencies always load before it. A mod in a folder
    /// stays with the rest of the folder; `folder put` takes it out.
    #[command(after_help = help::examples(&[
        ("Move a mod to the bottom, so it wins over the rest", "patchwork move \"Better Textures\" --bottom"),
        ("Put one mod after another", "patchwork move ModB --after ModA"),
        ("Move it to third place, as `patchwork list` counts", "patchwork move ModB --to 3"),
    ]))]
    Move {
        /// The mod, by name.
        name: String,
        #[command(flatten)]
        to: MoveTo,
    },
    /// Show or set a mod's priority, which wins over its place in the list.
    ///
    /// Priorities start at 0. Mods with a higher priority load later, so
    /// they win when two provide the same file, wherever they are in the
    /// list; mods with the same priority go by their place in it. Setting a
    /// priority doesn't move the mod in the list.
    #[command(after_help = help::examples(&[
        ("Have a mod win over every mod below priority 10", "patchwork priority \"Better Textures\" 10"),
    ]))]
    Priority {
        /// The mod, by name.
        name: String,
        /// The new priority; can be negative.
        #[arg(allow_negative_numbers = true)]
        priority: Option<i32>,
    },
    /// Show or change a mod's name, picture, description and other details.
    ///
    /// Changes replace what the mod's source says: its name, picture,
    /// description, author, page, tags and notes. With no options, lists
    /// each, with its source's value and any change.
    #[command(after_help = help::examples(&[
        ("Rename a mod in this profile", "patchwork edit SomeMod --set name=\"Better Name\""),
        ("Give it tags", "patchwork edit SomeMod --set tags=ui,library"),
        ("Go back to its source's name", "patchwork edit SomeMod --reset name"),
    ]))]
    Edit {
        /// The mod, by name.
        name: String,
        /// Change a field, like `--set name="Better Name"`. Tags are
        /// separated by commas.
        #[arg(long, value_name = "FIELD=VALUE")]
        set: Vec<String>,
        /// Go back to what the mod's source says for a field.
        #[arg(long, value_name = "FIELD")]
        reset: Vec<String>,
    },
    /// List the dependencies the profile's mods brought in.
    ///
    /// Shows which mods need each one. Only locked mods count (see
    /// `patchwork lock`).
    #[command(alias = "dependencies")]
    Deps {
        /// List the profile's own mods too, with what needs them.
        #[arg(long)]
        all: bool,
    },
    /// List dependencies that weren't installed, being optional or unclear.
    ///
    /// These are what a mod lists that patchwork didn't install with it:
    /// its source says they're optional, or doesn't say whether they're
    /// needed (Nexus Mods' requirements, say). Shows whether the profile
    /// has each. Add the ones you want, and `patchwork ignore` the rest.
    #[command(name = "soft-deps", after_help = help::examples(&[
        ("What mods list that the profile doesn't have", "patchwork soft-deps --missing"),
    ]))]
    SoftDeps {
        /// The mod; without one, every mod that lists any.
        name: Option<String>,
        /// Only the ones the profile doesn't have and that aren't ignored.
        #[arg(long)]
        missing: bool,
    },
    /// Stop pointing out one of a mod's soft dependencies.
    ///
    /// For one you've got some other way, or don't want (see `patchwork
    /// soft-deps`).
    #[command(after_help = help::examples(&[
        ("Stop pointing out SKSE for SkyUI", "patchwork ignore SkyUI \"Skyrim Script Extender (SKSE64)\""),
        ("Point it out again", "patchwork ignore SkyUI nexus:30379 --undo"),
    ]))]
    Ignore(deps::Ignore),
    /// Stop warning that a dependency's version isn't the one a mod asks for.
    ///
    /// For when the mod works with the locked version anyway: a mod's page
    /// can pin a dependency to whatever was out when it was uploaded.
    ///
    /// Only the requirement as it is now is accepted: if the mod comes to
    /// need something else, you're told again.
    Accept(deps::Accept),
    /// List mods in the game's folders that patchwork didn't put there.
    ///
    /// These were copied in by hand, or left by another mod manager, and
    /// the game loads them along with the profile's mods. Deploying stops
    /// while there are any, until they're set aside (`--set-aside`) or kept
    /// (`--keep`).
    Strays(deploy::Strays),
    /// Lock a mod without a dependency it lists by mistake.
    ///
    /// For a dependency the mod's source says it needs but it doesn't: a
    /// NeoForge build listing Fabric API, say. The dependency is left out,
    /// and shown with the mod's soft dependencies. Lock the profile again
    /// afterwards.
    #[command(after_help = help::examples(&[
        ("Leave Fabric API out of a NeoForge mod", "patchwork without \"Some Mod\" modrinth:fabric-api"),
        ("", "patchwork lock"),
    ]))]
    Without(deps::Without),
    /// Stop saying a mod's files need a mod the game has some other way.
    ///
    /// For when `patchwork status` says a mod's own files need a mod that
    /// isn't in the profile (to be added with `patchwork add --needed`),
    /// but the game works without it: the game or its mod loader comes
    /// with it, say, or another mod provides it. It isn't pointed out for
    /// those mods again. Without an id, lists what you've said.
    #[command(name = "not-needed", after_help = help::examples(&[
        ("Stop pointing out a library the loader comes with", "patchwork not-needed mixinsquared"),
        ("Only for one of the mods", "patchwork not-needed mixinsquared --mod \"Some Mod\""),
        ("Point it out again", "patchwork not-needed mixinsquared --undo"),
        ("List what you've said isn't needed", "patchwork not-needed"),
    ]))]
    NotNeeded(deps::NotNeeded),
    /// Have a mod stand in for a dependency, like a fork of it.
    ///
    /// Mods that need the dependency get this mod instead, and the
    /// dependency isn't downloaded. With no dependency given, shows what
    /// the mod stands in for.
    #[command(after_help = help::examples(&[
        ("Add a fork, and use it in place of the original", "patchwork add thunderstore:SomeoneElse-R2API_Core"),
        ("", "patchwork replace SomeoneElse-R2API_Core RiskofThunder-R2API_Core"),
        ("Go back to the original", "patchwork replace SomeoneElse-R2API_Core --undo"),
    ]))]
    Replace(deps::Replace),
    /// Order a game's own lists, like Skyrim's plugins.
    ///
    /// Some games load things in an order of their own, apart from the
    /// mods' order: Skyrim's plugins (.esp, .esm and .esl files), say.
    #[command(alias = "plugins")]
    Order {
        /// Which list, for games with more than one: its id, or the last
        /// part of it (`plugins` for `bethesda.plugins`).
        #[arg(long)]
        list: Option<String>,
        #[command(subcommand)]
        action: OrderCommand,
    },
    /// Run something an extension offers, like sorting plugins with LOOT.
    ///
    /// Without an id, lists what there is for the profile's game. Only
    /// locked mods count.
    Action {
        /// Which: its id, or the last part of it (`sort` for `loot.sort`).
        id: Option<String>,
        /// Show what it would change without saving it.
        #[arg(long)]
        dry_run: bool,
    },
    /// Show which mods provide the same files, and whose copy wins.
    ///
    /// The mod latest in the load order wins. Only locked mods count.
    Conflicts {
        /// List this mod's files that clash with other mods', rather than
        /// how many each mod has.
        name: Option<String>,
    },
    /// Sort the profile's mods by name, source, tags and more.
    ///
    /// Mods that tie keep their order. Give `--by` more than once to break
    /// ties with the next key.
    #[command(after_help = help::examples(&[
        ("Libraries first, then by name", "patchwork sort --by tags --tag library --by name"),
        ("See the order it would make, without saving it", "patchwork sort --by updated:desc --dry-run"),
    ]))]
    Sort(mods::Sort),
    /// Work out and download the exact file for every mod, or update them.
    ///
    /// Locking picks a version and file for each mod and its dependencies,
    /// saves them in the profile's lockfile, and downloads them. Deploying
    /// locks first, so this is mostly for updating: `--update` moves every
    /// mod that isn't pinned to its newest version.
    #[command(after_help = help::examples(&[
        ("Update every mod, then put the updates in the game", "patchwork lock --update"),
        ("", "patchwork deploy"),
        ("Update one mod", "patchwork lock --update-mod Sodium"),
    ]))]
    Lock {
        /// Move every mod that isn't pinned to its newest version.
        #[arg(long)]
        update: bool,
        /// Use the file this mod is downloaded as now, when it changed since
        /// it was locked, keeping its version. Takes a name or a
        /// `<source>:<id>` key, and can be given more than once.
        #[arg(long, value_name = "MOD")]
        accept: Vec<String>,
        /// Move just this mod to its newest version, like `--update` for one
        /// mod. Takes a name or a `<source>:<id>` key, and can be given more
        /// than once.
        #[arg(long, value_name = "MOD", conflicts_with = "update")]
        update_mod: Vec<String>,
    },
    /// Put the profile's enabled mods in the game.
    ///
    /// Locks the profile first if it needs it.
    Deploy {
        /// Show what would change without changing anything.
        #[arg(long)]
        dry_run: bool,
        /// Read every deployed file to check it hasn't changed, rather than
        /// just that it's there and the right size, and put back any that
        /// have.
        #[arg(long)]
        verify: bool,
        /// Put the profile's values back over synced settings changed in
        /// game, rather than being asked whether everyone has them (see
        /// `settings --share-in-game`).
        #[arg(long)]
        put_back: bool,
    },
    /// Keep what tools wrote into the game's folder, as a mod.
    ///
    /// For tools like DynDOLOD, Nemesis, Synthesis and BodySlide: keeps
    /// what they wrote into the game's folder since the profile was
    /// deployed, as a mod, then deploys again. Without a name, only lists
    /// what would be kept. `patchwork tool` runs a tool and does this too.
    Capture {
        /// The mod to keep the files in. It's added to the end of the
        /// profile, or added to if it was captured into before.
        name: Option<String>,
    },
    /// Run a tool like DynDOLOD or BodySlide, and keep what it writes as a mod.
    ///
    /// Deploys the profile first if it needs it. What the tool writes into
    /// the game's folder is kept as a mod, as `patchwork capture` does. A
    /// Windows tool runs in the game's Wine prefix.
    #[command(after_help = help::examples(&[
        ("Run BodySlide, keeping what it makes in \"BodySlide Output\"", "patchwork tool ~/Tools/BodySlide/BodySlide.exe"),
    ]))]
    Tool(deploy::Tool),
    /// List the profile's past deploys and what changed in each.
    History,
    /// Put the profile's mods back how they were at a past deploy.
    ///
    /// Puts back the mods and their versions, from `patchwork history`.
    /// Deploy afterwards to apply it.
    #[command(after_help = help::examples(&[
        ("Undo every change since the last deploy", "patchwork rollback"),
        ("Go back to deploy 3, as `patchwork history` numbers them", "patchwork rollback 3 --dry-run"),
        ("", "patchwork rollback 3"),
    ]))]
    Rollback {
        /// Which deploy. Defaults to the last one, undoing every change
        /// since.
        number: Option<u32>,
        /// Show what would change without changing anything.
        #[arg(long)]
        dry_run: bool,
        /// What to do with shared sets the profile included then that have
        /// changed since.
        #[arg(long, value_enum)]
        sets: Option<deploy::Sets>,
    },
    /// Start the profile's game.
    ///
    /// Deploys the profile first if it isn't deployed as it is now. For a
    /// profile with an instance of its own, the game is set up there first
    /// if it isn't (see `patchwork provision`).
    Launch(launch::Launch),
    /// Set the game itself up in the profile's instance.
    ///
    /// Installs the game as the profile picks with `env` (Minecraft and its
    /// mod loader, say), for games patchwork starts itself. Files that are
    /// already there aren't downloaded again.
    Provision,
    /// Take everything patchwork deployed back out of the game.
    ///
    /// From the game's folder, or the profile's instance if it has one.
    /// Game files that mods replaced are put back.
    Undeploy {
        /// The game to undeploy, by id; defaults to wherever the profile is
        /// deployed to.
        game: Option<String>,
        /// Show what would be removed without removing anything.
        #[arg(long)]
        dry_run: bool,
    },
    /// Stop the game, if it's running.
    ///
    /// Stops it where the profile's deployed to (its instance or the game's
    /// folder), or in a game's folder. It's closed straight away: anything
    /// it hasn't saved is lost.
    Stop {
        /// The game to stop, by id; defaults to wherever the profile is
        /// deployed to.
        game: Option<String>,
    },
    /// Use a file you downloaded yourself for a mod.
    ///
    /// For mods that have to be downloaded from their page in a browser.
    /// Locks the profile again afterwards.
    Provide {
        /// The mod, by its name in the profile or as `source:id`.
        name: String,
        /// The file you downloaded.
        file: PathBuf,
    },
    /// Download what a link from your browser is for, like Nexus's nxm:// links.
    ///
    /// Such as the links Nexus Mods' "Mod Manager Download" button hands
    /// out.
    Link {
        /// The link, like `nxm://...`.
        link: String,
    },
    /// Show the current profile, what's deployed, and whether the game's running.
    Status,
    /// Sync profiles with your other computers, or share them with friends.
    ///
    /// On its own, syncs every synced profile once with whoever's online.
    /// Changes from elsewhere are downloaded, but never deployed without
    /// you.
    #[command(after_help = help::examples(&[
        ("Share the profile with friends, who can all change it", "patchwork sync share"),
        ("Join with the ticket a friend sent", "patchwork sync join <ticket>"),
        ("Let others follow the profile, without changing it", "patchwork sync share --read-only"),
        ("Keep every profile the same on all your computers", "patchwork sync link"),
    ]))]
    Sync {
        #[command(subcommand)]
        command: Option<SyncCommand>,
    },
    /// Do things in the background: sync, update checks and redeploys.
    ///
    /// The daemon does these while neither the app nor the CLI is running.
    /// `patchwork daemon tasks` lists what it does.
    #[command(subcommand, after_help = help::examples(&[
        ("Start the daemon now, and whenever you log in", "patchwork daemon install"),
        ("See what it's doing", "patchwork daemon status"),
        ("Check for mod updates every 6 hours", "patchwork daemon every updates 6h"),
    ]))]
    Daemon(DaemonCommand),
    /// Show where patchwork keeps its files, move them, or clean up.
    #[command(after_help = help::examples(&[
        ("Move everything to a bigger drive", "patchwork data move /mnt/games/patchwork"),
        ("See how much old mod files take, then remove them", "patchwork data clean --dry-run"),
        ("", "patchwork data clean"),
    ]))]
    Data {
        #[command(subcommand)]
        command: Option<DataCommand>,
    },
    /// Update patchwork to the newest release.
    SelfUpdate {
        /// Only say whether there's a newer release.
        #[arg(long)]
        check: bool,
    },
}

struct Printer;

impl Reporter for Printer {
    fn report(&self, event: Event) {
        match event {
            Event::Resolving { name } => eprintln!("  resolving {name}"),
            Event::Fetching { name } => eprintln!("   fetching {name}"),
            Event::Downloading { .. } | Event::Downloaded { .. } => {}
            Event::Building { step } => eprintln!("   building {step}"),
            Event::Progress(p) => print_stage_start(&p),
            Event::Applying(op) => print_op(&op),
            Event::Warning(warning) => eprintln!("warning: {warning}"),
            Event::MaybeNeeded { name, missing, .. } => {
                eprintln!("note: {}", maybe_needed(&name, &missing))
            }
        }
    }
}

/// Says how much a stage that downloads has to download, as it starts.
fn print_stage_start(p: &Progress) {
    if p.done > 0 || p.bytes > 0 {
        return;
    }
    let what = match p.stage {
        Stage::Downloading => "mod files",
        Stage::GameFiles => "game files",
        _ => return,
    };
    match p.total_bytes {
        Some(bytes) => eprintln!(
            "downloading {} {what} ({:.1} MB)",
            p.total,
            bytes as f64 / 1e6
        ),
        None => eprintln!("downloading {} {what}", p.total),
    }
}

/// Says that `name` lists `missing` without saying whether it needs them.
fn maybe_needed(name: &str, missing: &[String]) -> String {
    let what = missing
        .iter()
        .map(|n| format!("`{n}`"))
        .collect::<Vec<_>>()
        .join(", ");
    let them = if missing.len() == 1 { "it" } else { "them" };
    format!(
        "{name} lists {what} as a requirement, but its source doesn't say whether \
         that's required or optional, so patchwork didn't install {them} \
         (see `patchwork soft-deps {name}`, or `patchwork ignore` {them})"
    )
}

/// mimalloc rather than the system's allocator: glibc's held on to
/// gigabytes that threads converting Hitman entities had freed, enough to run
/// out of memory.
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() -> ExitCode {
    // first, as a helper process does nothing else
    if let Some(code) = patchwork_core::worker::serve(&patchwork_builtin::workers()) {
        return code;
    }
    cli_main()
}

#[tokio::main]
async fn cli_main() -> ExitCode {
    let matches = help::grouped(Cli::command()).get_matches();
    let cli = Cli::from_arg_matches(&matches).unwrap_or_else(|e| e.exit());
    let profile = cli.profile.clone();
    match run(cli).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e:#}");
            match e.downcast_ref() {
                Some(patchwork_core::Error::NeedsDownload(pending)) => {
                    eprintln!(
                        "\nDownload each one from its page, then run `patchwork provide <mod> <file>`,\n\
                         or `patchwork link <link>` with the link a \"Mod Manager Download\" button gives you."
                    );
                    if pending.iter().any(|p| p.expect.is_some()) {
                        eprintln!(
                            "Those with a file name are found in your downloads folder once they're there:\n\
                             lock or deploy again after downloading them."
                        );
                    }
                }
                Some(patchwork_core::Error::UnrecognizedImport) => {
                    eprintln!("pass --format (see `patchwork profile formats`)")
                }
                Some(e) => {
                    let fixes = e.blocker().map(|b| b.fixes).unwrap_or_default();
                    let mut commands: Vec<_> = fixes
                        .iter()
                        .map(|fix| fix.command(profile.as_deref()))
                        .collect();
                    // fixes the window tells apart (undeploying, with or
                    // without deploying after) can be one command here
                    commands.dedup();
                    match commands.as_slice() {
                        [] => {}
                        [command] => eprintln!("to fix it, run `{command}`"),
                        _ => {
                            eprintln!("to fix it, run one of:");
                            for command in commands {
                                eprintln!("  {command}");
                            }
                        }
                    }
                }
                None => {}
            }
            ExitCode::FAILURE
        }
    }
}

/// Opens patchwork with every extension there is.
pub(crate) fn open(
    paths: Paths,
    reporter: impl Reporter + 'static,
) -> patchwork_core::Result<Patchwork> {
    patchwork_builtin::register(Patchwork::builder(paths))
        .reporter(reporter)
        .open()
}

async fn run(cli: Cli) -> Result<()> {
    // Doesn't need the registry or profiles, so don't let problems there get
    // in the way of fixing them with an update.
    if let Command::SelfUpdate { check } = cli.command {
        return self_update(check).await;
    }
    let paths = Paths::from_env()?;
    // a package manager may have moved this program since the daemon was
    // set up to start at login
    if let Ok(program) = patchwork_daemon::service::Program::current(&["daemon", "run"])
        && let Err(e) = patchwork_daemon::refresh(&paths, &program)
    {
        eprintln!("warning: couldn't update the daemon's login entry: {e:#}");
    }
    let command = match cli.command {
        Command::Daemon(command) => return daemon::run(paths, command).await,
        Command::Data { command } => return data::run(paths, command),
        command => command,
    };

    // the daemon has patchwork open while it runs, so it steps aside until
    // this is done
    let _paused = patchwork_daemon::pause(&paths)?;
    let pw = open(paths, Printer)?;
    for problem in &pw.registry().problems {
        eprintln!("warning: skipped registry entry: {problem}");
    }
    // games left with mods in after a play that's over, before anything
    // looks at or changes what's deployed
    if matches!(
        command,
        Command::Launch(_) | Command::Deploy { .. } | Command::Status
    ) {
        launch::after_plays(&pw);
    }

    match command {
        Command::Game(command) => game::run(&pw, command).await?,
        Command::Config(command) => config::run(&pw, command).await?,
        Command::Account { command } => account::run(&pw, command).await?,
        Command::Extension { command } => extension::run(&pw, command).await?,
        Command::Sync { command } => sync::run(&pw, command, &cli.profile).await?,
        Command::Profile(command) => profile::run(&pw, command, &cli.profile).await?,
        Command::Add(args) => mods::add(&pw, &cli.profile, args).await?,
        Command::Search(args) => mods::search(&pw, &cli.profile, args).await?,
        Command::Remove { name } => mods::remove(&pw, &cli.profile, name)?,
        Command::Enable { name } => mods::enable(&pw, &cli.profile, name)?,
        Command::Disable { name } => mods::disable(&pw, &cli.profile, name)?,
        Command::Pin { name, version } => mods::pin(&pw, &cli.profile, name, version).await?,
        Command::Unpin { name } => mods::unpin(&pw, &cli.profile, name).await?,
        Command::Follow { name } => mods::follow(&pw, &cli.profile, name, true)?,
        Command::Unfollow { name } => mods::follow(&pw, &cli.profile, Some(name), false)?,
        Command::Supports(args) => deps::supports(&pw, &cli.profile, args)?,
        Command::Kind(args) => deps::kind(&pw, &cli.profile, args)?,
        Command::Channel(args) => mods::channel(&pw, &cli.profile, args)?,
        Command::Env(args) => options::env(&pw, &cli.profile, args).await?,
        Command::Instance { value, reset } => options::instance(&pw, &cli.profile, value, reset)?,
        Command::StartingFiles { action } => options::starting_files(&pw, &cli.profile, action)?,
        Command::Runner { key, value, reset } => {
            options::runner(&pw, &cli.profile, key, value, reset)?
        }
        Command::Options(args) => options::options(&pw, &cli.profile, args)?,
        Command::Settings(args) => options::settings(&pw, &cli.profile, args).await?,
        Command::Versions { name } => mods::versions(&pw, &cli.profile, name).await?,
        Command::Changelog { name, new } => mods::changelog(&pw, &cli.profile, name, new).await?,
        Command::List { query, load_order } => mods::list(&pw, &cli.profile, query, load_order)?,
        Command::Folder(command) => folder::run(&pw, command, &cli.profile)?,
        Command::Set(command) => set::run(&pw, command, &cli.profile)?,
        Command::Move { name, to } => mods::move_mod(&pw, &cli.profile, name, to)?,
        Command::Deps { all } => deps::deps(&pw, &cli.profile, all)?,
        Command::SoftDeps { name, missing } => deps::soft_deps(&pw, &cli.profile, name, missing)?,
        Command::Ignore(args) => deps::ignore(&pw, &cli.profile, args)?,
        Command::Accept(args) => deps::accept(&pw, &cli.profile, args)?,
        Command::Strays(args) => deploy::strays(&pw, &cli.profile, args)?,
        Command::Without(args) => deps::without(&pw, &cli.profile, args)?,
        Command::NotNeeded(args) => deps::not_needed(&pw, &cli.profile, args)?,
        Command::Replace(args) => deps::replace(&pw, &cli.profile, args).await?,
        Command::Priority { name, priority } => mods::priority(&pw, &cli.profile, name, priority)?,
        Command::Edit { name, set, reset } => mods::edit(&pw, &cli.profile, name, set, reset)?,
        Command::Order { list, action } => deploy::order(&pw, &cli.profile, list, action)?,
        Command::Action { id, dry_run } => deploy::action(&pw, &cli.profile, id, dry_run).await?,
        Command::Conflicts { name } => deps::conflicts(&pw, &cli.profile, name)?,
        Command::Sort(args) => mods::sort(&pw, &cli.profile, args).await?,
        Command::Lock {
            update,
            accept,
            update_mod,
        } => deploy::lock(&pw, &cli.profile, update, accept, update_mod).await?,
        Command::Deploy {
            dry_run,
            verify,
            put_back,
        } => deploy::deploy(&pw, &cli.profile, dry_run, verify, put_back).await?,
        Command::Capture { name } => deploy::capture(&pw, &cli.profile, name).await?,
        Command::Tool(args) => deploy::tool(&pw, &cli.profile, args).await?,
        Command::History => deploy::history(&pw, &cli.profile)?,
        Command::Rollback {
            number,
            dry_run,
            sets,
        } => deploy::rollback(&pw, &cli.profile, number, dry_run, sets)?,
        Command::Launch(args) => launch::launch(&pw, &cli.profile, args).await?,
        Command::Provision => launch::provision(&pw, &cli.profile).await?,
        Command::Undeploy { game, dry_run } => deploy::undeploy(&pw, &cli.profile, game, dry_run)?,
        Command::Stop { game } => deploy::stop(&pw, &cli.profile, game)?,
        Command::Provide { name, file } => mods::provide(&pw, &cli.profile, name, file).await?,
        Command::Link { link } => mods::link(&pw, link).await?,
        Command::Status => deploy::status(&pw, &cli.profile)?,
        Command::SelfUpdate { .. } | Command::Daemon(_) | Command::Data { .. } => {
            unreachable!("handled before opening")
        }
    }
    Ok(())
}
