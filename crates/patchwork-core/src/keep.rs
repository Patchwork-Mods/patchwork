//! Keeping a profile up to date in the background: redeploying it whenever
//! what's deployed falls behind (a sync from another PC, the game
//! updating), and, if asked, moving its mods to their newest versions
//! first. It's set per profile, on each computer
//! ([`Patchwork::set_keep_up_to_date`](crate::Patchwork::set_keep_up_to_date)),
//! and done a pass at a time by
//! [`Patchwork::keep_up_to_date_pass`](crate::Patchwork::keep_up_to_date_pass),
//! which the daemon runs now and then and the app while it's open.
//!
//! Nothing's deployed while the game is running ([`running_under`]), and
//! nothing that needs a decision is decided: a file that changed since it
//! was locked, a missing API key or files of the game's own that would be
//! moved stop it, and it says so (see [`KeepOutcome::NeedsYou`]).

use std::path::{Path, PathBuf};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::fix::Blocker;
use crate::paths::Paths;
use crate::tr;

/// How much is done to keep a profile up to date.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeepUpToDate {
    /// Nothing: it's deployed when the user deploys it.
    #[default]
    Off,
    /// Deployed again whenever what's deployed is out of date.
    Deploy,
    /// Its mods that follow the latest version are moved to their newest,
    /// then it's deployed again like [`KeepUpToDate::Deploy`].
    Update,
}

impl KeepUpToDate {
    /// As the CLI takes it.
    pub fn as_str(self) -> &'static str {
        match self {
            KeepUpToDate::Off => "off",
            KeepUpToDate::Deploy => "deploy",
            KeepUpToDate::Update => "update",
        }
    }
}

impl std::str::FromStr for KeepUpToDate {
    type Err = crate::Error;

    fn from_str(s: &str) -> crate::Result<Self> {
        match s {
            "off" => Ok(KeepUpToDate::Off),
            "deploy" => Ok(KeepUpToDate::Deploy),
            "update" => Ok(KeepUpToDate::Update),
            _ => Err(crate::Error::invalid(format!(
                "`{s}` isn't a way to keep a profile up to date: use off, deploy or update"
            ))),
        }
    }
}

/// A mod a pass moved to a newer version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeptUpdate {
    /// `<source>:<id>`.
    pub key: String,
    pub name: String,
    pub from: Option<String>,
    pub to: Option<String>,
}

/// A mod a pass couldn't update, which was left where it was while the
/// rest went ahead.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkippedUpdate {
    /// `<source>:<id>`.
    pub key: String,
    pub name: String,
    /// The version it would have moved to, if its versions could be
    /// fetched.
    pub to: Option<String>,
    /// Why it couldn't.
    pub error: String,
    /// What was in the way, if it's something the user can clear (a
    /// source's missing API key, say).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocker: Option<Blocker>,
}

/// What a pass of [`Patchwork::keep_up_to_date_pass`](crate::Patchwork::keep_up_to_date_pass)
/// came to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum KeepOutcome {
    /// The profile isn't kept up to date.
    Off,
    /// What's deployed is what the profile is.
    UpToDate,
    /// The profile isn't deployed, so there's nothing to keep up to date
    /// until it is.
    NotDeployed,
    /// Another profile (`deployed`, by its label) is deployed where this
    /// one would go, so it's left alone until this one's deployed again.
    Paused { deployed: Option<String> },
    /// The profile has changes to deploy, `updated` among them, but the game
    /// is running (or it couldn't be told that it isn't).
    WaitingForGame { updated: Vec<KeptUpdate> },
    /// It was deployed again, with `updated` moved to newer versions;
    /// `changed` files were placed or taken out.
    Deployed {
        updated: Vec<KeptUpdate>,
        changed: usize,
    },
    /// Something the user has to decide is in the way; nothing was changed
    /// in the game.
    NeedsYou { blocker: Blocker },
    /// Deploying failed partway. It isn't tried again on its own, since
    /// it's not known what's in the way.
    Failed { error: String },
}

