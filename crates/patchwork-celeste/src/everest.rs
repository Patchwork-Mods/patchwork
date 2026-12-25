//! Installing Everest the way Olympus does (its `sharp/CmdInstallEverest.cs`):
//! a build's `main.zip`, unpacked over the game without its `main/`
//! folder, then the MiniInstaller in it run from the game's folder. That
//! backs the game's own files up in `orig/` and patches them, and on .NET
//! builds of Everest (all since 2023) moves the game to .NET, as
//! `Celeste.dll` with a launcher next to it.
//!
//! A profile picks the build it uses with the game's `everest` axis, as
//! `1.<build>.0` or the build's number alone, and gets the newest on the
//! branch otherwise. Any of Everest's .NET builds can be installed over
//! another, older or newer, since MiniInstaller patches the game from its
//! backup in `orig/`.
//!
//! Whether it's installed is read from the game's assembly, as Olympus's
//! `CmdGetVersionString.cs` does: Everest adds the `Celeste.Mod` namespace,
//! and its version is a string in it. The assembly is `Celeste.exe` while
//! that's a .NET program, which it is in the game as it comes (and so after
//! Steam undoes Everest, as an update or "Verify integrity" does), and
//! `Celeste.dll` once Everest's moved the game to .NET.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

use async_trait::async_trait;
use patchwork_core::deploy::Os;
use patchwork_core::error::IoContext;
use patchwork_core::game_setup::{GameSetup, GameSetupContext, Install, Installed, Run};
use patchwork_core::provision::EnvValue;
use patchwork_core::relpath::RelPath;
use patchwork_core::{Error, Result};
use serde::Deserialize;

/// Everest's builds, newest first. The in-game updater asks for
/// `supportsNativeBuilds`, as clients that can install .NET builds.
const VERSIONS: &str = "https://maddie480.ovh/celeste/everest-versions?supportsNativeBuilds=true";
/// The same list, mirrored by the Everest team, which Olympus and the
/// in-game updater fall back on.
const MIRROR: &str = "https://everestapi.github.io/updatermirror/everest_versions.json";
/// The branch builds come from unless the game's `[ext.celeste.everest]`
/// says otherwise.
const DEFAULT_BRANCH: &str = "stable";
/// The game's `[env]` axis that picks a profile's build.
const VERSION_AXIS: &str = "everest";
/// What the installer writes, so a failure can point to it.
const LOG: &str = "miniinstaller-log.txt";
/// Where MiniInstaller backs the game's own files up.
const BACKUP: &str = "orig";
/// The namespace Everest adds to the game, null-terminated as it is in
/// an assembly's string heap.
const EVEREST_NAMESPACE: &[u8] = b"Celeste.Mod\0";
/// What starts the metadata of a .NET assembly. A native launcher (the
/// `Celeste.exe` Everest puts on Windows) has none.
const METADATA: &[u8] = b"BSJB";

/// Installs Everest; see the module's docs.
#[derive(Default)]
pub struct Everest {
    /// What [`GameSetup::status`] last found, since it's asked before every
    /// deploy and the assembly is a few megabytes.
    seen: Mutex<Option<(Key, Installed)>>,
}

/// What the files [`game_assembly`] picks between were like, so a status
/// can be kept until either changes.
#[derive(PartialEq, Eq)]
struct Key {
    path: PathBuf,
    exe: Option<(u64, Option<SystemTime>)>,
    dll: Option<(u64, Option<SystemTime>)>,
}

impl Key {
    fn of(path: &Path) -> Self {
        let file = |name| {
            fs::metadata(path.join(name))
                .ok()
                .map(|m| (m.len(), m.modified().ok()))
        };
        Key {
            path: path.to_owned(),
            exe: file("Celeste.exe"),
            dll: file("Celeste.dll"),
        }
    }
}

#[async_trait]
impl GameSetup for Everest {
    fn name(&self) -> String {
        "Everest".to_owned()
    }

    fn page(&self) -> Option<String> {
        Some("https://everestapi.github.io/".to_owned())
    }

