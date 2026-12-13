//! Starting games, in one of the ways their definitions list (see
//! [`LaunchDefs`]). What's run comes from there, and what runs it from the
//! first of its [`runner`]s that can.
//!
//! By default, a game Steam installed is started through Steam unless it
//! needs another exe or environment variables, which Steam can't be asked
//! for. Wine DLL
//! overrides don't stop that: they're written into the Proton prefix's
//! registry first, the way r2modman does, since Steam's launch can't be
//! given `WINEDLLOVERRIDES`.
//!
//! Otherwise the exe is run directly: as it is on Windows and for native
//! builds, and on other systems through the Proton that Steam last ran it
//! with, or Wine for a prefix of the user's own. Proton is run inside the
//! Steam Linux Runtime container it asks for, as Steam runs it, since
//! newer ones don't work outside it; on NixOS that in turn is run through
//! `steam-run`, which gives it the usual Linux file layout.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::deploy::{DeployState, Os};
use crate::error::IoContext;
use crate::fix::{Blocker, Fix};
use crate::game::{GameDef, LaunchDef, LaunchDefs};
use crate::i18n::or_list;
use crate::locate::{self, SteamInstall};
use crate::patchwork::GameInstall;
use crate::relpath::RelPath;
use crate::running::{Launched, StopCommand};
use crate::settings::{Origin, SettingState};
use crate::{Error, Result, tr};

pub mod dll;
pub mod java;
pub mod runner;

pub use dll::{DllMode, DllOverride};
pub use runner::{Fit, RunContext, Runner, Runners};

/// DLLs that mods put next to a game's exe to be loaded in place of the
/// system's: loaders like BepInEx's (`winhttp`), ReShade and ENB (`dxgi`,
/// `d3d11`, ...), ASI loaders (`dinput8`, `version`) and BG3 Script Extender
/// (`dwrite`). Windows loads them
/// from the game's folder by itself, but Wine prefers its own copies unless
/// told otherwise.
const PROXY_DLLS: &[&str] = &[
    "d3d8",
    "d3d9",
    "d3d10",
    "d3d10core",
    "d3d11",
    "d3d12",
    "dbghelp",
    "dinput",
    "dinput8",
    "dsound",
    "dwrite",
    "dxgi",
    "opengl32",
    "version",
    "winhttp",
    "wininet",
    "winmm",
    "xinput1_3",
    "xinput1_4",
    "xinput9_1_0",
];

/// One way to start a game, as offered to the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchOption {
    pub id: String,
    pub name: String,
    /// Whether it's what's used when the user doesn't pick one.
    pub default: bool,
    /// Why it can't be used right now, if it can't.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unavailable: Option<String>,
}

/// The ways `game`, installed in `install`, can be started: the usual way
/// first, then the definition's others by id. The default is `preferred` (the
/// user's pick) if it can be used, otherwise what the definition says. `exe`
/// is the program the user picked for the usual way, if they did.
pub fn options(
    game: &GameDef,
    install: &Path,
    preferred: Option<&str>,
    exe: Option<&Path>,
) -> Vec<LaunchOption> {
    let usual = game.launch.get(LaunchDefs::GAME);
    let mut options = vec![LaunchOption {
        id: LaunchDefs::GAME.to_owned(),
        name: match usual.is_some_and(|d| d.name.is_some()) {
            true => game.launch_name(LaunchDefs::GAME),
            false => game.name.clone(),
        },
        default: false,
        unavailable: match exe {
            Some(exe) => (!exe.is_file())
                .then(|| tr!("launch-exe-missing", path = exe.display().to_string())),
            None => usual.and_then(|d| missing_exe(d, install)),
        },
    }];
    options.extend(
        game.launch
            .iter()
            .filter(|(id, _)| *id != LaunchDefs::GAME)
            .map(|(id, def)| LaunchOption {
                id: id.to_owned(),
                name: game.launch_name(id),
                default: false,
                unavailable: missing_exe(def, install),
            }),
    );
    let usable = |id: &&str| {
        options
            .iter()
            .any(|o| o.id == *id && o.unavailable.is_none())
    };
    let default = preferred
        .filter(usable)
        .or_else(|| {
            game.launch
                .iter()
                .find(|(_, def)| def.default)
                .map(|(id, _)| id)
                .filter(usable)
        })
        .unwrap_or(LaunchDefs::GAME);
    for option in &mut options {
        option.default = option.id == default;
    }
    options
}

fn missing_exe(def: &LaunchDef, install: &Path) -> Option<String> {
    let exe = def.exe.as_ref()?;
    (!exe.under(install).is_file()).then(|| format!("{exe} isn't in the game's folder"))
}

