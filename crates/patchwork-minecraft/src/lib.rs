//! Minecraft: Java Edition: the accounts players sign in with,
//! [`Microsoft`] accounts (`minecraft.microsoft`) and, once there's one of
//! those, [`Offline`] ones (`minecraft.offline`), and setting the game
//! itself up in a profile's instance with its mod loader
//! (`minecraft.provision`, see [`Provision`]), which core's `java` runner
//! then starts; and shader packs' settings, as config files beside the
//! packs (`minecraft.shaderpack`, see [`ShaderPackConfig`]); and what
//! switching a profile's Minecraft version or mod loader means for its
//! worlds (`minecraft.notes`, see [`Notes`]); and the mods its jars say
//! they don't work with (`minecraft.clashes`, see [`Clashes`]) and the
//! ones they need that aren't there (`minecraft.needs`, see [`Needs`]).

use patchwork_core::i18n::{Catalog, DEFAULT};

/// The Minecraft extension's own messages, in `locales/<language>/minecraft.ftl`.
pub static MESSAGES: Catalog = &[(DEFAULT, include_str!("../locales/en-US/minecraft.ftl"))];

/// Formats one of [`MESSAGES`], like `patchwork_core::tr!`.
macro_rules! tr {
    ($($t:tt)*) => { patchwork_core::tr!(in $crate::MESSAGES; $($t)*) };
}

mod clashes;
mod microsoft;
mod needs;
mod notes;
mod offline;
mod provision;
mod shaderpack;

pub use clashes::Clashes;
pub use microsoft::{CLIENT_ID, Microsoft};
pub use needs::Needs;
pub use notes::Notes;
pub use offline::Offline;
use std::sync::Arc;

use patchwork_core::ext::{Extension, Registrar};
pub use provision::Provision;
pub use shaderpack::ShaderPackConfig;

/// The extension's id.
const ID: &str = "minecraft";

/// The `minecraft` extension.
pub struct Minecraft;

impl Extension for Minecraft {
    fn id(&self) -> &'static str {
        ID
    }

    fn register(&self, ext: &mut Registrar<'_>) {
        ext.account_kind("microsoft", Microsoft::new());
        ext.account_kind("offline", Offline);
        ext.provisioner("provision", Provision);
        ext.config_format("shaderpack", ShaderPackConfig::default());
        ext.migration_notes("notes", Notes);
        // both read the same jars, once
        let jars = Arc::new(clashes::Jars::default());
        ext.check("clashes", Clashes::new(jars.clone()));
        ext.check("needs", Needs::new(jars));
    }
}
