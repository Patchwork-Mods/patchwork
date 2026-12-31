//! The extensions that come with patchwork. Frontends register them all
//! with [`register`].
//!
//! The ones that aren't about any game are here, gathering up the sources,
//! deployers and formats from the crates those live in. Games' own are in
//! a crate each, behind a feature of the same name (all on by default):
//! `bethesda` ([`Bethesda`], [`Fomod`] and [`Loot`]), `bg3` ([`Bg3`]),
//! `celeste` ([`Celeste`]), `drg` ([`Drg`]), `ftl` ([`Ftl`]), `helldivers` ([`Helldivers`]),
//! `minecraft` ([`Minecraft`]) and `smf` ([`Smf`]). The ids
//! can't change once released, since game definitions and profiles name
//! them.

use patchwork_core::i18n::{Catalog, DEFAULT};

/// The built-in extensions' own messages, in `locales/<language>/builtin.ftl`.
pub static MESSAGES: Catalog = &[(DEFAULT, include_str!("../locales/en-US/builtin.ftl"))];

/// Formats one of [`MESSAGES`], like `patchwork_core::tr!`.
macro_rules! tr {
    ($($t:tt)*) => { patchwork_core::tr!(in $crate::MESSAGES; $($t)*) };
}

mod bepinex;
mod built_for;
mod plain;

pub use bepinex::BepInExConfig;
pub use built_for::BuiltFor;
use patchwork_core::Builder;
use patchwork_core::ext::{Extension, Registrar};
use patchwork_deployers::RulesDeployer;
use patchwork_formats::{
    Archive, CurseForgePack, Mrpack, Prism, R2modman, ThunderstoreCode, UrlList,
};
use patchwork_sources::{
    BeatMods, BeatModsAssets, BeatSaver, CurseForge, Ficsit, GameBanana, GitHub, LocalSource,
    ModIo, ModLinks, Modrinth, Nexus, Thunderstore, UrlSource,
};
pub use plain::{IniConfig, JsonConfig, TomlConfig};

#[cfg(feature = "bethesda")]
pub use patchwork_bethesda::{Bethesda, Fomod, Loot};
#[cfg(feature = "bg3")]
pub use patchwork_bg3::Bg3;
#[cfg(feature = "celeste")]
pub use patchwork_celeste::Celeste;
#[cfg(feature = "drg")]
pub use patchwork_drg::Drg;
#[cfg(feature = "ftl")]
pub use patchwork_ftl::Ftl;
#[cfg(feature = "helldivers")]
pub use patchwork_helldivers::Helldivers;
#[cfg(feature = "minecraft")]
pub use patchwork_minecraft::Minecraft;
#[cfg(feature = "smf")]
pub use patchwork_smf::Smf;

/// The helper-process workers this build's extensions have, for frontends
/// to serve with `patchwork_core::worker::serve` first thing in `main`.
pub fn workers() -> Vec<patchwork_core::worker::Worker> {
    vec![
        #[cfg(feature = "smf")]
        patchwork_smf::WORKER,
    ]
}

/// Adds every extension this build has to `builder`.
pub fn register(builder: Builder) -> Builder {
    let builder = builder
        .extension(Generic)
        .extension(ThunderstoreExtension)
        .extension(NexusExtension)
        .extension(ModrinthExtension)
        .extension(CurseForgeExtension)
        .extension(GitHubExtension)
        .extension(ModIoExtension)
        .extension(GameBananaExtension)
        .extension(ModLinksExtension)
        .extension(BeatModsExtension)
        .extension(BeatSaverExtension)
        .extension(FicsitExtension)
        .extension(BepInEx);
    #[cfg(feature = "bethesda")]
    let builder = builder.extension(Bethesda).extension(Fomod).extension(Loot);
    #[cfg(feature = "bg3")]
    let builder = builder.extension(Bg3);
    #[cfg(feature = "celeste")]
    let builder = builder.extension(Celeste);
    #[cfg(feature = "drg")]
    let builder = builder.extension(Drg);
    #[cfg(feature = "ftl")]
    let builder = builder.extension(Ftl);
    #[cfg(feature = "helldivers")]
    let builder = builder.extension(Helldivers);
    #[cfg(feature = "minecraft")]
    let builder = builder.extension(Minecraft);
    #[cfg(feature = "smf")]
    let builder = builder.extension(Smf);
    builder
}

/// What isn't about any game in particular: local files and URLs, the
/// data-driven `rules` deployer, patchwork's own sharing formats, and
/// plain INI, JSON and TOML config files (`generic.ini`, `generic.json`
/// and `generic.toml`).
pub struct Generic;