/// What's known about a game's install that decides how it's started.
#[derive(Debug, Clone)]
pub struct Setup {
    pub os: Os,
    /// The game's folder.
    pub install: PathBuf,
    /// The Steam app it is, if Steam installed it.
    pub steam: Option<SteamInstall>,
    /// The Steam install that has it, which Proton needs.
    pub steam_client: Option<PathBuf>,
    /// The Wine prefix it runs in on systems other than Windows.
    pub prefix: Option<PathBuf>,
    /// The Proton that last ran `prefix`, if Proton made it.
    pub proton: Option<PathBuf>,
    /// The Steam Linux Runtime `proton` runs inside, if it needs one: its
    /// app id, and its folder if it's installed.
    pub runtime: Option<(u32, Option<PathBuf>)>,
    /// What gives programs from outside the system, like Proton's, the
    /// usual Linux file layout, where it doesn't have one (NixOS).
    pub fhs: Option<PathBuf>,
    /// Files patchwork has deployed to the game's folder.
    pub deployed: Vec<RelPath>,
    /// The launch option the user picked, used when none is asked for.
    pub launch: Option<String>,
    /// The program the user picked for the game's usual way of starting,
    /// instead of the one its definition names.
    pub exe: Option<PathBuf>,
    /// The runner the user picked, used instead of the launch's own list.
    pub runner: Option<String>,
    /// The user's settings for runners, by runner id.
    pub runner_settings: BTreeMap<String, toml::Table>,
    /// The user's own Wine DLL overrides, as `WINEDLLOVERRIDES` takes them.
    pub dll_overrides: Option<String>,
}

impl Setup {
    /// Looks at `game` as installed by `install`, with `state` deployed to
    /// it.
    pub fn find(game: &GameDef, install: &GameInstall, state: &DeployState) -> Self {
        let os = Os::current();
        let steam = locate::steam_install(game, &install.path);
        let steam_client = steam
            .as_ref()
            .and_then(|s| locate::steam_client(&s.library));
        let prefix = match (&install.prefix, os) {
            (Some(prefix), _) => Some(prefix.clone()),
            (None, Os::Windows) => None,
            (None, _) => locate::wine_prefix(game, &install.path),
        };
        // only a prefix Proton made can be run by one, chosen or not
        let compat_data = prefix
            .as_deref()
            .filter(|p| p.file_name().is_some_and(|n| n == "pfx"))
            .and_then(Path::parent);
        let proton = compat_data.and_then(|compat_data| {
            setting(&install.runners, runner::PROTON, runner::PROTON_FOLDER)
                .map(PathBuf::from)
                .or_else(|| locate::proton_install(compat_data))
        });
        let runtime = proton
            .as_deref()
            .and_then(locate::proton_runtime_app)
            .map(|app| {
                let path = steam_client
                    .as_deref()
                    .and_then(|client| locate::steam_app_path(client, app));
                (app, path)
            });
        let deployed = state
            .files
            .keys()
            .filter(|dest| dest.root.is_game())
            .map(|dest| dest.path.clone())
            .collect();
        Self {
            os,
            install: install.path.clone(),
            steam,
            steam_client,
            prefix,
            proton,
            runtime,
            fhs: fhs_wrapper(os),
            deployed,
            launch: install.launch.clone(),
            exe: install.exe_path(),
            runner: install.runner.clone(),
            runner_settings: install.runners.clone(),
            dll_overrides: install.dll_overrides.clone(),
        }
    }

    /// A profile's instance at `dir`, for starting a game set up there by a
    /// provisioner, with the user's runner settings for the game from
    /// `install` if it has one.
    pub fn instance(dir: PathBuf, install: Option<&GameInstall>) -> Self {
        let os = Os::current();
        Self {
            os,
            install: dir,
            steam: None,
            steam_client: None,
            prefix: None,
            proton: None,
            runtime: None,
            fhs: fhs_wrapper(os),
            deployed: Vec::new(),
            launch: None,
            exe: None,
            runner: None,
            runner_settings: install.map(|i| i.runners.clone()).unwrap_or_default(),
            dll_overrides: None,
        }
    }

    /// The user's setting `key` for the runner `runner`, if it's text.
    pub fn setting(&self, runner: &str, key: &str) -> Option<&str> {
        setting(&self.runner_settings, runner, key)
    }
}

fn setting<'a>(
    settings: &'a BTreeMap<String, toml::Table>,
    runner: &str,
    key: &str,
) -> Option<&'a str> {
    settings.get(runner)?.get(key)?.as_str()
}

/// `steam-run` on NixOS, whose programs don't use the usual Linux file
/// layout that Steam's own expect.
pub(crate) fn fhs_wrapper(os: Os) -> Option<PathBuf> {
    if os != Os::Linux || !Path::new("/etc/NIXOS").exists() {
        return None;
    }
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join("steam-run"))
        .find(|p| p.is_file())
}

