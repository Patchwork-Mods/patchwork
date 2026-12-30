//! Exporting and importing profiles.
//!
//! Each way of sharing a profile (a patchwork zip, a list of URLs, an
//! r2modman code, ...) is a [`ProfileFormat`]. Formats convert between bytes
//! and a [`SharedProfile`]; the host takes care of locking the profile before
//! an export and of turning a `SharedProfile` into a real profile on import.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use uuid::Uuid;

use crate::config::Edits;
use crate::deploy::Dest;
use crate::environment::GameEnv;
use crate::event::{Event, Reporter};
use crate::ext::ExtTables;
use crate::game::GameDef;
use crate::hash::ContentHash;
use crate::links::Links;
use crate::lock::Lockfile;
use crate::profile::{Folder, ProfileMod};
use crate::settings::Settings;
use crate::source::{ArtifactFormat, Source, SourceContext};
use crate::versions::Channel;
use crate::{Error, Result, tr};

/// A profile on its way to or from another machine. Formats fill in as much
/// as they can carry; most can't carry everything.
#[derive(Debug, Clone, Default)]
pub struct SharedProfile {
    pub game: Option<String>,
    pub name: Option<String>,
    /// The profile's id, so a re-import can be matched up with the original.
    pub id: Option<Uuid>,
    pub mods: Vec<ProfileMod>,
    /// The profile's [`Profile::hidden_tags`](crate::profile::Profile::hidden_tags),
    /// or `None` if the format can't carry them, in which case an import
    /// leaves the existing profile's alone.
    pub hidden_tags: Option<Vec<String>>,
    /// The profile's [`Profile::shown_tags`](crate::profile::Profile::shown_tags),
    /// or `None` like `hidden_tags`.
    pub shown_tags: Option<Vec<String>>,
    /// The profile's [`Profile::ext`](crate::profile::Profile::ext), or
    /// `None` like `hidden_tags`. What extensions keep for each mod is in
    /// `mods` whatever the format.
    pub ext: Option<ExtTables>,
    /// What the profile picks for the game's `[env]` axes (see
    /// [`Profile::env`](crate::profile::Profile::env)), or `None` like
    /// `hidden_tags`.
    pub env: Option<BTreeMap<String, String>>,
    /// The profile's [`Profile::channel`](crate::profile::Profile::channel),
    /// or `None` like `hidden_tags`.
    pub channel: Option<Channel>,
    /// The profile's [`Profile::config`](crate::profile::Profile::config),
    /// or `None` like `hidden_tags`.
    pub config: Option<BTreeMap<Dest, Edits>>,
    /// The profile's [`Profile::folders`](crate::profile::Profile::folders),
    /// or `None` like `hidden_tags`. Formats that can't carry them leave
    /// mods' `folder`s out too.
    pub folders: Option<Vec<Folder>>,
    /// Only present on export when the format asks for it with
    /// [`ProfileFormat::needs_lock`].
    pub lock: Option<Lockfile>,
    /// Artifacts that can't be fetched again elsewhere (local mods), keyed by
    /// the hash they're locked at.
    pub bundled: BTreeMap<ContentHash, Bundled>,
    /// The profile's starting files (see [`crate::starting`]), as a
    /// folder, if it has any and the format can carry them. On import,
    /// `None` leaves the existing profile's alone.
    pub starting_files: Option<Bundled>,
    /// Every file deploying the profile places, in order (a later one at
    /// the same place wins). Only present on export when the format asks
    /// for it with [`ProfileFormat::needs_instance`].
    pub placed: Vec<Placed>,
    /// What the game is set up with for the `[env]` axes `env` leaves
    /// unpicked, as its provisioner would pick (the newest stable mod
    /// loader, say). Filled like `placed`; axes it can't say are left out.
    pub env_defaults: BTreeMap<String, String>,
}

/// A file deploying a profile places, for formats that have to say what
/// ends up in the game's folder; see [`SharedProfile::placed`].
#[derive(Debug, Clone)]
pub struct Placed {
    /// Where it goes.
    pub dst: Dest,
    /// The file, in the store.
    pub src: PathBuf,
    /// The locked mod it's from, by the hash it's locked at.
    pub hash: ContentHash,
}

