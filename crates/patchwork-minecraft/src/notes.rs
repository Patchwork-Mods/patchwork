//! What switching a profile to another Minecraft version or mod loader
//! means for its worlds (`minecraft.notes`): opening one in an older
//! Minecraft, or without the mods whose blocks and items are in it, can
//! damage it or lose them, so the `saves` folder is offered to be backed up
//! first.

use patchwork_core::game::EnvDefs;
use patchwork_core::migration_note::{MigrationContext, MigrationNote, MigrationNotes};

use crate::provision::LOADER;

/// Where an instance keeps its worlds.
const SAVES: &str = "saves";

/// The axis value for the game with no mod loader.
const VANILLA: &str = "vanilla";

/// The `minecraft.notes` hook.
pub struct Notes;

impl MigrationNotes for Notes {
    fn notes(&self, ctx: &MigrationContext<'_>) -> Vec<MigrationNote> {
        let mut notes = Vec::new();
        if ctx.older()
            && let Some((Some(from), Some(to))) = ctx.changed(EnvDefs::VERSION)
        {
            notes.push(MigrationNote::new(tr!("notes-older", from = from, to = to)).back_up(SAVES));
        }
        // Going to another loader from none loses nothing.
        if let Some((Some(from), to)) = ctx.changed(LOADER)
            && from != VANILLA
        {
            let message = match to {
                Some(VANILLA) | None => tr!("notes-no-loader", from = from),
                Some(to) => tr!("notes-other-loader", from = from, to = to),
            };
            notes.push(MigrationNote::new(message).back_up(SAVES));
        }
        notes
    }
}

#[cfg(test)]
mod tests;