/// A command that starts a game.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Launch {
    /// The [`LaunchOption`] it's for.
    pub option: String,
    pub via: Via,
    pub program: PathBuf,
    pub args: Vec<String>,
    /// Set on top of patchwork's own environment.
    pub env: BTreeMap<String, String>,
    pub cwd: PathBuf,
    /// DLL overrides to make sure are in a Proton prefix's registry first,
    /// for a launch that can't set `WINEDLLOVERRIDES`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prefix_overrides: Option<PrefixOverrides>,
    /// The runner's way of stopping the game, besides ending its
    /// processes, if it has one (see [`crate::running`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop: Option<StopCommand>,
}

/// Wine DLL overrides for a prefix's registry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrefixOverrides {
    /// The folder with `drive_c` and `user.reg` in it.
    pub prefix: PathBuf,
    pub dlls: Vec<DllOverride>,
}

/// What a [`Launch`] runs the game through.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Via {
    /// Steam starts it, the way its Play button does.
    Steam { app: u32 },
    /// The exe is run as it is.
    Direct,
    /// The exe is run by the Proton at `proton`.
    Proton { proton: PathBuf },
    /// The exe is run by Wine, in the prefix the user set.
    Wine { prefix: PathBuf },
    /// The exe is run by a runner defined by data (see [`runner::Template`]).
    Runner { name: String },
    /// A game patchwork set up itself is run with the Java at `java`.
    Java { java: PathBuf },
}

impl fmt::Display for Via {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Via::Steam { app } => write!(f, "Steam (app {app})"),
            Via::Direct => f.write_str("directly"),
            Via::Proton { proton } => write!(f, "Proton at {}", proton.display()),
            Via::Wine { prefix } => write!(f, "Wine in {}", prefix.display()),
            Via::Runner { name } => write!(f, "with {name}"),
            Via::Java { java } => write!(f, "with the Java at {}", java.display()),
        }
    }
}

/// How to start `game` the way `option` says (by id), or the default way,
/// with the first of its runners that can.
pub fn plan(
    game: &GameDef,
    option: Option<&str>,
    setup: &Setup,
    runners: &Runners<'_>,
) -> Result<Launch> {
    let prepared = Prepared::new(game, option, setup)?;
    let ctx = prepared.context(game, setup);
    let ids = match &setup.runner {
        Some(runner) => std::slice::from_ref(runner),
        None => prepared.def.runners.as_slice(),
    };
    runners.pick(ids, &ctx)?.plan(&ctx)
}

/// How to start `game` as a provisioner set it up, in the instance that's
/// `setup`'s install, with the runner its setup says.
pub fn plan_provisioned(
    game: &GameDef,
    setup: &Setup,
    provisioned: java::Provisioned<'_>,
    runners: &Runners<'_>,
) -> Result<Launch> {
    let env = BTreeMap::new();
    let ctx = RunContext {
        game,
        setup,
        option: LaunchDefs::GAME,
        exe: None,
        args: &[],
        env: &env,
        overrides: &[],
        custom: true,
        provisioned: Some(provisioned),
    };
    let ids = [provisioned.launch.runner().to_owned()];
    runners.pick(&ids, &ctx)?.plan(&ctx)
}

/// What's to be run for a launch option, before it's known what runs it.
struct Prepared {
    option: String,
    def: LaunchDef,
    exe: Option<PathBuf>,
    /// Whether `exe` is the user's pick rather than the definition's.
    picked: bool,
    env: BTreeMap<String, String>,
    overrides: Vec<DllOverride>,
}

impl Prepared {
    fn new(game: &GameDef, option: Option<&str>, setup: &Setup) -> Result<Self> {
        let options = options(
            game,
            &setup.install,
            setup.launch.as_deref(),
            setup.exe.as_deref(),
        );
        let chosen = match option {
            Some(id) => options.iter().find(|o| o.id == id).ok_or_else(|| {
                let ids: Vec<&str> = options.iter().map(|o| o.id.as_str()).collect();
                Error::invalid(tr!(
                    "game-no-launch",
                    game = game.name.as_str(),
                    id = id.to_string(),
                    ids = or_list(&ids)
                ))
            })?,
            None => options
                .iter()
                .find(|o| o.default)
                .expect("one option is always the default"),
        };
        if let Some(why) = &chosen.unavailable {
            return Err(Error::invalid(tr!(
                "cant-launch",
                name = chosen.name.as_str(),
                why = why.to_string()
            )));
        }
        let def = game.launch.get(&chosen.id).cloned().unwrap_or_default();

        // the user's pick for the usual way, or what the definition says
        let picked = setup.exe.clone().filter(|_| chosen.id == LaunchDefs::GAME);
        let exe = match &picked {
            Some(picked) => Some(picked.clone()),
            None => definition_exe(game, &def, &setup.install),
        };
        let under_wine = setup.os != Os::Windows
            && exe.as_ref().is_some_and(|e| {
                e.extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
            });
        let overrides = if under_wine {
            // proxy DLLs only count next to an exe in the game's folder,
            // so there are none by one from outside it
            let rel = exe
                .as_ref()
                .and_then(|e| e.strip_prefix(&setup.install).ok())
                .and_then(|e| RelPath::new(&e.to_string_lossy()).ok());
            let deployed = match (&rel, &exe) {
                (None, Some(_)) => &[][..],
                _ => &setup.deployed[..],
            };
            let own = dll::parse_overrides(setup.dll_overrides.as_deref().unwrap_or_default())?;
            dll::merge(dll_overrides(&def, rel.as_ref(), deployed), &own)
        } else {
            Vec::new()
        };
        let mut env = def.env.clone();
        if let Some(steam) = &setup.steam {
            // Without these, a Steam game started outside Steam asks Steam to
            // start it again, the usual way.
            env.insert("SteamAppId".to_owned(), steam.app.to_string());
            env.insert("SteamGameId".to_owned(), steam.app.to_string());
        }
        Ok(Self {
            option: chosen.id.clone(),
            exe,
            picked: picked.is_some(),
            env,
            overrides,
            def,
        })
    }