impl KeepOutcome {
    /// Whether the user has to do something before it's kept up to date
    /// again.
    pub fn held_back(&self) -> bool {
        matches!(
            self,
            KeepOutcome::NeedsYou { .. } | KeepOutcome::Failed { .. }
        )
    }

    /// What it says about the profile `name`, in a sentence ("Main is up
    /// to date").
    pub fn describe(&self, name: &str) -> String {
        match self {
            KeepOutcome::Off => tr!("keep-off", profile = name),
            KeepOutcome::UpToDate => tr!("keep-up-to-date", profile = name),
            KeepOutcome::NotDeployed => tr!("keep-not-deployed", profile = name),
            KeepOutcome::Paused {
                deployed: Some(other),
            } => tr!("keep-paused", profile = name, other = other.as_str()),
            KeepOutcome::Paused { deployed: None } => {
                tr!("keep-paused-another", profile = name)
            }
            KeepOutcome::WaitingForGame { updated } => {
                tr!("keep-waiting", profile = name, count = updated.len())
            }
            KeepOutcome::Deployed { updated, .. } => {
                tr!("keep-deployed", profile = name, count = updated.len())
            }
            KeepOutcome::NeedsYou { blocker } => tr!(
                "keep-needs-you",
                profile = name,
                title = blocker.title.as_str()
            ),
            KeepOutcome::Failed { error } => {
                tr!(
                    "keep-deploy-failed-profile",
                    profile = name,
                    error = error.as_str()
                )
            }
        }
    }
}

/// What the last pass for a profile came to, kept in its state as
/// `keep.json` so it can be shown without running one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeepRecord {
    /// When the last pass ran.
    pub checked: Timestamp,
    pub outcome: KeepOutcome,
    /// When a pass last deployed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_change: Option<Timestamp>,
    /// What the last pass that deployed it updated.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub last_updated: Vec<KeptUpdate>,
    /// The mods the last pass that looked for updates couldn't update.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<SkippedUpdate>,
    /// An update to the game the last pass left to the user, since some of
    /// the profile's mods have nothing that fits it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held_game: Option<HeldGameUpdate>,
}

/// An update to the game a pass left to the user (see
/// [`KeepRecord::held_game`]), which later passes don't look into again
/// until [`HeldGameUpdate::TTL`] has passed, since that resolves every mod.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeldGameUpdate {
    /// The version of the game it's for.
    pub version: String,
    /// When it was looked into.
    pub planned: Timestamp,
}

impl HeldGameUpdate {
    /// How long until it's looked into again, in case the mods that didn't
    /// fit have versions that do by then.
    pub const TTL: jiff::SignedDuration = jiff::SignedDuration::from_hours(6);
}

/// Whether any profile is kept up to date on this machine, going by the
/// profiles' local settings without opening patchwork, for the daemon to
/// tell whether it has anything to do.
pub fn anything_kept(paths: &Paths) -> bool {
    #[derive(Deserialize)]
    struct Kept {
        keep: Option<KeepUpToDate>,
    }
    let Ok(entries) = std::fs::read_dir(paths.profile_state()) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let file = entry.path().join("settings.toml");
        std::fs::read_to_string(file)
            .ok()
            .and_then(|text| toml::from_str::<Kept>(&text).ok())
            .and_then(|k| k.keep)
            .is_some_and(|k| k != KeepUpToDate::Off)
    })
}

/// Whether any of this user's processes is running from inside one of
/// `roots` (its program is there, its working folder is, or it was started
/// with a path there, as Wine and Proton games are), other than patchwork
/// itself. `None` when that can't be told, which callers should take as
/// running.
pub fn running_under(roots: &[PathBuf]) -> Option<bool> {
    let roots = with_canonical(roots);
    if roots.is_empty() {
        return Some(false);
    }
    imp::running_under(&roots)
}

