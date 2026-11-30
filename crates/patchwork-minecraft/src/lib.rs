//! Minecraft: Java Edition. For now, the accounts players sign in with:
//! [`Microsoft`] accounts (`minecraft.microsoft`). Offline accounts,
//! launching and setting up the game itself will come here too.

mod microsoft;

pub use microsoft::{CLIENT_ID, Microsoft};
use patchwork_core::ext::{Extension, Registrar};

/// The `minecraft` extension.
pub struct Minecraft;

impl Extension for Minecraft {
    fn id(&self) -> &'static str {
        "minecraft"
    }

    fn register(&self, ext: &mut Registrar<'_>) {
        ext.account_kind("microsoft", Microsoft::new());
    }
}