    fn context<'a>(&'a self, game: &'a GameDef, setup: &'a Setup) -> RunContext<'a> {
        RunContext {
            game,
            setup,
            option: &self.option,
            exe: self.exe.clone(),
            args: &self.def.args,
            env: &self.env,
            overrides: &self.overrides,
            custom: self.picked || self.def.exe.is_some() || !self.def.env.is_empty(),
            provisioned: None,
        }
    }
}

/// A runner, as offered to the user for a game.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunnerChoice {
    pub id: String,
    pub name: String,
    /// Why it can't run the game's default launch option, if it can't.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unavailable: Option<String>,
    pub settings: Vec<SettingState>,
}

/// The runners that can be picked for a game.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunnerChoices {
    /// The id of the runner used if none is picked, if one can be.
    pub automatic: Option<String>,
    /// The one the user picked.
    pub picked: Option<String>,
    pub runners: Vec<RunnerChoice>,
}

/// Every runner there is, and how each would do with `game`'s default launch
/// option, with `also` (runners that are left out unless asked for, like
/// `java`) after them. A runner whose definition is broken is listed with
/// what's wrong.
pub fn runner_choices(
    game: &GameDef,
    setup: &Setup,
    runners: &Runners<'_>,
    also: &[&str],
) -> RunnerChoices {
    let prepared = Prepared::new(game, None, setup);
    let ctx = prepared.as_ref().ok().map(|p| p.context(game, setup));
    let automatic = prepared
        .as_ref()
        .ok()
        .zip(ctx.as_ref())
        .and_then(|(p, ctx)| {
            let runner = runners.pick(&p.def.runners, ctx).ok()?;
            Some(runner.id().to_owned())
        });
    let mut ids = runners.ids();
    ids.extend(
        also.iter()
            .filter(|id| !ids.iter().any(|i| i == *id))
            .map(|id| (*id).to_owned())
            .collect::<Vec<_>>(),
    );
    let choices = ids
        .into_iter()
        .map(|id| {
            let runner = match runners.get(&id) {
                Ok(runner) => runner,
                Err(e) => {
                    return RunnerChoice {
                        name: id.clone(),
                        id,
                        unavailable: Some(e.to_string()),
                        settings: Vec::new(),
                    };
                }
            };
            let unavailable = match (&prepared, &ctx) {
                (Err(e), _) => Some(e.to_string()),
                (_, Some(ctx)) => runner.check(ctx).why().map(str::to_owned),
                (_, None) => None,
            };
            let set = setup.runner_settings.get(&id);
            let settings = runner
                .settings()
                .into_iter()
                .map(|setting| {
                    let value = set.and_then(|t| t.get(setting.spec.key)).cloned();
                    SettingState {
                        origin: value.as_ref().map(|_| Origin::File),
                        value,
                        ..setting
                    }
                })
                .collect();
            RunnerChoice {
                name: runner.name().to_owned(),
                id,
                unavailable,
                settings,
            }
        })
        .collect();
    RunnerChoices {
        automatic,
        picked: setup.runner.clone(),
        runners: choices,
    }
}

/// The id of the [`Launch::option`] that [`plan_tool`] makes.
pub const TOOL: &str = "tool";

