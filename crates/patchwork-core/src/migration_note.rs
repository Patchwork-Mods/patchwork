//! What an extension has to say about moving a profile to something else
//! for its game's `[env]` axes (see
//! [`Patchwork::plan_migration`](crate::Patchwork::plan_migration)) that
//! isn't about its mods: that worlds opened in an older Minecraft can be
//! damaged, say. A note can name folders of the game's to offer to back up
//! first, which
//! [`Patchwork::back_up_for_migration`](crate::Patchwork::back_up_for_migration)
//! copies.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use serde::Serialize;

use crate::game::GameDef;

/// Says what moving a profile means beyond its mods.
pub trait MigrationNotes: Send + Sync {
    /// What's worth knowing before the move `ctx` describes. Called
    /// whenever a move is planned, so it shouldn't do much more than look
    /// at what changes.
    fn notes(&self, ctx: &MigrationContext<'_>) -> Vec<MigrationNote>;
}

/// What a [`MigrationNotes`] gets to work with.
pub struct MigrationContext<'a> {
    game: &'a GameDef,
    config: &'a toml::Table,
    from: &'a BTreeMap<String, String>,
    to: &'a BTreeMap<String, String>,
    version: Option<Ordering>,
}

impl<'a> MigrationContext<'a> {
    /// Core makes these; this is for testing hooks on their own. `from`
    /// and `to` are each axis's value before and after (its pick or
    /// default), and `version` how the game's version after compares with
    /// before, if it changes and the two can be ordered.
    pub fn new(
        game: &'a GameDef,
        config: &'a toml::Table,
        from: &'a BTreeMap<String, String>,
        to: &'a BTreeMap<String, String>,
        version: Option<Ordering>,
    ) -> Self {
        Self {
            game,
            config,
            from,
            to,
            version,
        }
    }

    pub fn game(&self) -> &GameDef {
        self.game
    }

    /// The hook's `[ext.<extension>.<name>]` table in the game definition.
    pub fn config(&self) -> &toml::Table {
        self.config
    }

    /// Axis `axis`'s value before and after, if it changes. For a game
    /// whose version is found out from the install, `version` changes when
    /// the game's updated.
    pub fn changed(&self, axis: &str) -> Option<(Option<&str>, Option<&str>)> {
        let from = self.from.get(axis).map(String::as_str);
        let to = self.to.get(axis).map(String::as_str);
        (from != to).then_some((from, to))
    }

    /// Whether the game's version goes back to an older one.
    pub fn older(&self) -> bool {
        self.version == Some(Ordering::Less)
    }

    /// Whether the game's version goes on to a newer one.
    pub fn newer(&self) -> bool {
        self.version == Some(Ordering::Greater)
    }
}

/// Something worth knowing before a move; see [`MigrationNotes`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationNote {
    /// A whole sentence or two.
    pub message: String,
    /// Folders under the game's (or instance's) folder to offer to back up
    /// first, like `saves`. Those that aren't there or are empty are left
    /// out of a plan, and so is a note that was only about backing them up.
    pub backup: Vec<String>,
}

impl MigrationNote {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            backup: Vec::new(),
        }
    }

    /// Offers to back up `folder` (under the game's folder) first.
    pub fn back_up(mut self, folder: impl Into<String>) -> Self {
        let folder = folder.into();
        if !self.backup.contains(&folder) {
            self.backup.push(folder);
        }
        self
    }
}
