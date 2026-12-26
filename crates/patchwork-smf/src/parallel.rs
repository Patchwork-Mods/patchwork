//! Running slow conversions side by side, as many as there are cores, but
//! no more at once than memory allows: converting a level's entity can take
//! gigabytes.

use std::sync::{Condvar, Mutex};

/// Runs `run` on each of `jobs`, side by side, and gives back what each
/// made, in order. Jobs whose `weight`s (about the memory each needs) come
/// to more than `budget` aren't run at once, except that one heavier than
/// `budget` runs on its own. The heaviest are started first, as they're
/// usually also the slowest.
pub fn run_bounded<T, R>(
    jobs: Vec<T>,
    weight: impl Fn(&T) -> u64,
    budget: u64,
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

    let threads = rayon::current_num_threads().clamp(1, count.max(1));
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                while let Some((i, weight, job)) = next(&state, &freed, budget) {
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

struct State<T> {
    /// Jobs left, as (index, weight, job), lightest first.
    queue: Vec<(usize, u64, T)>,
    in_use: u64,
    running: usize,
}

/// Takes the heaviest job there's room for, waiting until there is, or
/// `None` once there are none left.
fn next<T>(state: &Mutex<State<T>>, freed: &Condvar, budget: u64) -> Option<(usize, u64, T)> {
    let mut state = state.lock().unwrap();
    loop {
        if state.queue.is_empty() {
            return None;
        }
        let room = budget.saturating_sub(state.in_use);
        let at = if state.running == 0 {
            Some(state.queue.len() - 1)
        } else {
            state
                .queue
                .iter()
                .rposition(|(_, weight, _)| *weight <= room)
        };
        if let Some(at) = at {
            let job = state.queue.remove(at);
            state.in_use += job.1;
            state.running += 1;
            return Some(job);
        }
        state = freed.wait(state).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::run_bounded;

    #[test]
    fn keeps_order_and_budget() {
        let in_use = AtomicU64::new(0);
        let peak = AtomicU64::new(0);
        let jobs: Vec<u64> = vec![5, 1, 9, 3, 3, 7, 2, 12, 1, 4];
        let out = run_bounded(
            jobs.clone(),
            |w| *w,
            10,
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
        let out: Vec<()> = run_bounded(Vec::<u64>::new(), |w| *w, 10, |_| ());
        assert!(out.is_empty());
    }
}