/// How to run the tool at `exe`, which can be anywhere, for `game`: the
/// way the game's own exe would be run directly, so a Windows tool runs in
/// the game's Wine prefix and finds it there.
pub fn plan_tool(
    game: &GameDef,
    setup: &Setup,
    exe: &Path,
    args: Vec<String>,
    runners: &Runners<'_>,
) -> Result<Launch> {
    if !exe.is_file() {
        return Err(Error::invalid(tr!(
            "not-a-file",
            path = exe.display().to_string()
        )));
    }
    let env = BTreeMap::new();
    // what the user picked, if it can run tools, which Steam can't
    let ids: Vec<String> = match &setup.runner {
        Some(runner) => std::iter::once(runner.as_str())
            .chain(runner::DEFAULT.iter().copied())
            .map(str::to_owned)
            .collect(),
        None => Vec::new(),
    };
    let ctx = RunContext {
        game,
        setup,
        option: TOOL,
        exe: Some(exe.to_owned()),
        args: &args,
        env: &env,
        overrides: &[],
        custom: true,
        provisioned: None,
    };
    runners.pick(&ids, &ctx)?.plan(&ctx)
}

/// The program `game`'s usual way of starting runs as its definition says,
/// in `install`, if there's one: for the user to see what they'd be
/// replacing with [`Setup::exe`].
pub fn usual_program(game: &GameDef, install: &Path) -> Option<PathBuf> {
    let def = game
        .launch
        .get(LaunchDefs::GAME)
        .cloned()
        .unwrap_or_default();
    definition_exe(game, &def, install)
}

/// The exe `def` runs, in `install`: its own, or else the game's usual one.
fn definition_exe(game: &GameDef, def: &LaunchDef, install: &Path) -> Option<PathBuf> {
    match &def.exe {
        Some(exe) => Some(exe.clone()),
        None => usual_exe(game, install),
    }
    .map(|e| e.under(install))
}

/// The exe the game usually starts with: the first of its definition's
/// `detect.exe` that's in its folder.
fn usual_exe(game: &GameDef, install: &Path) -> Option<RelPath> {
    game.detect
        .exe
        .iter()
        .filter_map(|exe| RelPath::new(exe).ok())
        .find(|exe| exe.under(install).is_file())
}

/// The DLLs Wine should load the game's own copies of: the ones `def`
/// asks for, and [`PROXY_DLLS`] that patchwork deployed next to `exe`.
fn dll_overrides(def: &LaunchDef, exe: Option<&RelPath>, deployed: &[RelPath]) -> Vec<DllOverride> {
    let dir = exe.and_then(RelPath::parent);
    let mut dlls: Vec<DllOverride> = def
        .dll_overrides
        .iter()
        .map(|d| DllOverride::native_first(d))
        .collect();
    for file in deployed {
        let same_dir = match (file.parent(), &dir) {
            (None, None) => true,
            (Some(a), Some(b)) => a.as_str().eq_ignore_ascii_case(b.as_str()),
            _ => false,
        };
        let name = file.file_name().to_ascii_lowercase();
        if let Some(stem) = name.strip_suffix(".dll")
            && same_dir
            && PROXY_DLLS.contains(&stem)
            && !dlls.iter().any(|d| d.dll == stem)
        {
            dlls.push(DllOverride::native_first(stem));
        }
    }
    dlls
}

/// Whether `prefix` is one Proton made, in a `compatdata/<app>` folder.
fn is_proton_prefix(prefix: &Path) -> bool {
    prefix.file_name().is_some_and(|n| n == "pfx")
        && prefix
            .parent()
            .and_then(Path::parent)
            .and_then(Path::file_name)
            .is_some_and(|n| n == "compatdata")
}

/// The program that tells Steam to start a game, and its first arguments.
fn steam_command(os: Os, client: Option<&Path>) -> Result<(PathBuf, Vec<String>)> {
    Ok(match os {
        Os::Windows => {
            let client = client.ok_or_else(|| Error::invalid(tr!("steam-not-found")))?;
            (client.join("steam.exe"), Vec::new())
        }
        Os::Macos => (
            PathBuf::from("open"),
            vec!["-a".to_owned(), "Steam".to_owned(), "--args".to_owned()],
        ),
        Os::Linux => {
            let flatpak = client.is_some_and(|c| {
                c.components()
                    .any(|part| part.as_os_str() == "com.valvesoftware.Steam")
            });
            if flatpak {
                (
                    PathBuf::from("flatpak"),
                    vec!["run".to_owned(), "com.valvesoftware.Steam".to_owned()],
                )
            } else {
                (PathBuf::from("steam"), Vec::new())
            }
        }
    })
}

/// How long [`Launch::spawn`] watches a game start for it failing.
pub const SETTLE: Duration = Duration::from_secs(3);

