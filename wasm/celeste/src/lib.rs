//! Celeste support as a WebAssembly extension: the same Everest game setup
//! as the built-in `patchwork-celeste`, written against `patchwork-ext`.
//! It's the second extension ported, to try fetching and game setups
//! across the WebAssembly interface (see docs/design/extensions.md), so it
//! keeps as close to the built-in one as it can; the comments that explain
//! Everest are there.
//!
//! What's different:
//! - The game's assembly is read with `ctx.read`, and patchwork keeps the
//!   status until the files read change, so there's no cache here.
//! - Everest's list is fetched with `patchwork_ext::fetch`, from the hosts
//!   it names in `register`.
//! - The Windows MiniInstaller is always the 64-bit one: the built-in
//!   extension picks by patchwork's own build, which a component can't
//!   see (it's always 32-bit here), and patchwork's Windows builds are
//!   64-bit.

use patchwork_ext::{
    EnvValue, Error, Extension, GameSetup, GameSetupContext, Install, Installed, Os, Registrar,
    RelPath, Result, Run, fetch, tr,
};
use serde::Deserialize;

pub struct Celeste;

impl Extension for Celeste {
    fn id(&self) -> &'static str {
        "celeste"
    }

    fn messages(&self) -> &'static [(&'static str, &'static str)] {
        &[("en-US", include_str!("../locales/en-US/celeste.ftl"))]
    }

    fn register(&self, ext: &mut Registrar) {
        ext.game_setup("everest", Everest)
            .fetches_from("maddie480.ovh")
            .fetches_from("everestapi.github.io");
    }
}

patchwork_ext::export!(Celeste);

/// Everest's builds, newest first.
const VERSIONS: &str = "https://maddie480.ovh/celeste/everest-versions?supportsNativeBuilds=true";
/// The same list, mirrored by the Everest team.
const MIRROR: &str = "https://everestapi.github.io/updatermirror/everest_versions.json";
const DEFAULT_BRANCH: &str = "stable";
const VERSION_AXIS: &str = "everest";
const LOG: &str = "miniinstaller-log.txt";
const BACKUP: &str = "orig";
const EVEREST_NAMESPACE: &[u8] = b"Celeste.Mod\0";
const METADATA: &[u8] = b"BSJB";

pub struct Everest;

impl GameSetup for Everest {
    fn name(&self) -> String {
        "Everest".to_owned()
    }

    fn page(&self) -> Option<String> {
        Some("https://everestapi.github.io/".to_owned())
    }

    fn status(&self, ctx: &GameSetupContext) -> Result<Installed> {
        let Some(bytes) = game_assembly(ctx)? else {
            return Err(Error(tr!("everest-no-game", path = ctx.folder.as_str())));
        };
        Ok(installed_in(&bytes))
    }

    fn plan(&self, ctx: &GameSetupContext, version: Option<&str>) -> Result<Install> {
        if ctx.wine {
            return Err(Error(tr!("everest-wine")));
        }
        let builds = fetch_all()?;
        let build = match version {
            Some(version) => picked(&builds, version)?,
            None => {
                let branch = branch(ctx);
                newest(&builds, branch)
                    .ok_or_else(|| Error(tr!("everest-no-build", branch = branch)))?
            }
        };
        let remove = match self.status(ctx)? {
            Installed::Missing if ctx.exists(BACKUP)? => vec![rel(BACKUP)],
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

    fn versions(&self, ctx: &GameSetupContext) -> Result<Vec<EnvValue>> {
        Ok(versions(&fetch_all()?, branch(ctx)))
    }

    fn is_version(&self, installed: &str, picked: &str) -> bool {
        build_number(installed).is_some_and(|b| Some(b) == build_number(picked))
    }
}

fn branch(ctx: &GameSetupContext) -> &str {
    ctx.config
        .get("branch")
        .and_then(|b| b.as_str())
        .unwrap_or(DEFAULT_BRANCH)
}

fn fetch_all() -> Result<Vec<Build>> {
    match fetch_builds(VERSIONS) {
        Ok(builds) => Ok(builds),
        Err(_) => fetch_builds(MIRROR),
    }
}

fn picked<'a>(builds: &'a [Build], version: &str) -> Result<&'a Build> {
    let number = build_number(version)
        .ok_or_else(|| Error(tr!("everest-bad-version", version = version)))?;
    let build = builds
        .iter()
        .find(|b| b.version == number)
        .ok_or_else(|| Error(tr!("everest-no-such-build", version = version)))?;
    if !build.is_native {
        return Err(Error(tr!(
            "everest-not-native",
            version = build.version_string()
        )));
    }
    Ok(build)
}

fn versions(builds: &[Build], branch: &str) -> Vec<EnvValue> {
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

fn build_number(version: &str) -> Option<u32> {
    let version = version.trim();
    if let Ok(number) = version.parse() {
        return Some(number);
    }
    let rest = version.strip_prefix("1.")?;
    let digits: &str = rest.split(['.', '-']).next()?;
    digits.parse().ok()
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Build {
    version: u32,
    branch: String,
    #[serde(default)]
    is_native: bool,
    main_download: String,
    #[serde(default)]
    main_file_size: Option<u64>,
}

impl Build {
    fn version_string(&self) -> String {
        format!("1.{}.0", self.version)
    }
}

fn fetch_builds(url: &str) -> Result<Vec<Build>> {
    let body = fetch(url)?;
    serde_json::from_slice(&body)
        .map_err(|e| Error(tr!("everest-bad-list", url = url, error = e.to_string())))
}

fn newest<'a>(builds: &'a [Build], branch: &str) -> Option<&'a Build> {
    builds
        .iter()
        .filter(|b| b.is_native && b.branch == branch)
        .max_by_key(|b| b.version)
}

fn mini_installer(os: Os) -> &'static str {
    match os {
        Os::Windows => "MiniInstaller-win64.exe",
        Os::Macos => "MiniInstaller-osx",
        Os::Linux => "MiniInstaller-linux",
    }
}

/// The game's assembly: `Celeste.exe` while it's a .NET program, else
/// `Celeste.dll`.
fn game_assembly(ctx: &GameSetupContext) -> Result<Option<Vec<u8>>> {
    if let Some(exe) = ctx.read("Celeste.exe")?
        && find(&exe, METADATA).is_some()
    {
        return Ok(Some(exe));
    }
    ctx.read("Celeste.dll")
}

fn installed_in(bytes: &[u8]) -> Installed {
    if find(bytes, EVEREST_NAMESPACE).is_none() {
        return Installed::Missing;
    }
    Installed::Present {
        version: version_in(bytes),
    }
}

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