    fn status(&self, ctx: &GameSetupContext<'_>) -> Result<Installed> {
        let key = Key::of(ctx.path);
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((k, installed)) = seen.as_ref()
            && *k == key
        {
            return Ok(installed.clone());
        }
        let Some(assembly) = game_assembly(ctx.path) else {
            return Err(Error::invalid(tr!(
                "everest-no-game",
                path = ctx.path.display().to_string()
            )));
        };
        let bytes = fs::read(&assembly).at(&assembly)?;
        let installed = installed_in(&bytes);
        *seen = Some((key, installed.clone()));
        Ok(installed)
    }

    async fn plan(&self, ctx: &GameSetupContext<'_>, version: Option<&str>) -> Result<Install> {
        if ctx.wine {
            return Err(Error::invalid(tr!("everest-wine")));
        }
        let builds = fetch_all().await?;
        let build = match version {
            Some(version) => picked(&builds, version)?,
            None => {
                let branch = branch(ctx);
                newest(&builds, branch)
                    .ok_or_else(|| Error::invalid(tr!("everest-no-build", branch = branch)))?
            }
        };
        // As Olympus does: a game Steam put back as it came has a backup of
        // an older one in orig/, which MiniInstaller would otherwise restore
        // over it.
        let remove = match self.status(ctx)? {
            Installed::Missing if ctx.path.join(BACKUP).exists() => vec![rel(BACKUP)],
            _ => Vec::new(),
        };
        Ok(Install {
            version: build.version_string(),
            url: build.main_download.clone(),
            size: build.main_file_size,
            prefix: "main/".to_owned(),
            remove,
            run: Some(Run {
                program: rel(mini_installer(ctx.os)),
                args: Vec::new(),
                log: Some(rel(LOG)),
            }),
        })
    }

    fn version_axis(&self) -> Option<&'static str> {
        Some(VERSION_AXIS)
    }

    async fn versions(&self, ctx: &GameSetupContext<'_>) -> Result<Vec<EnvValue>> {
        Ok(versions(&fetch_all().await?, branch(ctx)))
    }

    fn is_version(&self, installed: &str, picked: &str) -> bool {
        build_number(installed).is_some_and(|b| Some(b) == build_number(picked))
    }
}

/// The branch the game's `[ext.celeste.everest]` installs from.
fn branch<'a>(ctx: &GameSetupContext<'a>) -> &'a str {
    ctx.config
        .get("branch")
        .and_then(|b| b.as_str())
        .unwrap_or(DEFAULT_BRANCH)
}

/// Everest's builds, from its list or the mirror of it.
async fn fetch_all() -> Result<Vec<Build>> {
    match fetch_builds(VERSIONS).await {
        Ok(builds) => Ok(builds),
        Err(_) => fetch_builds(MIRROR).await,
    }
}

/// The build a profile picked as `version`.
pub(crate) fn picked<'a>(builds: &'a [Build], version: &str) -> Result<&'a Build> {
    let number = build_number(version)
        .ok_or_else(|| Error::invalid(tr!("everest-bad-version", version = version)))?;
    let build = builds
        .iter()
        .find(|b| b.version == number)
        .ok_or_else(|| Error::invalid(tr!("everest-no-such-build", version = version)))?;
    if !build.is_native {
        return Err(Error::invalid(tr!(
            "everest-not-native",
            version = build.version_string()
        )));
    }
    Ok(build)
}

/// The builds a profile can pick, newest first: the .NET ones, each noted
/// with its branch, and the newest on `branch` (what's installed if it
/// picks none) noted as that.
pub(crate) fn versions(builds: &[Build], branch: &str) -> Vec<EnvValue> {
    let newest = newest(builds, branch).map(|b| b.version);
    let mut native: Vec<&Build> = builds.iter().filter(|b| b.is_native).collect();
    native.sort_by_key(|b| std::cmp::Reverse(b.version));
    native
        .into_iter()
        .map(|b| {
            let newest = if Some(b.version) == newest {
                "yes"
            } else {
                "no"
            };
            EnvValue::new(b.version_string()).note(tr!(
                "everest-build-note",
                branch = b.branch.as_str(),
                newest = newest
            ))
        })
        .collect()
}

