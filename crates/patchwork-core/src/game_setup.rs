//! Game setups: something a game needs installed into its own folder
//! before its mods work, that isn't a mod, such as Celeste's Everest, which
//! patches the game. An extension adds one for its game with
//! [`Registrar::game_setup`](crate::ext::Registrar::game_setup), and it's
//! configured by the game's `[ext.<extension>.<name>]` table like any other
//! hook.
//!
//! A [`GameSetup`] only looks at the game's folder and describes how to
//! install it. Patchwork does the rest: deploying is blocked while it's
//! missing, with [`Fix::SetUpGame`](crate::fix::Fix::SetUpGame) to
//! install it (see [`crate::Patchwork::set_up_game`]), and the profile
//! that's deployed there shows it as an issue, since the game updating can
//! undo it. Other profiles don't: until one's deployed it doesn't matter,
//! and a profile synced to a computer the game isn't modded on shouldn't
//! nag. Its [`GameSetup::page`], if it has one, is offered too, for getting
//! it there instead.
//!
//! A setup can let profiles pick its version with one of the game's `[env]`
//! axes (see [`GameSetup::version_axis`]). The game's folder is shared, so
//! a profile that picks a version other than the one installed is blocked
//! the same way, with a fix that installs the one it picks in its place.
//! One that doesn't pick takes whatever's installed.
//!
//! Installing changes the game's own files, which deploying doesn't keep
//! track of, so undeploying leaves it there. That's why it's done as a
//! step of its own, before deploying, and never in the middle of one.

use std::path::Path;

use async_trait::async_trait;
use serde::Serialize;

use crate::Result;
use crate::deploy::Os;
use crate::game::GameDef;
use crate::provision::EnvValue;
use crate::relpath::RelPath;

/// What a [`GameSetup`] gets to work with.
pub struct GameSetupContext<'a> {
    pub game: &'a GameDef,
    /// The hook's `[ext.<extension>.<name>]` table, or an empty one.
    pub config: &'a toml::Table,
    /// The game's folder.
    pub path: &'a Path,
    /// What patchwork, and what it runs, runs on.
    pub os: Os,
    /// Whether the game is the Windows build, run with Wine or Proton on
    /// another system, so a program for `os` may not suit it.
    pub wine: bool,
}

/// Something a game needs installed into its folder, registered with
/// [`Registrar::game_setup`](crate::ext::Registrar::game_setup).
#[async_trait]
pub trait GameSetup: Send + Sync {
    /// What it installs, like "Everest": a name, so not translated.
    fn name(&self) -> String;

    /// Whether it's installed in `ctx.path` now. Only looks, and is called
    /// before every deploy and whenever a profile's issues are listed, so
    /// it should be quick (keep what it reads, if it reads much).
    fn status(&self, ctx: &GameSetupContext<'_>) -> Result<Installed>;

    /// How to install `version` (as a profile picked it for
    /// [`GameSetup::version_axis`]), or its newest version if that's
    /// `None`, in place of whatever's there. It may ask the internet, but
    /// changes nothing itself.
    async fn plan(&self, ctx: &GameSetupContext<'_>, version: Option<&str>) -> Result<Install>;

    /// The game's `[env]` axis that picks which version a profile uses, if
    /// it can install versions other than its newest. It's only used if the
    /// game has that axis.
    fn version_axis(&self) -> Option<&'static str> {
        None
    }

    /// The versions it can install, newest first, for frontends to suggest
    /// for [`GameSetup::version_axis`]. It may ask the internet.
    async fn versions(&self, ctx: &GameSetupContext<'_>) -> Result<Vec<EnvValue>> {
        let _ = ctx;
        Ok(Vec::new())
    }

    /// Whether `installed` (from [`GameSetup::status`]) is the version a
    /// profile picked as `picked`, which may be spelled another way.
    fn is_version(&self, installed: &str, picked: &str) -> bool {
        installed == picked
    }

    /// Its website, where the user can get it themselves, offered beside
    /// installing it (see [`Fix::OpenPage`](crate::fix::Fix::OpenPage)).
    fn page(&self) -> Option<String> {
        None
    }
}

/// What [`GameSetup::status`] found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Installed {
    Missing,
    /// It's there, at `version` if that could be told.
    Present {
        version: Option<String>,
    },
}

/// How to install a [`GameSetup`], from [`GameSetup::plan`]. It's done in
/// this order: `remove`, then the download is unpacked over the game's
/// folder, then `run`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Install {
    /// What's being installed, for progress and to say what was.
    pub version: String,
    /// A zip to download.
    pub url: String,
    /// How big it is, if it's known, to check the download.
    pub size: Option<u64>,
    /// Only the zip's files under this folder (`main/`, say) are unpacked,
    /// without it. Empty for all of them.
    pub prefix: String,
    /// Files or folders in the game's folder to take out first, such as an
    /// old installer's backup of the game that an update made stale.
    pub remove: Vec<RelPath>,
    /// A program to run once it's unpacked, such as an installer that
    /// came in the zip.
    pub run: Option<Run>,
}

/// A program [`Install::run`] runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    /// In the game's folder. It's made executable, and run there.
    pub program: RelPath,
    pub args: Vec<String>,
    /// A file in the game's folder it writes what it did to, which a
    /// failure points to.
    pub log: Option<RelPath>,
}