/// What the last crash report in a log (as Minecraft prints when it
/// crashes, from `---- Minecraft Crash Report ----`) says went wrong: its
/// description and the error, without its stack trace, then the mods it
/// suspects, which Fabric and Forge add. `None` if there's no report.
fn crash_report_excerpt<'a>(
    lines: &[&'a str],
    frame: impl Fn(&str) -> bool,
) -> Option<Vec<&'a str>> {
    let start = lines.iter().rposition(|l| {
        let l = l.trim();
        l.starts_with("---- ") && l.ends_with("Crash Report ----")
    })?;
    let report = &lines[start..];
    let mut excerpt = Vec::new();
    if let Some(at) = report.iter().position(|l| l.starts_with("Description:")) {
        excerpt.push(report[at]);
        excerpt.extend(
            report[at + 1..]
                .iter()
                .skip_while(|l| l.trim().is_empty())
                .take_while(|l| !l.trim().is_empty() && !frame(l)),
        );
    }
    if let Some(at) = report
        .iter()
        .position(|l| l.trim_start().starts_with("Suspected Mod"))
    {
        excerpt.extend(
            report[at..]
                .iter()
                .take_while(|l| !l.trim().is_empty())
                .filter(|l| !frame(l)),
        );
    }
    (!excerpt.is_empty()).then_some(excerpt)
}

/// Where the game said it saved a crash report, the last time it said, as
/// Minecraft does (`#@!@# Game crashed! Crash report saved to: #@!@#
/// <path>`). Only a full path counts: a relative one is the game's, which
/// isn't known here.
pub fn crash_report_path(log: &str) -> Option<PathBuf> {
    log.lines().rev().find_map(|l| {
        let (_, rest) = l.split_once("Crash report saved to:")?;
        let path = PathBuf::from(rest.trim().trim_start_matches("#@!@#").trim());
        path.is_absolute().then_some(path)
    })
}

/// The lines of a game's log that say why it failed: what its last crash
/// report says (see [`crash_report_excerpt`]), or else from the first line
/// that reports an error up to the stack trace after it, or failing that,
/// the last lines. Long lines are cut short.
pub fn log_excerpt(log: &str) -> Vec<String> {
    const MOST: usize = 15;
    const WIDTH: usize = 300;
    let cut = |l: &str| match l.char_indices().nth(WIDTH) {
        Some((i, _)) => format!("{}…", &l[..i]),
        None => l.to_owned(),
    };
    let lines: Vec<&str> = log.lines().map(str::trim_end).collect();
    let frame = |l: &str| {
        let l = l.trim_start();
        l.starts_with("at ") || (l.starts_with("...") && l.ends_with("more"))
    };
    let error = |l: &str| {
        [
            "ERROR",
            "FATAL",
            "Exception",
            "Error:",
            "panicked at",
            "Traceback",
        ]
        .iter()
        .any(|m| l.contains(m))
    };
    if let Some(report) = crash_report_excerpt(&lines, frame) {
        return report.into_iter().take(MOST).map(cut).collect();
    }
    if let Some(first) = lines.iter().position(|l| error(l)) {
        return lines[first..]
            .iter()
            .take_while(|l| !frame(l))
            .filter(|l| !l.is_empty())
            .take(MOST)
            .map(|l| cut(l))
            .collect();
    }
    let start = lines.len().saturating_sub(MOST);
    lines[start..]
        .iter()
        .filter(|l| !l.is_empty())
        .map(|l| cut(l))
        .collect()
}

/// What [`Launch::spawn`] did besides starting the game.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Started {
    /// The DLLs it told the prefix's Wine to load the game's own copies of,
    /// which it hadn't been already.
    pub added_overrides: Vec<String>,
    /// What it started, to find the game by later.
    pub launched: Launched,
}

/// What's in the way of running `game` (by name, or `None` for "the
/// game") through Proton until it's been started from Steam once, which
/// sets up what `what` says (see `steam-once-detail`). Only the user can do
/// that, so it's cleared by trying again afterwards.
/// What to do about `game`, which isn't from Steam, having no Wine prefix
/// (a Steam game's is made by Proton; see [`start_from_steam`]): make one of patchwork's
/// own (see [`crate::Patchwork::make_prefix`]), use Wine's default one if
/// there is one, or choose another.
pub fn no_prefix(game: &GameDef) -> Blocker {
    let name = game.name.as_str();
    let mut fixes = vec![Fix::MakePrefix {
        game: game.id.clone(),
        name: game.name.clone(),
        path: None,
    }];
    if let Some(path) = wine_default_prefix() {
        fixes.push(Fix::SetPrefix {
            game: game.id.clone(),
            path,
        });
    }
    fixes.push(Fix::ChoosePrefix {
        game: game.id.clone(),
    });
    Blocker::with_fixes(
        tr!("prefix-needed-title", game = name),
        tr!("prefix-needed-detail", game = name),
        fixes,
    )
}

/// The prefix Wine uses when it isn't told one, if Wine has made it:
/// `$WINEPREFIX`, or else `~/.wine`.
fn wine_default_prefix() -> Option<PathBuf> {
    let path = match std::env::var_os("WINEPREFIX") {
        Some(p) if !p.is_empty() => PathBuf::from(p),
        _ => directories::BaseDirs::new()?.home_dir().join(".wine"),
    };
    path.join("drive_c").is_dir().then_some(path)
}

