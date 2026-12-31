//! Built-in mod sources.
//!
//! Their text is in `locales/<language>/sources.ftl` ([`MESSAGES`]),
//! formatted with this crate's `tr!` (see `patchwork_core::i18n`).

use patchwork_core::i18n::{Catalog, DEFAULT};

/// The sources' own messages.
pub static MESSAGES: Catalog = &[(DEFAULT, include_str!("../locales/en-US/sources.ftl"))];

/// Formats one of [`MESSAGES`], like `patchwork_core::tr!`.
macro_rules! tr {
    ($($t:tt)*) => { patchwork_core::tr!(in $crate::MESSAGES; $($t)*) };
}

mod beatmods;
mod beatsaver;
mod curseforge;
mod ficsit;
mod gamebanana;
mod github;
mod local;
mod modio;
mod modlinks;
mod modrinth;
mod nexus;
mod pattern;
mod thunderstore;
mod url;

pub use beatmods::{BeatMods, BeatModsAssets};
pub use beatsaver::BeatSaver;
pub use curseforge::CurseForge;
pub use ficsit::Ficsit;
pub use gamebanana::GameBanana;
pub use github::GitHub;
pub use local::LocalSource;
pub use modio::ModIo;
pub use modlinks::ModLinks;
pub use modrinth::Modrinth;
pub use nexus::Nexus;
pub use thunderstore::Thunderstore;
pub use url::UrlSource;

#[cfg(test)]
mod tests {
    use patchwork_core::i18n;

    use super::*;

    #[test]
    fn messages_are_there() {
        // core's tests check the ids written out in `tr!`; these are the
        // ones asked for by a name kept in a table
        assert_eq!(i18n::check(MESSAGES), Vec::<String>::new());
        let ids = i18n::ids(MESSAGES);
        let named = beatmods::assets::TYPE_NAMES
            .iter()
            .chain(beatsaver::TAGS)
            .map(|(_, id)| *id)
            .chain([
                thunderstore::UNLISTED,
                gamebanana::NOT_A_MOD,
                modrinth::OTHER_LOADER,
                beatsaver::USES,
                "modrinth-side-client",
                "modrinth-side-server",
                "modrinth-side-both",
            ]);
        for id in named {
            assert!(ids.iter().any(|i| i == id), "{id}");
        }
    }
}
