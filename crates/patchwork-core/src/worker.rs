//! Work done in a helper process: a fresh copy of the running program,
//! started for one job and gone once it's done.
//!
//! For work that holds on to memory it can't give back, or that might run
//! out of it: converting Hitman's entities fills a table in a library that
//! never empties, so a long deploy ran the whole program out of memory.
//! When a helper exits, the system takes back everything it had, and if one
//! is killed for running out, only its job fails.
//!
//! A frontend serves workers by calling [`serve`] first thing in `main`. In
//! a program that hasn't, such as a test, [`run`] says there's no helper,
//! and the caller does the work itself.

use std::ffi::OsStr;
use std::io::{Read, Write};
use std::process::{Command, ExitCode, ExitStatus, Stdio};
use std::sync::OnceLock;
use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration;

use crate::cancel::Cancel;

/// A kind of job helpers can do: `run` turns the bytes [`run`] was given
/// into the bytes it gives back.
#[derive(Clone, Copy)]
pub struct Worker {
    /// Unique among workers, such as `smf-convert`.
    pub name: &'static str,
    pub run: fn(Vec<u8>) -> Result<Vec<u8>, String>,
}

/// Set in a helper's environment to the worker it's started for.
const ENV: &str = "PATCHWORK_WORKER";

/// The workers this program serves, once [`serve`] has been called.
static SERVED: OnceLock<Vec<&'static str>> = OnceLock::new();

/// To be called first thing in a frontend's `main`, before anything else
/// starts (it reads and changes the environment). In a helper, does its job
/// and gives the code to exit with; otherwise notes that `workers` can be
/// [`run`] and gives `None`, for `main` to go on as usual.
pub fn serve(workers: &[Worker]) -> Option<ExitCode> {
    let Some(name) = std::env::var_os(ENV) else {
        let _ = SERVED.set(workers.iter().map(|w| w.name).collect());
        return None;
    };
    // SAFETY: called before anything else runs, so before any other thread
    // could read the environment. Removed so programs the job starts aren't
    // taken for helpers.
    unsafe { std::env::remove_var(ENV) };
    // If the system runs out of memory, a helper is what should go: its
    // job fails, and the program that started it says so.
    #[cfg(target_os = "linux")]
    let _ = std::fs::write("/proc/self/oom_score_adj", "1000");
    let result = match workers.iter().find(|w| OsStr::new(w.name) == name) {
        Some(worker) => {
            let mut input = Vec::new();
            match std::io::stdin().lock().read_to_end(&mut input) {
                Ok(_) => (worker.run)(input),
                Err(e) => Err(format!("couldn't read the job: {e}")),
            }
        }
        None => Err(format!("no worker named {}", name.to_string_lossy())),
    };
    let (status, bytes) = match result {
        Ok(bytes) => (OK, bytes),
        Err(message) => (FAILED, message.into_bytes()),
    };
    let mut out = std::io::stdout().lock();
    let written = out
        .write_all(&[status])
        .and_then(|()| out.write_all(&bytes))
        .and_then(|()| out.flush());
    Some(if written.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

/// What a helper writes first: whether the rest is the job's output or why
/// it failed.
const OK: u8 = 0;
const FAILED: u8 = 1;

/// Has a new helper do a job for the worker `name` on `input`, waiting for
/// what it gives back. `None` if this program doesn't serve that worker
/// (see [`serve`]), for the caller to do the job itself. If `cancel` is
/// cancelled meanwhile, the helper is killed and the job fails.
pub fn run(name: &str, input: &[u8], cancel: &Cancel) -> Option<Result<Vec<u8>, String>> {
    SERVED
        .get()
        .is_some_and(|names| names.contains(&name))
        .then(|| run_helper(name, input, cancel))
}

/// How often a running helper's job is checked for being called off.
const CANCEL_CHECK: Duration = Duration::from_millis(100);

fn run_helper(name: &str, input: &[u8], cancel: &Cancel) -> Result<Vec<u8>, String> {
    cancel.check().map_err(|e| e.to_string())?;
    let mut child = Command::new(program()?)
        .env(ENV, name)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| format!("couldn't start a helper process: {e}"))?;
    let (mut stdin, mut stdout) = (child.stdin.take(), child.stdout.take());
    let child = std::sync::Mutex::new(child);
    let (done, finished) = std::sync::mpsc::channel::<()>();
    let (read, mut output, killed) = std::thread::scope(|scope| {
        // Written from another thread, so neither side waits on the other
        // whatever order the helper reads and writes in.
        scope.spawn(move || {
            if let Some(stdin) = &mut stdin {
                // If the helper stops reading, it has failed, and its exit
                // status says how.
                let _ = stdin.write_all(input);
            }
        });
        // Kills the helper if the job's called off; its pipes close as it
        // dies, which ends the reading below.
        let helper = &child;
        let watcher = scope.spawn(move || {
            while let Err(RecvTimeoutError::Timeout) = finished.recv_timeout(CANCEL_CHECK) {
                if cancel.is_cancelled() {
                    let _ = helper.lock().unwrap().kill();
                    return true;
                }
            }
            false
        });
        let mut output = Vec::new();
        let read = stdout.as_mut().map(|s| s.read_to_end(&mut output));
        drop(done);
        (read, output, watcher.join().unwrap_or(false))
    });
    let status = child
        .into_inner()
        .unwrap()
        .wait()
        .map_err(|e| format!("couldn't wait for a helper process: {e}"))?;
    if killed {
        return Err(crate::Error::Cancelled.to_string());
    }
    if !status.success() {
        return Err(failure(status));
    }
    if let Some(Err(e)) = read {
        return Err(format!(
            "couldn't read what a helper process gave back: {e}"
        ));
    }
    match output.first() {
        Some(&OK) => {
            output.remove(0);
            Ok(output)
        }
        Some(&FAILED) => Err(String::from_utf8_lossy(&output[1..]).into_owned()),
        _ => Err("a helper process gave back nothing".to_owned()),
    }
}

/// The program to start helpers from: this one. On Linux, by way of
/// `/proc/self/exe`, which still works when its file has been replaced
/// (say, by an update) since it started.
fn program() -> Result<std::path::PathBuf, String> {
    #[cfg(target_os = "linux")]
    {
        let path = std::path::PathBuf::from("/proc/self/exe");
        if path.exists() {
            return Ok(path);
        }
    }
    std::env::current_exe()
        .map_err(|e| format!("couldn't find this program to start a helper: {e}"))
}

/// Why a helper that didn't exit successfully failed.
fn failure(status: ExitStatus) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if status.signal() == Some(9) {
            return "a helper process was stopped, most likely because the system ran out of memory"
                .to_owned();
        }
    }
    format!("a helper process failed ({status})")
}

#[cfg(test)]
mod tests {
    use super::run;

    #[test]
    fn unserved_worker_is_left_to_the_caller() {
        assert!(run("no-such-worker", b"job", &super::Cancel::never()).is_none());
    }
}