pub(crate) fn start_from_steam(game: Option<&str>, what: &str) -> Blocker {
    let named = if game.is_some() { "yes" } else { "no" };
    let game = game.unwrap_or_default();
    Blocker::try_again(
        tr!("steam-once-title", game = game, named = named),
        tr!("steam-once-detail", game = game, named = named, what = what),
    )
}

/// The `user.reg` key that DLL overrides for every program go in.
const DLL_OVERRIDES_KEY: &str = r"[Software\\Wine\\DllOverrides]";

/// Makes sure Wine in `prefix` loads `dlls` as they say, by its
/// `user.reg`, and returns the names of the ones that didn't already. Wine keeps the registry in memory while anything runs in the
/// prefix and writes it back afterwards, so this only sticks while nothing
/// does.
pub fn add_prefix_overrides(prefix: &Path, dlls: &[DllOverride]) -> Result<Vec<String>> {
    let reg = prefix.join("user.reg");
    let text = match std::fs::read_to_string(&reg) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(Error::blocked_by(
                format!(
                    "{} hasn't been set up by Wine yet; start the game from Steam once, then try again",
                    prefix.display()
                ),
                start_from_steam(None, "prefix"),
            ));
        }
        text => text.at(&reg)?,
    };
    let (text, added) = with_overrides(&text, dlls);
    if !added.is_empty() {
        let tmp = prefix.join("user.reg.patchwork");
        std::fs::write(&tmp, text).at(&tmp)?;
        std::fs::rename(&tmp, &reg).at(&reg)?;
    }
    Ok(added)
}

/// `user_reg` with `dlls` overridden, and the names of the ones that weren't
/// already. Patchwork's own (not [`DllOverride::user`]) are left as they
/// are if they already load the native copy first.
fn with_overrides(user_reg: &str, dlls: &[DllOverride]) -> (String, Vec<String>) {
    let mut lines: Vec<String> = user_reg.lines().map(str::to_owned).collect();
    let header = lines.iter().position(|l| {
        l.get(..DLL_OVERRIDES_KEY.len())
            .is_some_and(|h| h.eq_ignore_ascii_case(DLL_OVERRIDES_KEY))
    });
    let mut added = Vec::new();
    let Some(header) = header else {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        if lines.last().is_some_and(|l| !l.is_empty()) {
            lines.push(String::new());
        }
        lines.push(format!("{DLL_OVERRIDES_KEY} {now}"));
        for o in dlls {
            lines.push(format!("\"{}\"=\"{}\"", o.dll, o.mode.registry()));
            added.push(o.dll.clone());
        }
        return (lines.join("\n") + "\n", added);
    };
    // the values go after the header and Wine's `#time=` comment
    let mut insert_at = header + 1;
    while lines.get(insert_at).is_some_and(|l| l.starts_with('#')) {
        insert_at += 1;
    }
    for o in dlls {
        let dll = &o.dll;
        let end = lines[header + 1..]
            .iter()
            .position(|l| l.starts_with('['))
            .map_or(lines.len(), |i| header + 1 + i);
        let name = format!("\"{dll}\"=");
        let existing = lines[header + 1..end]
            .iter()
            .position(|l| l.to_ascii_lowercase().starts_with(&name))
            .map(|i| header + 1 + i);
        let value = format!("{name}\"{}\"", o.mode.registry());
        match existing {
            Some(i) => {
                let current = lines[i][name.len()..]
                    .trim_matches('"')
                    .to_ascii_lowercase();
                let keep = match o.user {
                    true => current == o.mode.registry(),
                    false => current.starts_with('n'),
                };
                if !keep {
                    lines[i] = value;
                    added.push(dll.clone());
                }
            }
            None => {
                lines.insert(insert_at, value);
                added.push(dll.clone());
            }
        }
    }
    (lines.join("\n") + "\n", added)
}

impl Launch {
    /// Starts the game, with what it prints going to `log`, and returns
    /// once it's clear it didn't fail straight away (see [`SETTLE`]). Says
    /// which DLL overrides it had to add to the prefix's registry first.
    pub fn spawn(&self, log: &Path) -> Result<Started> {
        self.spawn_then(log, |_, _| {})
    }