/// The build number in a version as Everest shows it (`1.6722.0`, or
/// with more after it, like `1.6722.0-azure-1a2b3`) or as a number alone
/// (`6722`).
pub(crate) fn build_number(version: &str) -> Option<u32> {
    let version = version.trim();
    if let Ok(number) = version.parse() {
        return Some(number);
    }
    let rest = version.strip_prefix("1.")?;
    let digits: &str = rest.split(['.', '-']).next()?;
    digits.parse().ok()
}

/// One of Everest's builds, as its list has it.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Build {
    pub version: u32,
    pub branch: String,
    /// Whether it's a .NET build, run with a MiniInstaller of its own
    /// rather than with Mono. Only those are installed.
    #[serde(default)]
    pub is_native: bool,
    pub main_download: String,
    #[serde(default)]
    pub main_file_size: Option<u64>,
}

impl Build {
    /// As Everest shows it, like `1.6722.0`.
    pub fn version_string(&self) -> String {
        format!("1.{}.0", self.version)
    }
}

async fn fetch_builds(url: &str) -> Result<Vec<Build>> {
    let reqwest_error = |result| Error::Reqwest {
        url: url.to_owned(),
        result,
    };
    let body = patchwork_core::http_get(url)
        .await
        .and_then(|r| r.error_for_status())
        .map_err(reqwest_error)?
        .bytes()
        .await
        .map_err(reqwest_error)?;
    serde_json::from_slice(&body)
        .map_err(|e| Error::invalid(tr!("everest-bad-list", url = url, error = e.to_string())))
}

/// The newest .NET build on `branch`.
pub(crate) fn newest<'a>(builds: &'a [Build], branch: &str) -> Option<&'a Build> {
    builds
        .iter()
        .filter(|b| b.is_native && b.branch == branch)
        .max_by_key(|b| b.version)
}

/// The MiniInstaller in a .NET build for `os`, as Olympus picks it.
pub(crate) fn mini_installer(os: Os) -> &'static str {
    match os {
        Os::Windows if cfg!(target_pointer_width = "32") => "MiniInstaller-win.exe",
        Os::Windows => "MiniInstaller-win64.exe",
        Os::Macos => "MiniInstaller-osx",
        Os::Linux => "MiniInstaller-linux",
    }
}

/// The game's assembly in `path`; see the module's docs.
pub(crate) fn game_assembly(path: &Path) -> Option<PathBuf> {
    let exe = path.join("Celeste.exe");
    let dll = path.join("Celeste.dll");
    if exe.is_file() && is_assembly(&exe) {
        Some(exe)
    } else if dll.is_file() {
        Some(dll)
    } else {
        None
    }
}

fn is_assembly(path: &Path) -> bool {
    fs::read(path).is_ok_and(|bytes| find(&bytes, METADATA).is_some())
}

/// Whether the assembly `bytes` has Everest in it, and its version.
pub(crate) fn installed_in(bytes: &[u8]) -> Installed {
    if find(bytes, EVEREST_NAMESPACE).is_none() {
        return Installed::Missing;
    }
    Installed::Present {
        version: version_in(bytes),
    }
}

/// Everest's version, `1.<build>.0`, from the strings in its assembly
/// `bytes`, where it's in UTF-16 like every string a .NET program has.
fn version_in(bytes: &[u8]) -> Option<String> {
    let start: Vec<u8> = utf16("1.");
    let mut from = 0;
    while let Some(at) = find(&bytes[from..], &start) {
        let at = from + at + start.len();
        from = at;
        let digits: String = bytes[at..]
            .as_chunks::<2>()
            .0
            .iter()
            .take_while(|[c, high]| *high == 0 && c.is_ascii_digit())
            .map(|[c, _]| *c as char)
            .collect();
        let after = at + digits.len() * 2;
        // builds are numbered in the thousands
        if (4..=6).contains(&digits.len()) && bytes[after..].starts_with(&utf16(".0")) {
            return Some(format!("1.{digits}.0"));
        }
    }
    None
}

fn utf16(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn rel(path: &str) -> RelPath {
    RelPath::new(path).expect("Everest's paths are relative")
}
