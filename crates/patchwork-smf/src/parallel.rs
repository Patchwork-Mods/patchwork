//! Running slow conversions side by side, as many as there are cores, but
//! no more at once than memory allows: converting a level's entity can take
//! gigabytes.

use std::sync::{Condvar, Mutex};
use std::time::Duration;

/// How much memory jobs run side by side may take between them.
#[derive(Clone, Copy, Debug)]
pub enum Limit {
    /// What the system has available, read again each time a job could
    /// start, less a reserve (an eighth of its memory, at least 1 GiB) for
    /// everything else. Memory taken by other programs, and memory this one
    /// holds on to after earlier jobs, leave less room. Where it can't be
    /// read, [`FALLBACK`] in all.
    System,
    /// At most this much, counting only the jobs' weights (for tests).
    #[cfg_attr(not(test), expect(dead_code))]
    Fixed(u64),
}

/// The budget where the system's memory can't be read.
const FALLBACK: u64 = 2 << 30;

/// How often a waiting job looks at the system's memory again: memory can
/// come free without a job finishing (other programs exiting, or the
/// allocator giving back what finished jobs left).
const RECHECK: Duration = Duration::from_millis(250);

/// Runs `run` on each of `jobs`, side by side, and gives back what each
/// made, in order. A job starts only when its `weight` (about the most
/// memory it needs) fits in `limit` beside the weights of those already
/// running, which are counted in full even though they've already taken
/// part of it: running out of memory is far worse than running slower.
/// With nothing running, the heaviest job left starts whatever it weighs.
/// The heaviest are started first, as they're usually also the slowest.
pub fn run_bounded<T, R>(
    jobs: Vec<T>,
    weight: impl Fn(&T) -> u64,
    limit: Limit,
    run: impl Fn(T) -> R + Sync,
) -> Vec<R>
where
    T: Send,
    R: Send,
{
    let count = jobs.len();
    let mut queue: Vec<(usize, u64, T)> = jobs
        .into_iter()
        .enumerate()
        .map(|(i, job)| (i, weight(&job), job))
        .collect();
    // Lightest first, so the heaviest that fits is the last that does.
    queue.sort_by_key(|(i, weight, _)| (*weight, std::cmp::Reverse(*i)));
    let state = Mutex::new(State {
        queue,
        in_use: 0,
        running: 0,
    });
    let freed = Condvar::new();
    let results = Mutex::new((0..count).map(|_| None).collect::<Vec<Option<R>>>());
    let room = Room::new(limit);

    let threads = rayon::current_num_threads().clamp(1, count.max(1));
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                while let Some((i, weight, job)) = next(&state, &freed, &room) {
                    let result = run(job);
                    results.lock().unwrap()[i] = Some(result);
                    let mut state = state.lock().unwrap();
                    state.in_use -= weight;
                    state.running -= 1;
                    freed.notify_all();
                }
            });
        }
    });
    results
        .into_inner()
        .unwrap()
        .into_iter()
        .map(|r| r.expect("every job ran"))
        .collect()
}

/// [`Limit`], worked out for one run.
enum Room {
    System { reserve: u64 },
    Fixed(u64),
}

impl Room {
    fn new(limit: Limit) -> Room {
        match limit {
            Limit::Fixed(budget) => Room::Fixed(budget),
            Limit::System => Room::System {
                reserve: memory::total().map_or(0, |total| total / 8).max(1 << 30),
            },
        }
    }

    /// How much more jobs may take, beside `in_use` (the weights of those
    /// running).
    fn free(&self, in_use: u64) -> u64 {
        match *self {
            Room::Fixed(budget) => budget.saturating_sub(in_use),
            Room::System { reserve } => match memory::available() {
                Some(available) => available.saturating_sub(reserve).saturating_sub(in_use),
                None => FALLBACK.saturating_sub(in_use),
            },
        }
    }
}

struct State<T> {
    /// Jobs left, as (index, weight, job), lightest first.
    queue: Vec<(usize, u64, T)>,
    in_use: u64,
    running: usize,
}

/// Takes the heaviest job there's room for, waiting until there is, or
/// `None` once there are none left.
fn next<T>(state: &Mutex<State<T>>, freed: &Condvar, room: &Room) -> Option<(usize, u64, T)> {
    let mut state = state.lock().unwrap();
    loop {
        if state.queue.is_empty() {
            return None;
        }
        let at = if state.running == 0 {
            Some(state.queue.len() - 1)
        } else {
            let free = room.free(state.in_use);
            state
                .queue
                .iter()
                .rposition(|(_, weight, _)| *weight <= free)
        };
        if let Some(at) = at {
            let job = state.queue.remove(at);
            state.in_use += job.1;
            state.running += 1;
            return Some(job);
        }
        state = match room {
            Room::Fixed(_) => freed.wait(state).unwrap(),
            Room::System { .. } => freed.wait_timeout(state, RECHECK).unwrap().0,
        };
    }
}