/// `roots` and, where it's different, where each really is, since a
/// process's program and folder are given with links resolved.
fn with_canonical(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut all = Vec::new();
    for root in roots {
        if root.as_os_str().is_empty() {
            continue;
        }
        all.push(root.clone());
        if let Ok(real) = std::fs::canonicalize(root)
            && real != *root
        {
            all.push(real);
        }
    }
    all
}

/// Whether `path` is one of `roots` or in one.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn is_under(path: &Path, roots: &[PathBuf]) -> bool {
    roots.iter().any(|root| path.starts_with(root))
}

/// The path a command-line argument names, if it's an absolute one: as it
/// is, or a Wine path on drive Z: (the root of the Unix filesystem), which
/// is how Proton starts games.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn arg_path(arg: &str) -> Option<PathBuf> {
    let arg = arg.trim_matches('"');
    if arg.starts_with('/') {
        return Some(PathBuf::from(arg));
    }
    let rest = arg
        .strip_prefix("Z:\\")
        .or_else(|| arg.strip_prefix("z:\\"))?;
    Some(PathBuf::from(format!("/{}", rest.replace('\\', "/"))))
}

#[cfg(target_os = "linux")]
mod imp {
    use std::fs;
    use std::os::unix::fs::MetadataExt;
    use std::path::{Path, PathBuf};

    use super::{arg_path, is_under};

    pub(super) fn running_under(roots: &[PathBuf]) -> Option<bool> {
        let uid = fs::metadata("/proc/self").ok()?.uid();
        scan(Path::new("/proc"), roots, std::process::id(), uid)
    }

    /// Looks through `proc` (a `/proc`) for a process of `uid`'s other than
    /// `own` running from inside `roots`.
    pub(super) fn scan(proc: &Path, roots: &[PathBuf], own: u32, uid: u32) -> Option<bool> {
        let entries = fs::read_dir(proc).ok()?;
        for entry in entries.flatten() {
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|n| n.parse::<u32>().ok())
            else {
                continue;
            };
            if pid == own {
                continue;
            }
            let dir = entry.path();
            // gone since, or someone else's
            match fs::metadata(&dir) {
                Ok(meta) if meta.uid() == uid => {}
                _ => continue,
            }
            let linked = ["exe", "cwd"]
                .iter()
                .filter_map(|l| fs::read_link(dir.join(l)).ok())
                .any(|p| is_under(&p, roots));
            if linked {
                return Some(true);
            }
            let Ok(cmdline) = fs::read(dir.join("cmdline")) else {
                continue;
            };
            let named = cmdline
                .split(|b| *b == 0)
                .filter_map(|arg| std::str::from_utf8(arg).ok())
                .filter_map(arg_path)
                .any(|p| is_under(&p, roots));
            if named {
                return Some(true);
            }
        }
        Some(false)
    }
}

#[cfg(all(unix, not(target_os = "linux")))]
mod imp {
    use std::path::PathBuf;
    use std::process::Command;

    /// Goes by `ps`, which lists each of this user's processes with its
    /// program and arguments: one naming something inside a root counts.
    pub(super) fn running_under(roots: &[PathBuf]) -> Option<bool> {
        let own = std::process::id().to_string();
        let out = Command::new("ps")
            .args(["-x", "-ww", "-o", "pid=,args="])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let inside: Vec<String> = roots
            .iter()
            .map(|r| format!("{}/", r.display().to_string().trim_end_matches('/')))
            .collect();
        Some(text.lines().any(|line| {
            let line = line.trim_start();
            let (pid, args) = line.split_once(' ').unwrap_or((line, ""));
            pid != own && inside.iter().any(|root| args.contains(root.as_str()))
        }))
    }
}

