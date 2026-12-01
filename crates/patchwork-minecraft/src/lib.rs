//! Minecraft: Java Edition: the accounts players sign in with,
//! [`Microsoft`] accounts (`minecraft.microsoft`) and, once there's one of
//! those, [`Offline`] ones (`minecraft.offline`), and setting the game
//! itself up in a profile's instance with its mod loader
//! (`minecraft.provision`, see [`Provision`]), which core's `java` runner
//! then starts.

mod microsoft;
mod offline;
mod provision;

pub use microsoft::{CLIENT_ID, Microsoft};
pub use offline::Offline;
use patchwork_core::ext::{Extension, Registrar};
pub use provision::Provision;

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
    }
}