impl Extension for Generic {
    fn id(&self) -> &'static str {
        "generic"
    }

    fn register(&self, ext: &mut Registrar<'_>) {
        ext.source(LocalSource)
            .source(UrlSource)
            .deployer(RulesDeployer)
            .format(Archive)
            .format(UrlList)
            .config_format("ini", IniConfig)
            .config_format("json", JsonConfig)
            .config_format("toml", TomlConfig)
            .check("built-for", BuiltFor);
    }
}

/// Thunderstore, and the r2modman profile codes that go with it.
pub struct ThunderstoreExtension;

impl Extension for ThunderstoreExtension {
    fn id(&self) -> &'static str {
        "thunderstore"
    }

    fn register(&self, ext: &mut Registrar<'_>) {
        ext.source(Thunderstore)
            .format(R2modman)
            .format(ThunderstoreCode::default());
    }
}

pub struct NexusExtension;

impl Extension for NexusExtension {
    fn id(&self) -> &'static str {
        "nexus"
    }

    fn register(&self, ext: &mut Registrar<'_>) {
        ext.source(Nexus::default());
    }
}

pub struct ModrinthExtension;

impl Extension for ModrinthExtension {
    fn id(&self) -> &'static str {
        "modrinth"
    }

    fn register(&self, ext: &mut Registrar<'_>) {
        ext.source(Modrinth).format(Mrpack).format(Prism);
    }
}

/// CurseForge, for Minecraft and any other game it has mods for. It needs
/// an API key of the user's own.
pub struct CurseForgeExtension;

impl Extension for CurseForgeExtension {
    fn id(&self) -> &'static str {
        "curseforge"
    }

    fn register(&self, ext: &mut Registrar<'_>) {
        ext.source(CurseForge).format(CurseForgePack);
    }
}

/// Mods from the files on GitHub repos' releases, for any game.
pub struct GitHubExtension;

impl Extension for GitHubExtension {
    fn id(&self) -> &'static str {
        "github"
    }

    fn register(&self, ext: &mut Registrar<'_>) {
        ext.source(GitHub);
    }
}

/// mod.io, for games that also load its mods from a folder of their own.
pub struct ModIoExtension;

impl Extension for ModIoExtension {
    fn id(&self) -> &'static str {
        "modio"
    }

    fn register(&self, ext: &mut Registrar<'_>) {
        ext.source(ModIo);
    }
}

/// GameBanana, for any game it has mods for, and Celeste's Everest
/// catalog with it.
pub struct GameBananaExtension;

impl Extension for GameBananaExtension {
    fn id(&self) -> &'static str {
        "gamebanana"
    }

    fn register(&self, ext: &mut Registrar<'_>) {
        ext.source(GameBanana);
    }
}

/// ModLinks catalogs, which Hollow Knight's mods are listed in.
pub struct ModLinksExtension;

impl Extension for ModLinksExtension {
    fn id(&self) -> &'static str {
        "modlinks"
    }

    fn register(&self, ext: &mut Registrar<'_>) {
        ext.source(ModLinks);
    }
}

/// BeatMods, where Beat Saber's mods are, and its assets (sabers, avatars,
/// platforms and notes).
pub struct BeatModsExtension;

impl Extension for BeatModsExtension {
    fn id(&self) -> &'static str {
        "beatmods"
    }

    fn register(&self, ext: &mut Registrar<'_>) {
        ext.source(BeatMods);
        ext.source(BeatModsAssets);
    }
}

/// ficsit.app, where Satisfactory's mods are.
pub struct FicsitExtension;

impl Extension for FicsitExtension {
    fn id(&self) -> &'static str {
        "ficsit"
    }

    fn register(&self, ext: &mut Registrar<'_>) {
        ext.source(Ficsit);
    }
}

/// BeatSaver, where Beat Saber's custom maps are.
pub struct BeatSaverExtension;

impl Extension for BeatSaverExtension {
    fn id(&self) -> &'static str {
        "beatsaver"
    }

    fn register(&self, ext: &mut Registrar<'_>) {
        ext.source(BeatSaver);
    }
}

/// BepInEx, the mod loader most Thunderstore games use: reading and
/// writing its config files (`bepinex.cfg`), which its ruleset says are
/// config.
pub struct BepInEx;

impl Extension for BepInEx {
    fn id(&self) -> &'static str {
        "bepinex"
    }

    fn register(&self, ext: &mut Registrar<'_>) {
        ext.config_format("cfg", BepInExConfig);
    }
}