/// The system's physical memory, in bytes.
mod memory {
    /// How much there is in all.
    pub fn total() -> Option<u64> {
        imp::read().map(|(total, _)| total)
    }

    /// How much could be taken without swapping, or going over a limit
    /// this process is under.
    pub fn available() -> Option<u64> {
        imp::read().map(|(_, available)| available)
    }

    #[cfg(target_os = "linux")]
    mod imp {
        use std::path::Path;

        /// (`MemTotal`, `MemAvailable`) from `/proc/meminfo`, less where
        /// this process's control group (or one it's in) has a lower limit,
        /// as under systemd, in a container or in a Flatpak sandbox.
        pub fn read() -> Option<(u64, u64)> {
            let info = std::fs::read_to_string("/proc/meminfo").ok()?;
            let field = |name: &str| {
                info.lines()
                    .find_map(|line| line.strip_prefix(name)?.strip_prefix(':'))
                    .and_then(|kib| kib.trim().trim_end_matches("kB").trim().parse::<u64>().ok())
                    .map(|kib| kib << 10)
            };
            let (mut total, mut available) = (field("MemTotal")?, field("MemAvailable")?);
            for (max, current) in group_limits() {
                total = total.min(max);
                available = available.min(max.saturating_sub(current));
            }
            Some((total, available))
        }

        /// (`memory.max`, `memory.current`) of each control group (v2) this
        /// process is in that has a limit, from its own up.
        fn group_limits() -> Vec<(u64, u64)> {
            let Ok(groups) = std::fs::read_to_string("/proc/self/cgroup") else {
                return Vec::new();
            };
            let Some(own) = groups.lines().find_map(|line| line.strip_prefix("0::")) else {
                return Vec::new();
            };
            let root = Path::new("/sys/fs/cgroup");
            let read = |dir: &Path, name: &str| {
                std::fs::read_to_string(dir.join(name))
                    .ok()
                    .and_then(|v| v.trim().parse::<u64>().ok())
            };
            let mut limits = Vec::new();
            let mut dir = root.join(own.trim().trim_start_matches('/'));
            while dir.starts_with(root) && dir != root {
                // "max" (no limit) doesn't parse, so it's left out.
                if let (Some(max), Some(current)) =
                    (read(&dir, "memory.max"), read(&dir, "memory.current"))
                {
                    limits.push((max, current));
                }
                if !dir.pop() {
                    break;
                }
            }
            limits
        }
    }

    #[cfg(windows)]
    mod imp {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

        /// (total, available) physical memory.
        pub fn read() -> Option<(u64, u64)> {
            // SAFETY: MEMORYSTATUSEX is plain data, all zeroes is valid, and
            // GlobalMemoryStatusEx only writes into the one it's given.
            let mut status: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
            status.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
            let ok = unsafe { GlobalMemoryStatusEx(&mut status) };
            (ok != 0).then_some((status.ullTotalPhys, status.ullAvailPhys))
        }
    }

    #[cfg(not(any(target_os = "linux", windows)))]
    mod imp {
        pub fn read() -> Option<(u64, u64)> {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::{Limit, run_bounded};

    #[test]
    fn keeps_order_and_budget() {
        let in_use = AtomicU64::new(0);
        let peak = AtomicU64::new(0);
        let jobs: Vec<u64> = vec![5, 1, 9, 3, 3, 7, 2, 12, 1, 4];
        let out = run_bounded(
            jobs.clone(),
            |w| *w,
            Limit::Fixed(10),
            |w| {
                let now = in_use.fetch_add(w, Ordering::SeqCst) + w;
                peak.fetch_max(now, Ordering::SeqCst);
                std::thread::sleep(std::time::Duration::from_millis(5));
                in_use.fetch_sub(w, Ordering::SeqCst);
                w * 2
            },
        );
        assert_eq!(out, jobs.iter().map(|w| w * 2).collect::<Vec<_>>());
        // 12 is over the budget, so runs alone; everything else fits in 10.
        assert!(peak.load(Ordering::SeqCst) <= 12);
    }

    #[test]
    fn no_jobs() {
        let out: Vec<()> = run_bounded(Vec::<u64>::new(), |w| *w, Limit::Fixed(10), |_| ());
        assert!(out.is_empty());
    }

    #[test]
    fn system_limit_runs_everything() {
        // Weights far over any machine's memory still run, one at a time.
        let jobs: Vec<u64> = vec![u64::MAX / 4, 1, u64::MAX / 4, 2];
        let out = run_bounded(jobs.clone(), |w| *w, Limit::System, |w| w);
        assert_eq!(out, jobs);
    }

    #[cfg(any(target_os = "linux", windows))]
    #[test]
    fn reads_system_memory() {
        let total = super::memory::total().unwrap();
        let available = super::memory::available().unwrap();
        assert!(total > 0 && available <= total);
    }
}