    /// [`Launch::spawn`], calling `exited` with how the game ended and how
    /// long it ran once it does, if that's after [`SETTLE`] (before, it's
    /// `spawn`'s error). A game can still fail while it loads, like
    /// Minecraft with a mod that needs a newer Java.
    pub fn spawn_then(
        &self,
        log: &Path,
        exited: impl FnOnce(ExitStatus, Duration) + Send + 'static,
    ) -> Result<Started> {
        let added_overrides = match &self.prefix_overrides {
            Some(o) => add_prefix_overrides(&o.prefix, &o.dlls)?,
            None => Vec::new(),
        };
        let mut command = self.command(log)?;
        let mut child = command.spawn().at(&self.program)?;
        let since = Instant::now();
        let pid = child.id();
        let started = Started {
            added_overrides,
            launched: Launched {
                pid,
                start: crate::running::start_of(pid),
                boot: crate::running::boot_id(),
                follow: !matches!(self.via, Via::Steam { .. }),
                at: jiff::Timestamp::now(),
                option: self.option.clone(),
                stop: self.stop.clone(),
            },
        };
        while since.elapsed() < SETTLE {
            // Steam's command hands the game to Steam and exits, fine; one
            // that fails this soon is the game, or Proton, not starting
            if let Some(status) = child.try_wait().at(&self.program)? {
                if status.success() {
                    return Ok(started);
                }
                let output = std::fs::read_to_string(log).unwrap_or_default();
                let excerpt = log_excerpt(&output);
                let log = log.display().to_string();
                let status = status.to_string();
                return Err(Error::invalid(if excerpt.is_empty() {
                    tr!("game-didnt-start", status = status, log = log)
                } else {
                    tr!(
                        "game-didnt-start-output",
                        status = status,
                        log = log,
                        output = excerpt.join("\n")
                    )
                }));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        // reaped in the background, so a long-running patchwork doesn't
        // collect finished games
        std::thread::spawn(move || {
            if let Ok(status) = child.wait() {
                exited(status, since.elapsed());
            }
        });
        Ok(started)
    }

    /// Runs it, with what it prints going to `log`, and waits for it to
    /// finish.
    pub fn run(&self, log: &Path) -> Result<ExitStatus> {
        self.command(log)?
            .spawn()
            .at(&self.program)?
            .wait()
            .at(&self.program)
    }

    /// The command that runs it, with what it prints going to `log`.
    fn command(&self, log: &Path) -> Result<Command> {
        if let Some(dir) = log.parent() {
            std::fs::create_dir_all(dir).at(dir)?;
        }
        // an instance that's had nothing deployed to it yet
        std::fs::create_dir_all(&self.cwd).at(&self.cwd)?;
        let out = std::fs::File::create(log).at(log)?;
        let err = out.try_clone().at(log)?;
        // Started by a shell that waits for it, rather than by patchwork,
        // since what gives it the usual Linux file layout (`steam-run`'s
        // bubblewrap) ends along with whatever started it, and patchwork
        // can exit first.
        #[cfg(unix)]
        let mut command = {
            let mut command = Command::new("/bin/sh");
            command
                .args(["-c", r#""$@"; exit $?"#, "sh"])
                .arg(&self.program)
                .args(&self.args);
            command
        };
        #[cfg(not(unix))]
        let mut command = {
            let mut command = Command::new(&self.program);
            command.args(&self.args);
            command
        };
        command
            .envs(&self.env)
            .current_dir(&self.cwd)
            .stdin(Stdio::null())
            .stdout(out)
            .stderr(err);
        // so the game outlives patchwork, and doesn't get its Ctrl-C
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        #[cfg(windows)]
        {
            const DETACHED_PROCESS: u32 = 0x8;
            const CREATE_NEW_PROCESS_GROUP: u32 = 0x200;
            std::os::windows::process::CommandExt::creation_flags(
                &mut command,
                DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP,
            );
        }
        Ok(command)
    }

    /// Whether the game needs Steam to be running already. Games run from
    /// Steam start it themselves.
    pub fn needs_steam(&self) -> bool {
        self.env.contains_key("SteamAppId")
    }
}

impl fmt::Display for Launch {
    /// The command as it could be typed into a shell.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (key, value) in &self.env {
            write!(f, "{key}={} ", quote(value))?;
        }
        write!(f, "{}", quote(&self.program.to_string_lossy()))?;
        for arg in &self.args {
            write!(f, " {}", quote(arg))?;
        }
        Ok(())
    }
}

fn quote(s: &str) -> String {
    let plain = !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./=:,+@%".contains(c));
    if plain {
        s.to_owned()
    } else {
        format!("'{}'", s.replace('\'', r"'\''"))
    }
}

/// Whether Steam looks to be running, where that can be told: on Linux,
/// from the pid it writes to `~/.steam/steam.pid`.
pub fn steam_running() -> Option<bool> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let home = directories::BaseDirs::new()?.home_dir().to_owned();
    let pid = std::fs::read_to_string(home.join(".steam/steam.pid")).ok()?;
    let pid: u32 = pid.trim().parse().ok()?;
    Some(Path::new(&format!("/proc/{pid}")).exists())
}

#[cfg(test)]
mod tests;
