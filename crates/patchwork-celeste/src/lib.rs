//! Celeste: installs Everest, the mod loader, into the game's folder, as
//! Olympus does, so patchwork can take Olympus's place.
//!
//! Everest isn't a mod in `Mods`: it patches the game itself, so it's a
//! game setup (see [`patchwork_core::game_setup`]). Deploying is blocked
//! until it's there, with a fix that installs it. Its mods come from
//! GameBanana, with the gamebanana source's `everest` catalog.
//!
//! ```toml
//! [ext.celeste]
//! # optional: the branch to install from, `stable` (the default), `beta`
//! # or `dev`
//! [ext.celeste.everest]
//! branch = "stable"
//!
//! # optional: lets a profile pick the build it uses (see `everest`)
//! [env.everest]
//! name = "Everest version"
//! ```

use patchwork_core::i18n::{Catalog, DEFAULT};

/// The Celeste extension's own messages, in `locales/<language>/celeste.ftl`.
pub static MESSAGES: Catalog = &[(DEFAULT, include_str!("../locales/en-US/celeste.ftl"))];

/// Formats one of [`MESSAGES`], like `patchwork_core::tr!`.
macro_rules! tr {
    ($($t:tt)*) => { patchwork_core::tr!(in $crate::MESSAGES; $($t)*) };
}

mod everest;

#[cfg(test)]
mod tests;

use patchwork_core::ext::{Extension, Registrar};

pub use everest::Everest;

/// The `celeste` extension: installs Everest, as `celeste.everest`.
pub struct Celeste;

impl Extension for Celeste {
    fn id(&self) -> &'static str {
        "celeste"
    }

    fn register(&self, ext: &mut Registrar<'_>) {
        ext.game_setup("everest", Everest::default());
    }
}
