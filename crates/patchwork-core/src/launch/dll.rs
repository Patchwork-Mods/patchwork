//! Wine DLL overrides: which copy of a DLL Wine loads for a game, the
//! game's own (native) or Wine's (builtin), in which order, or neither.
//! Patchwork adds the ones a game's definition and its deployed mods need;
//! the user can add their own in the game's settings, written the way
//! `WINEDLLOVERRIDES` takes them (`dxgi=n,b;mscoree=`), which win over
//! patchwork's.

use std::fmt;

use serde::Serialize;

use crate::{Error, Result, tr};

/// Which copies of a DLL Wine loads, and in what order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DllMode {
    /// The game's own copy only.
    Native,
    /// Wine's only.
    Builtin,
    /// The game's own copy if there is one, else Wine's.
    NativeBuiltin,
    /// Wine's if it has one, else the game's.
    BuiltinNative,
    /// Neither: the DLL isn't loaded at all.
    Disabled,
}

impl DllMode {
    /// How `WINEDLLOVERRIDES` says it.
    pub fn short(self) -> &'static str {
        match self {
            DllMode::Native => "n",
            DllMode::Builtin => "b",
            DllMode::NativeBuiltin => "n,b",
            DllMode::BuiltinNative => "b,n",
            DllMode::Disabled => "",
        }
    }

    /// How a prefix's registry says it.
    pub fn registry(self) -> &'static str {
        match self {
            DllMode::Native => "native",
            DllMode::Builtin => "builtin",
            DllMode::NativeBuiltin => "native,builtin",
            DllMode::BuiltinNative => "builtin,native",
            DllMode::Disabled => "",
        }
    }

    /// Reads `n,b`, `native,builtin` and the like, as `WINEDLLOVERRIDES`
    /// or the registry say it; nothing, `d` or `disabled` turn it off.
    fn parse(text: &str) -> Option<Self> {
        let text = text.trim().to_ascii_lowercase();
        if matches!(text.as_str(), "" | "d" | "disabled") {
            return Some(DllMode::Disabled);
        }
        let mut order = Vec::new();
        for part in text.split(',').map(str::trim) {
            let native = match part {
                "n" | "native" => true,
                "b" | "builtin" => false,
                _ => return None,
            };
            if order.contains(&native) {
                return None;
            }
            order.push(native);
        }
        Some(match order[..] {
            [true] => DllMode::Native,
            [false] => DllMode::Builtin,
            [true, false] => DllMode::NativeBuiltin,
            [false, true] => DllMode::BuiltinNative,
            _ => return None,
        })
    }
}

/// One DLL's override.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DllOverride {
    /// Its name in lower case, without `.dll` (but with any other
    /// extension, like `winemenubuilder.exe`).
    pub dll: String,
    pub mode: DllMode,
    /// Whether the user asked for it, rather than patchwork working it out.
    /// A prefix's registry is set to exactly what the user asked; one of
    /// patchwork's is left as it is if it already loads the game's copy
    /// first.
    pub user: bool,
}

impl DllOverride {
    /// The game's own copy of `dll` first, as patchwork overrides DLLs that
    /// mods replace.
    pub fn native_first(dll: &str) -> Self {
        Self {
            dll: dll.to_lowercase(),
            mode: DllMode::NativeBuiltin,
            user: false,
        }
    }
}

impl fmt::Display for DllOverride {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}={}", self.dll, self.mode.short())
    }
}

/// Whether `name` could be a DLL's: not empty, and nothing that would
/// mean something else in `WINEDLLOVERRIDES` or a path.
pub fn is_dll_name(name: &str) -> bool {
    !name.is_empty()
        && !name.contains(['=', ';', ',', '/', '\\', '"'])
        && !name.contains(char::is_whitespace)
}

/// The overrides `text` asks for, written as `WINEDLLOVERRIDES` takes them:
/// `name=mode` separated by `;`, several names to a mode separated by
/// `,`, so `dxgi,d3d11=n,b;mscoree=`. Names can have `.dll` on the end.
/// A name given twice keeps the last.
pub fn parse_overrides(text: &str) -> Result<Vec<DllOverride>> {
    let mut overrides: Vec<DllOverride> = Vec::new();
    for entry in text.split(['\n', ';']).map(str::trim) {
        if entry.is_empty() {
            continue;
        }
        let Some((names, mode)) = entry.split_once('=') else {
            return Err(Error::invalid(tr!("dll-overrides-no-mode", entry = entry)));
        };
        let mode = DllMode::parse(mode)
            .ok_or_else(|| Error::invalid(tr!("dll-overrides-bad-mode", mode = mode.trim())))?;
        for name in names.split(',').map(str::trim) {
            let lower = name.to_lowercase();
            let dll = lower.strip_suffix(".dll").unwrap_or(&lower);
            if !is_dll_name(dll) {
                return Err(Error::invalid(tr!("dll-overrides-bad-name", name = name)));
            }
            let found = DllOverride {
                dll: dll.to_owned(),
                mode,
                user: true,
            };
            match overrides.iter_mut().find(|o| o.dll == found.dll) {
                Some(o) => *o = found,
                None => overrides.push(found),
            }
        }
    }
    Ok(overrides)
}

/// `overrides` as `WINEDLLOVERRIDES` takes them, and as the user's are
/// saved.
pub fn format_overrides(overrides: &[DllOverride]) -> String {
    overrides
        .iter()
        .map(DllOverride::to_string)
        .collect::<Vec<_>>()
        .join(";")
}

/// `auto` (patchwork's) with the user's `own` on top: the user's replaces
/// patchwork's for the same DLL.
pub fn merge(auto: Vec<DllOverride>, own: &[DllOverride]) -> Vec<DllOverride> {
    let mut all = auto;
    for o in own {
        match all.iter_mut().find(|a| a.dll == o.dll) {
            Some(a) => *a = o.clone(),
            None => all.push(o.clone()),
        }
    }
    all
}