#[cfg(windows)]
mod imp {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::path::PathBuf;

    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    };

    /// Goes by each process's program. Processes that can't be looked at
    /// (another user's, mostly) are skipped.
    pub(super) fn running_under(roots: &[PathBuf]) -> Option<bool> {
        let roots: Vec<String> = roots.iter().map(|r| folded(&r.to_string_lossy())).collect();
        let own = std::process::id();
        // SAFETY: the snapshot is closed below, and each entry is read with
        // its size set as the API asks.
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snapshot == INVALID_HANDLE_VALUE {
                return None;
            }
            let mut entry = PROCESSENTRY32W {
                dwSize: size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            let mut found = false;
            let mut more = Process32FirstW(snapshot, &mut entry) != 0;
            while more {
                let pid = entry.th32ProcessID;
                if pid != own
                    && pid != 0
                    && let Some(image) = image_of(pid)
                {
                    let image = folded(&image.to_string_lossy());
                    if roots.iter().any(|r| within(&image, r)) {
                        found = true;
                        break;
                    }
                }
                more = Process32NextW(snapshot, &mut entry) != 0;
            }
            CloseHandle(snapshot);
            Some(found)
        }
    }

    /// The full path of process `pid`'s program, if it can be looked at.
    fn image_of(pid: u32) -> Option<OsString> {
        // SAFETY: the handle is closed before returning, and the buffer's
        // size is passed with it.
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if process.is_null() {
                return None;
            }
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            let ok =
                QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len)
                    != 0;
            CloseHandle(process);
            ok.then(|| OsString::from_wide(&buf[..len as usize]))
        }
    }

    /// A path as Windows compares them: without case, with one kind of
    /// separator and none at the end.
    fn folded(path: &str) -> String {
        path.replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase()
    }

    fn within(path: &str, root: &str) -> bool {
        path == root
            || path
                .strip_prefix(root)
                .is_some_and(|rest| rest.starts_with('\\'))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wine_paths_on_drive_z_are_unix_paths() {
        assert_eq!(
            arg_path("Z:\\home\\me\\Games\\Foo\\foo.exe"),
            Some(PathBuf::from("/home/me/Games/Foo/foo.exe"))
        );
        assert_eq!(
            arg_path("/usr/bin/foo"),
            Some(PathBuf::from("/usr/bin/foo"))
        );
        assert_eq!(arg_path("C:\\windows\\foo.exe"), None);
        assert_eq!(arg_path("--flag"), None);
    }

    #[test]
    fn levels_read_as_the_cli_writes_them() {
        for level in [
            KeepUpToDate::Off,
            KeepUpToDate::Deploy,
            KeepUpToDate::Update,
        ] {
            assert_eq!(level.as_str().parse::<KeepUpToDate>().unwrap(), level);
        }
        assert!("sometimes".parse::<KeepUpToDate>().is_err());
    }

    /// A process started in the game's folder counts as the game running,
    /// until it's gone.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_process_in_the_game_folder_is_the_game_running() {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("game");
        std::fs::create_dir_all(&game).unwrap();
        let roots = [game.clone()];
        let elsewhere = [tmp.path().join("elsewhere")];
        assert_eq!(running_under(&roots), Some(false));
        let mut child = std::process::Command::new("sleep")
            .arg("30")
            .current_dir(&game)
            .spawn()
            .unwrap();
        assert_eq!(running_under(&roots), Some(true));
        assert_eq!(running_under(&elsewhere), Some(false));
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(running_under(&roots), Some(false));
    }

    /// Proton starts games with their path on drive Z:.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_wine_path_to_the_game_is_the_game_running() {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("game");
        std::fs::create_dir_all(&game).unwrap();
        let wine = format!("Z:{}", game.join("game.exe").display()).replace('/', "\\");
        let mut child = std::process::Command::new("sh")
            .args(["-c", "sleep 30; true", &wine])
            .spawn()
            .unwrap();
        assert_eq!(running_under(&[game]), Some(true));
        child.kill().unwrap();
        child.wait().unwrap();
    }
}
