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
//! them. The `wasm` feature adds extensions compiled to WebAssembly (see
//! [`register`]).

use patchwork_core::i18n::{Catalog, DEFAULT};

/// The built-in extensions' own messages, in `locales/<language>/builtin.ftl`.
pub static MESSAGES: Catalog = &[(DEFAULT, include_str!("../locales/en-US/builtin.ftl"))];

/// Formats one of [`MESSAGES`], like `patchwork_core::tr!`.
macro_rules! tr {
    ($($t:tt)*) => { patchwork_core::tr!(in $crate::MESSAGES; $($t)*) };
}

mod bepinex;
mod built_for;
pub mod extensions;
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
///
/// With the `wasm` feature, extensions compiled to WebAssembly come first:
/// every `.wasm` file in the folders `$PATCHWORK_EXTENSIONS_PATH` lists
/// (separated like `$PATH`; a file can be listed too), then the installed
/// ones that are turned on (see [`extensions`]). One with the id of a
/// built-in extension replaces it, and one from
/// `$PATCHWORK_EXTENSIONS_PATH` an installed one. One from
/// `$PATCHWORK_EXTENSIONS_PATH` that can't be loaded is left out with a
/// message on stderr; an installed one, with a warning when patchwork
/// opens.
pub fn register(builder: Builder) -> Builder {
    #[cfg(feature = "wasm")]
    let (builder, mut replaced) = wasm(builder);
    #[cfg(not(feature = "wasm"))]
    let mut replaced: Vec<&'static str> = Vec::new();
    let (builder, installed) = extensions::load_installed(builder, &replaced);
    replaced.extend(installed);
    builtins().into_iter().fold(builder, |builder, ext| {
        match replaced.contains(&ext.ext_id()) {
            true => builder,
            false => ext.add(builder),
        }
    })
}

/// The ids of the extensions built in.
pub(crate) fn builtin_ids() -> Vec<&'static str> {
    builtins().iter().map(|e| e.ext_id()).collect()
}

fn builtins() -> Vec<Box<dyn AnyExtension>> {
    #[allow(unused_mut)]
    let mut builtin: Vec<Box<dyn AnyExtension>> = vec![
        Box::new(Generic),
        Box::new(ThunderstoreExtension),
        Box::new(NexusExtension),
        Box::new(ModrinthExtension),
        Box::new(CurseForgeExtension),
        Box::new(GitHubExtension),
        Box::new(ModIoExtension),
        Box::new(GameBananaExtension),
        Box::new(ModLinksExtension),
        Box::new(BeatModsExtension),
        Box::new(BeatSaverExtension),
        Box::new(FicsitExtension),
        Box::new(BepInEx),
    ];
    #[cfg(feature = "bethesda")]
    builtin.extend([
        Box::new(Bethesda) as Box<dyn AnyExtension>,
        Box::new(Fomod),
        Box::new(Loot),
    ]);
    #[cfg(feature = "bg3")]
    builtin.push(Box::new(Bg3));
    #[cfg(feature = "celeste")]
    builtin.push(Box::new(Celeste));
    #[cfg(feature = "drg")]
    builtin.push(Box::new(Drg));
    #[cfg(feature = "ftl")]
    builtin.push(Box::new(Ftl));
    #[cfg(feature = "helldivers")]
    builtin.push(Box::new(Helldivers));
    #[cfg(feature = "minecraft")]
    builtin.push(Box::new(Minecraft));
    #[cfg(feature = "smf")]
    builtin.push(Box::new(Smf));
    builtin
}

/// An [`Extension`] that can be added to a [`Builder`] from a box, since
/// [`Builder::extension`] takes one by value.
trait AnyExtension {
    fn ext_id(&self) -> &'static str;
    fn add(self: Box<Self>, builder: Builder) -> Builder;
}

impl<E: Extension + 'static> AnyExtension for E {
    fn ext_id(&self) -> &'static str {
        Extension::id(self)
    }

    fn add(self: Box<Self>, builder: Builder) -> Builder {
        builder.extension(*self)
    }
}

/// Adds the WebAssembly extensions `$PATCHWORK_EXTENSIONS_PATH` lists (see
/// [`register`]), and says which ids they took.
#[cfg(feature = "wasm")]
fn wasm(mut builder: Builder) -> (Builder, Vec<&'static str>) {
    let mut ids = Vec::new();
    let Some(list) = std::env::var_os("PATCHWORK_EXTENSIONS_PATH") else {
        return (builder, ids);
    };
    for dir in std::env::split_paths(&list).filter(|p| !p.as_os_str().is_empty()) {
        for loaded in patchwork_wasm::WasmExtension::load_all(&dir) {
            match loaded {
                Ok(ext) if ids.contains(&ext.id()) => {
                    eprintln!(
                        "ignoring {}: extension `{}` is already loaded",
                        ext.path().display(),
                        ext.id()
                    );
                }
                Ok(ext) => {
                    ids.push(ext.id());
                    builder = builder.extension(ext);
                }
                Err(e) => eprintln!("ignoring a WebAssembly extension: {e}"),
            }
        }
    }
    (builder, ids)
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
