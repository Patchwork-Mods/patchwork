//! Telling whether a game is running, and stopping it.
//!
//! A game's processes are found by where they run from, so a game started
//! outside patchwork (from Steam, say) is found too: a process whose
//! program is in the game's folder, or that was started with a program
//! there (as Wine and Proton start Windows games, with a path on drive Z:,
//! or on C: in a prefix of the user's own), is the game, along with
//! everything it started. One that only has its working folder or some
//! other file there (a terminal or an editor) only counts as using the
//! game's files: it's never stopped.
//!
//! A game patchwork started is also followed by the process it started
//! ([`Launched`]): on Unix that's a process group, which catches what the
//! game starts that doesn't run from its folder (Minecraft's Java).
//!
//! Stopping runs the runner's own way to stop it first, if it has one
//! ([`StopCommand`], like `wineserver -k`), then asks each of the game's
//! processes to end, and ends the ones still there after a while. A
//! Windows game under Wine ends straight away either way, so anything it
//! hasn't saved is lost.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// Where a game's processes run from.
#[derive(Debug, Clone, Default)]
pub struct Look {
    /// The game's folders: its install, or a profile's instance.
    pub roots: Vec<PathBuf>,
    /// The Wine prefix of the user's own it runs in, if it does, for
    /// programs started from drive C:.
    pub prefix: Option<PathBuf>,
    /// How patchwork started it, if it did.
    pub launched: Option<Launched>,
}

/// A game patchwork started: the process it started, so it can be told
/// apart from a later one given the same id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Launched {
    pub pid: u32,
    /// When it started, as the system counts it, where that can be told.
    /// Without it, the process isn't followed: its id may be another's by
    /// now.
    pub start: Option<u64>,
    /// Which time the computer was started that it ran in, where the start
    /// above counts from then (Linux's boot id), so a process with the same
    /// id and start after a restart isn't taken for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub boot: Option<String>,
    /// Whether what it starts is the game. Not for Steam's command, which
    /// can become the Steam client itself.
    pub follow: bool,
    pub at: Timestamp,
    /// The launch option it was started with.
    pub option: String,
    /// The runner's way of stopping it, if it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop: Option<StopCommand>,
}

/// A command that stops a game, run before its processes are ended, like
/// `wineserver -k` for a game run by Wine. Planned by the runner along with
/// the game's [`crate::launch::Launch`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StopCommand {
    pub program: PathBuf,
    pub args: Vec<String>,
    /// Set on top of patchwork's own environment.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
}

/// One of a game's processes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameProcess {
    pub pid: u32,
    pub name: String,
}

/// What [`find`] found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found {
    /// The game's processes, and what they started.
    pub game: Vec<GameProcess>,
    /// How many others are using the game's files (see the module's
    /// docs), which aren't the game.
    pub others: usize,
    /// Whether the process patchwork started it with is still there.
    pub launched: bool,
}

impl Found {
    /// Whether anything at all runs from the game's folders.
    pub fn anything(&self) -> bool {
        !self.game.is_empty() || self.others > 0
    }
}

/// The game's processes, and how many others use its files, other than
/// patchwork's own. `None` when that can't be told.
pub fn find(look: &Look) -> Option<Found> {
    let procs = imp::processes()?;
    let look = Look {
        roots: with_canonical(&look.roots),
        // started before the computer was last started, so it's over
        launched: look
            .launched
            .clone()
            .filter(|l| l.boot.is_none() || l.boot == boot_id()),
        ..look.clone()
    };
    Some(sort(&procs, &look, std::process::id()))
}

/// Whether any of this user's processes is running from inside one of
/// `roots` (its program is there, its working folder is, or it was started
/// with a path there), other than patchwork itself. `None` when that can't
/// be told, which callers should take as running.
pub fn running_under(roots: &[PathBuf]) -> Option<bool> {
    if roots.iter().all(|r| r.as_os_str().is_empty()) {
        return Some(false);
    }
    let look = Look {
        roots: roots.to_vec(),
        ..Look::default()
    };
    find(&look).map(|f| f.anything())
}

/// How [`stop`] went.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stopped {
    /// How many of the game's processes there were.
    pub were: usize,
    /// Those still there at the end.
    pub left: Vec<GameProcess>,
}

/// How long the game's given to end once it's asked to, before it's made
/// to.
pub const PATIENCE: Duration = Duration::from_secs(5);