/// An artifact that travels with a profile.
#[derive(Debug, Clone)]
pub struct Bundled {
    /// The file or directory. On export this is in the store; on import it's
    /// wherever the format unpacked it to under [`FormatContext::scratch`].
    pub path: PathBuf,
    /// The artifact's original file name, which the store doesn't keep.
    pub name: String,
    /// How it's kept in the store, if not as its path says (where a zip is
    /// unpacked): a shader pack's zip is kept whole, say, so it's deployed
    /// under the name the pack's settings know it by.
    pub format: Option<ArtifactFormat>,
}

/// [`Bundled::name`] for a profile's starting files.
pub const STARTING_FILES: &str = "starting files";

pub struct FormatContext<'a> {
    /// The profile's game on export. On import, the game the user asked for,
    /// or the only one the format supports.
    pub game: Option<&'a GameDef>,
    pub sources: &'a BTreeMap<String, Arc<dyn Source>>,
    /// The user's settings for `sources`.
    pub settings: Arc<Settings>,
    /// The file hosts patchwork knows, for `sources`.
    pub links: Links,
    pub reporter: &'a dyn Reporter,
    /// An empty directory for unpacking bundled artifacts into on import.
    pub scratch: &'a Path,
    /// On import, what the profile's been asked to run on (the Minecraft
    /// version and mod loader picked as it's imported, say), for sources to
    /// look mods up for. `None` if nothing was picked.
    pub env: Option<GameEnv>,
}

impl FormatContext<'_> {
    /// The game, for formats that can't say which game a profile is for.
    pub fn game(&self) -> Result<&GameDef> {
        self.game
            .ok_or_else(|| Error::invalid(tr!("import-unknown-game")))
    }

    /// A source and its context for the current game, if it's registered.
    pub fn source(&self, id: &str) -> Result<Option<(&dyn Source, SourceContext<'_>)>> {
        let game = self.game()?;
        Ok(self.sources.get(id).map(|source| {
            let ctx = SourceContext {
                game,
                config: game.sources.get(id),
                settings: self.settings.source(id),
                env: self.env.as_ref(),
                links: &self.links,
            };
            (source.as_ref(), ctx)
        }))
    }

    pub fn warn(&self, message: impl Into<String>) {
        self.reporter.report(Event::Warning(message.into()));
    }
}

/// A way of sharing profiles.
#[async_trait]
pub trait ProfileFormat: Send + Sync {
    /// What users pass to `--format`.
    fn id(&self) -> &str;

    /// One line for `patchwork profile formats`.
    fn description(&self) -> String;

    /// The extension for exported files, or `None` if exports are short text
    /// meant to be printed and pasted (a code, a list of URLs).
    fn extension(&self) -> Option<&str>;

    /// Whether this format can hold profiles for `game`; e.g. Thunderstore
    /// codes only make sense for games on Thunderstore.
    fn supports(&self, _game: &GameDef) -> bool {
        true
    }

    /// Whether profiles can be exported to it, rather than only imported
    /// from it.
    fn exports(&self) -> bool {
        true
    }

    /// Whether the profile has to be locked before it's exported, which
    /// fills in [`SharedProfile::lock`] and [`SharedProfile::bundled`].
    fn needs_lock(&self) -> bool {
        false
    }

    /// Whether the format says what goes in the game's folder itself, file
    /// by file, as a launcher's modpack does. Exporting then locks the
    /// profile too (as [`ProfileFormat::needs_lock`]), and fills in
    /// [`SharedProfile::placed`] and [`SharedProfile::env_defaults`].
    fn needs_instance(&self) -> bool {
        false
    }

    /// Whether `input` looks like this format, for picking one on import
    /// when the user doesn't say.
    fn detect(&self, input: &[u8]) -> bool;

    /// The name `input` says the profile has, read without importing it,
    /// for suggesting one before the user imports it. `None` if it says
    /// none, or reading it would take more than a look.
    fn name(&self, _input: &[u8]) -> Option<String> {
        None
    }

    async fn export(&self, ctx: &FormatContext<'_>, profile: &SharedProfile) -> Result<Vec<u8>>;

    async fn import(&self, ctx: &FormatContext<'_>, input: &[u8]) -> Result<SharedProfile>;
}

/// Turns a name from elsewhere (which might be `My Cool Pack!`) into a valid
/// profile name.
pub fn sanitize_name(name: &str) -> String {
    let mut out = String::new();
    for c in name.trim().chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_matches('-');
    if out.is_empty() {
        "imported".to_owned()
    } else {
        out.to_owned()
    }
}

#[cfg(test)]
mod tests;
