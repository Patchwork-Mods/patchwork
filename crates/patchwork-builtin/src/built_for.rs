//! A mod that's built for one version of the game at a time
//! (`generic.built-for`): a script hook that has to know the game's code,
//! like GTA V's Script Hook V, works with the game's version it was built
//! for and older ones, and stops loading when the game updates past it,
//! until a new build comes out. The check compares the file versions of the
//! mod's DLL and the game's exe, and says so when the game is newer.
//!
//! ```toml
//! [ext.generic.built-for]
//! # What it's called, for the message.
//! name = "Script Hook V"
//! # The mod's file whose version says which game version it's for, by
//! # name, wherever it is in the mod.
//! file = "ScriptHookV.dll"
//! # The game's exe, from the game's folder.
//! exe = "GTA5.exe"
//! ```

use patchwork_core::check::{Check, CheckContext, Problem};
use patchwork_core::deploy::InstalledMod;
use patchwork_core::environment::exe_version;
use patchwork_core::relpath::RelPath;

/// The `generic.built-for` check.
pub struct BuiltFor;

impl Check for BuiltFor {
    fn check(&self, ctx: &CheckContext<'_>, mods: &[InstalledMod]) -> Vec<Problem> {
        let config = ctx.config();
        let text = |key: &str| config.get(key).and_then(|v| v.as_str());
        let (Some(name), Some(file), Some(exe)) = (text("name"), text("file"), text("exe")) else {
            return Vec::new();
        };
        let Some(game) = RelPath::new(exe)
            .ok()
            .and_then(|rel| ctx.files().original(&rel))
            .and_then(|path| exe_version(&path))
        else {
            return Vec::new();
        };
        mods.iter()
            .filter_map(|m| {
                let dll = m.files.iter().find(|f| {
                    f.rel
                        .as_str()
                        .rsplit('/')
                        .next()
                        .is_some_and(|n| n.eq_ignore_ascii_case(file))
                })?;
                let built = exe_version(&dll.src)?;
                Some(too_old(name, built, game)?.about_mod(&m.name))
            })
            .collect()
    }
}

/// The problem with `name`, built for game version `built`, when the game
/// is at `game`, if there is one. Versions that don't share their first
/// two numbers aren't numbered alike (a DLL whose own version isn't the
/// game's), so they aren't compared.
fn too_old(name: &str, built: [u16; 4], game: [u16; 4]) -> Option<Problem> {
    if built[..2] != game[..2] || built >= game {
        return None;
    }
    let dotted = |v: [u16; 4]| v.map(|n| n.to_string()).join(".");
    Some(Problem::error(tr!(
        "built-for-older-game",
        name = name,
        built = dotted(built),
        game = dotted(game)
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_when_the_game_is_newer() {
        let message = too_old("Script Hook V", [1, 0, 3411, 0], [1, 0, 3504, 0])
            .unwrap()
            .message;
        assert!(message.contains("1.0.3411.0"), "{message}");
        assert!(message.contains("1.0.3504.0"), "{message}");
        // built for this version, or a newer one
        assert!(too_old("x", [1, 0, 3504, 0], [1, 0, 3504, 0]).is_none());
        assert!(too_old("x", [1, 0, 3504, 0], [1, 0, 3411, 0]).is_none());
        // Enhanced's builds differ in their last number
        assert!(too_old("x", [1, 0, 889, 15], [1, 0, 889, 22]).is_some());
        // numbered some other way
        assert!(too_old("x", [2, 3, 0, 0], [1, 0, 3504, 0]).is_none());
    }
}