/// Stops the game: runs `command` first if there is one, then asks each of
/// its processes to end, and ends those still there after `patience`.
/// `None` when what's running can't be told.
pub fn stop(look: &Look, command: Option<&StopCommand>, patience: Duration) -> Option<Stopped> {
    let found = find(look)?;
    let were = found.game.len();
    if were == 0 {
        return Some(Stopped::default());
    }
    if let Some(command) = command {
        run_stop_command(command);
    }
    let mut left = find(look)?.game;
    for p in &left {
        imp::end(p.pid, false);
    }
    let since = Instant::now();
    while !left.is_empty() && since.elapsed() < patience {
        std::thread::sleep(Duration::from_millis(200));
        left = find(look)?.game;
    }
    if !left.is_empty() {
        for p in &left {
            imp::end(p.pid, true);
        }
        let since = Instant::now();
        while !left.is_empty() && since.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(100));
            left = find(look)?.game;
        }
    }
    Some(Stopped { were, left })
}

/// Runs `command`, giving up on it after a while: the game's processes are
/// ended after it anyway.
fn run_stop_command(command: &StopCommand) {
    let child = Command::new(&command.program)
        .args(&command.args)
        .envs(&command.env)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = child else {
        return;
    };
    let since = Instant::now();
    while since.elapsed() < Duration::from_secs(10) {
        if !matches!(child.try_wait(), Ok(None)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// When process `pid` started, as [`Launched::start`] keeps it.
pub fn start_of(pid: u32) -> Option<u64> {
    imp::start_of(pid)
}

/// Which time the computer was started this is, as [`Launched::boot`]
/// keeps it, where process start times count from that.
pub fn boot_id() -> Option<String> {
    imp::boot_id()
}

/// One of the user's processes, as the system lists it.
#[derive(Debug, Clone, Default)]
pub(crate) struct Proc {
    pid: u32,
    parent: u32,
    /// Its process group, on Unix.
    group: Option<u32>,
    start: Option<u64>,
    name: String,
    exe: Option<PathBuf>,
    cwd: Option<PathBuf>,
    args: Vec<String>,
    /// The whole command line, where it can't be split into arguments
    /// (macOS's `ps`).
    line: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Game,
    /// Only using the game's files.
    Other,
}

/// What `procs` are to the game `look` says how to find, leaving `own` (and
/// what started it) out.
fn sort(procs: &[Proc], look: &Look, own: u32) -> Found {
    let by_pid: BTreeMap<u32, &Proc> = procs.iter().map(|p| (p.pid, p)).collect();
    // patchwork, and whatever it was started from, are never the game
    let mut spared = BTreeSet::from([own, 0]);
    let mut at = own;
    while let Some(p) = by_pid.get(&at)
        && spared.insert(p.parent)
    {
        at = p.parent;
    }
    let leader = look
        .launched
        .as_ref()
        .filter(|l| l.follow)
        .and_then(|l| {
            by_pid
                .get(&l.pid)
                .filter(|p| l.start.is_some() && p.start == l.start)
        })
        .map(|p| p.pid);
    let mut game = BTreeSet::new();
    let mut others = BTreeSet::new();
    for p in procs {
        if spared.contains(&p.pid) {
            continue;
        }
        if leader.is_some_and(|l| p.pid == l || p.group == Some(l)) {
            game.insert(p.pid);
            continue;
        }
        match classify(p, look) {
            Some(Kind::Game) => {
                game.insert(p.pid);
            }
            Some(Kind::Other) => {
                others.insert(p.pid);
            }
            None => {}
        }
    }
    // and everything they started
    let mut children: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for p in procs {
        children.entry(p.parent).or_default().push(p.pid);
    }
    let mut stack: Vec<u32> = game.iter().copied().collect();
    while let Some(pid) = stack.pop() {
        for &child in children.get(&pid).into_iter().flatten() {
            if !spared.contains(&child) && game.insert(child) {
                stack.push(child);
            }
        }
    }
    Found {
        game: game
            .iter()
            .map(|pid| GameProcess {
                pid: *pid,
                name: by_pid[pid].name.clone(),
            })
            .collect(),
        others: others.difference(&game).count(),
        launched: leader.is_some(),
    }
}

/// Whether `p` is the game, or only uses its files, if either.
fn classify(p: &Proc, look: &Look) -> Option<Kind> {
    let roots = &look.roots;
    if p.exe.as_deref().is_some_and(|e| is_under(e, roots)) {
        return Some(Kind::Game);
    }
    let mut other = p.cwd.as_deref().is_some_and(|c| is_under(c, roots));
    for (i, arg) in p.args.iter().enumerate() {
        let Some(path) = arg_path(arg, look.prefix.as_deref()) else {
            continue;
        };
        if !is_under(&path, roots) {
            continue;
        }
        // what it runs, rather than a file it opens
        if i == 0 || runs(&path) {
            return Some(Kind::Game);
        }
        other = true;
    }
    if let Some(line) = &p.line {
        other |= roots.iter().any(|root| {
            let root = format!("{}/", root.display().to_string().trim_end_matches('/'));
            line.contains(&root)
        });
    }
    other.then_some(Kind::Other)
}

/// Whether `path` is a program: a Windows one, a Java one, or a file that
/// can be run.
fn runs(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    if matches!(ext.as_deref(), Some("exe" | "bat" | "cmd" | "jar")) {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    false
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
fn is_under(path: &Path, roots: &[PathBuf]) -> bool {
    #[cfg(windows)]
    {
        let path = folded(&path.to_string_lossy());
        roots.iter().any(|root| {
            let root = folded(&root.to_string_lossy());
            path == root
                || path
                    .strip_prefix(&root)
                    .is_some_and(|rest| rest.starts_with('\\'))
        })
    }
    #[cfg(not(windows))]
    roots.iter().any(|root| path.starts_with(root))
}

/// A path as Windows compares them: without case, with one kind of
/// separator and none at the end.
#[cfg(windows)]
fn folded(path: &str) -> String {
    path.replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

/// The path a command-line argument names, if it's an absolute one: as it
/// is, or a Wine path on drive Z: (the root of the Unix filesystem), which
/// is how Proton starts games, or on drive C: of `prefix`.
fn arg_path(arg: &str, prefix: Option<&Path>) -> Option<PathBuf> {
    let arg = arg.trim_matches('"');
    if arg.starts_with('/') {
        return Some(PathBuf::from(arg));
    }
    let wine = |rest: &str| rest.replace('\\', "/");
    if let Some(rest) = arg
        .strip_prefix("Z:\\")
        .or_else(|| arg.strip_prefix("z:\\"))
    {
        return Some(PathBuf::from(format!("/{}", wine(rest))));
    }
    let rest = arg
        .strip_prefix("C:\\")
        .or_else(|| arg.strip_prefix("c:\\"))?;
    Some(prefix?.join("drive_c").join(wine(rest)))
}

#[cfg(target_os = "linux")]
mod imp {
    use std::fs;
    use std::os::unix::fs::MetadataExt;
    use std::path::Path;

    use super::Proc;

    pub(super) fn processes() -> Option<Vec<Proc>> {
        let uid = fs::metadata("/proc/self").ok()?.uid();
        list(Path::new("/proc"), uid)
    }

    /// `uid`'s processes in `proc` (a `/proc`), leaving out ones that have
    /// ended and not been collected yet.
    pub(super) fn list(proc: &Path, uid: u32) -> Option<Vec<Proc>> {
        let entries = fs::read_dir(proc).ok()?;
        let mut procs = Vec::new();
        for entry in entries.flatten() {
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|n| n.parse::<u32>().ok())
            else {
                continue;
            };
            let dir = entry.path();
            // gone since, or someone else's
            match fs::metadata(&dir) {
                Ok(meta) if meta.uid() == uid => {}
                _ => continue,
            }
            let Some(stat) = stat(&dir) else {
                continue;
            };
            if stat.state == 'Z' {
                continue;
            }
            let args = fs::read(dir.join("cmdline"))
                .map(|cmdline| {
                    cmdline
                        .split(|b| *b == 0)
                        .filter(|arg| !arg.is_empty())
                        .map(|arg| String::from_utf8_lossy(arg).into_owned())
                        .collect()
                })
                .unwrap_or_default();
            procs.push(Proc {
                pid,
                parent: stat.parent,
                group: Some(stat.group),
                start: Some(stat.start),
                name: stat.name,
                exe: fs::read_link(dir.join("exe")).ok(),
                cwd: fs::read_link(dir.join("cwd")).ok(),
                args,
                line: None,
            });
        }
        Some(procs)
    }

    struct Stat {
        name: String,
        state: char,
        parent: u32,
        group: u32,
        start: u64,
    }

    /// What `/proc/<pid>/stat` says. The name is in brackets and can
    /// have anything in it, so the rest is read from after the last `)`.
    fn stat(dir: &Path) -> Option<Stat> {
        let text = fs::read_to_string(dir.join("stat")).ok()?;
        let open = text.find('(')?;
        let close = text.rfind(')')?;
        let name = text.get(open + 1..close)?.to_owned();
        let fields: Vec<&str> = text.get(close + 1..)?.split_whitespace().collect();
        Some(Stat {
            name,
            state: fields.first()?.chars().next()?,
            parent: fields.get(1)?.parse().ok()?,
            group: fields.get(2)?.parse().ok()?,
            // field 22 of the whole line
            start: fields.get(19)?.parse().ok()?,
        })
    }

    pub(super) fn start_of(pid: u32) -> Option<u64> {
        stat(&Path::new("/proc").join(pid.to_string())).map(|s| s.start)
    }

    /// Start times are counted from when the computer started.
    pub(super) fn boot_id() -> Option<String> {
        let id = fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?;
        Some(id.trim().to_owned()).filter(|id| !id.is_empty())
    }

    pub(super) fn end(pid: u32, now: bool) {
        super::unix_end(pid, now);
    }
}

#[cfg(unix)]
fn unix_end(pid: u32, now: bool) {
    let Ok(pid) = i32::try_from(pid) else {
        return;
    };
    let signal = if now { libc::SIGKILL } else { libc::SIGTERM };
    // SAFETY: kill has no memory-safety preconditions; a pid that's gone
    // just fails.
    unsafe {
        libc::kill(pid, signal);
    }
}

#[cfg(all(unix, not(target_os = "linux")))]
mod imp {
    use std::path::PathBuf;
    use std::process::Command;

    use super::Proc;

    /// Goes by `ps`, which lists each of this user's processes with its
    /// program and, separately, its whole command line.
    pub(super) fn processes() -> Option<Vec<Proc>> {
        let out = Command::new("ps")
            .args(["-x", "-ww", "-o", "pid=,ppid=,pgid=,args="])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let mut procs = Vec::new();
        for line in text.lines() {
            let mut rest = line.trim_start();
            let mut numbers = [0u32; 3];
            for n in &mut numbers {
                let (first, after) = rest.split_once(' ').unwrap_or((rest, ""));
                *n = first.parse().ok()?;
                rest = after.trim_start();
            }
            let [pid, parent, group] = numbers;
            let program = rest.split(' ').next().unwrap_or_default();
            procs.push(Proc {
                pid,
                parent,
                group: Some(group),
                start: start_of(pid),
                name: program.rsplit('/').next().unwrap_or(program).to_owned(),
                exe: program.starts_with('/').then(|| PathBuf::from(program)),
                cwd: None,
                args: Vec::new(),
                line: Some(rest.to_owned()),
            });
        }
        Some(procs)
    }

    /// In microseconds since 1970, so it's never another process's after a
    /// restart.
    #[cfg(target_os = "macos")]
    pub(super) fn start_of(pid: u32) -> Option<u64> {
        let pid = i32::try_from(pid).ok()?;
        // SAFETY: proc_bsdinfo is plain data, and its size is passed along
        // with it, so proc_pidinfo writes no more than that.
        let info = unsafe {
            let mut info: libc::proc_bsdinfo = std::mem::zeroed();
            let size = size_of::<libc::proc_bsdinfo>() as libc::c_int;
            let written =
                libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size);
            if written != size {
                return None;
            }
            info
        };
        Some(info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec)
    }

    /// Not known on the BSDs, so a launch isn't followed there.
    #[cfg(not(target_os = "macos"))]
    pub(super) fn start_of(_pid: u32) -> Option<u64> {
        None
    }

    /// Start times are since 1970 (on macOS), not since the computer
    /// started.
    pub(super) fn boot_id() -> Option<String> {
        None
    }

    pub(super) fn end(pid: u32, now: bool) {
        super::unix_end(pid, now);
    }
}

#[cfg(windows)]
mod imp {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::path::PathBuf;

    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        PROCESS_TERMINATE, QueryFullProcessImageNameW, TerminateProcess,
    };

    use super::Proc;

    /// Goes by each process's program. Processes that can't be looked at
    /// (another user's, mostly) are left out.
    pub(super) fn processes() -> Option<Vec<Proc>> {
        let mut procs = Vec::new();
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
            let mut more = Process32FirstW(snapshot, &mut entry) != 0;
            while more {
                let pid = entry.th32ProcessID;
                if pid != 0
                    && let Some(image) = image_of(pid)
                {
                    let exe = PathBuf::from(image);
                    procs.push(Proc {
                        pid,
                        parent: entry.th32ParentProcessID,
                        group: None,
                        start: start_of(pid),
                        name: exe
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default(),
                        exe: Some(exe),
                        cwd: None,
                        args: Vec::new(),
                        line: None,
                    });
                }
                more = Process32NextW(snapshot, &mut entry) != 0;
            }
            CloseHandle(snapshot);
        }
        Some(procs)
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

    pub(super) fn start_of(pid: u32) -> Option<u64> {
        // SAFETY: the handle is closed before returning, and each time is
        // written to a FILETIME of its own.
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if process.is_null() {
                return None;
            }
            let mut times = [FILETIME::default(); 4];
            let [created, exited, kernel, user] = &mut times;
            let ok = GetProcessTimes(process, created, exited, kernel, user) != 0;
            CloseHandle(process);
            ok.then(|| (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime))
        }
    }

    /// Start times are since 1601, not since the computer started.
    pub(super) fn boot_id() -> Option<String> {
        None
    }

    /// Windows has no asking a process to end that a game would heed, so
    /// it's always ended straight away.
    pub(super) fn end(pid: u32, _now: bool) {
        // SAFETY: the handle is closed before returning.
        unsafe {
            let process = OpenProcess(PROCESS_TERMINATE, 0, pid);
            if process.is_null() {
                return;
            }
            TerminateProcess(process, 1);
            CloseHandle(process);
        }
    }
}

#[cfg(test)]
mod tests;
