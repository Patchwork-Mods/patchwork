//! Stopping components that run too long.
//!
//! Every extension shares one [`Engine`], built with epoch interruption,
//! and one thread that advances its epoch every [`TICK`] while any call is
//! running (and sleeps while none is, so an idle patchwork doesn't wake up
//! for it). A call's store gets a callback for each tick that passes while
//! its component runs (one at most for each, however long a host call
//! took), which stops the call if it was cancelled or if it has run for
//! more ticks than its limit.
//!
//! Time spent in host calls (fetching, reading files) mostly doesn't count:
//! a host call that spans many ticks costs one. So the limit is roughly on
//! the component's own work, which is what runs away.

use std::sync::{Condvar, Mutex, OnceLock};
use std::time::Duration;

use wasmtime::{Config, Engine};

/// How often the epoch advances while calls are running.
pub(crate) const TICK: Duration = Duration::from_millis(100);

/// How long a call other than a build can keep the component busy. Builds
/// have no limit, since a big one is slow for real, but can be cancelled.
pub(crate) const BUSY_LIMIT: Duration = Duration::from_secs(30);

/// [`BUSY_LIMIT`] in ticks.
pub(crate) const BUSY_TICKS: u64 = (BUSY_LIMIT.as_millis() / TICK.as_millis()) as u64;

/// How many calls are running, which the ticker waits on.
static RUNNING: Mutex<usize> = Mutex::new(0);
static WAKE: Condvar = Condvar::new();

/// The engine every extension is compiled for and run on.
pub(crate) fn engine() -> &'static Engine {
    static ENGINE: OnceLock<Engine> = OnceLock::new();
    ENGINE.get_or_init(|| {
        let mut config = Config::new();
        config.epoch_interruption(true);
        let engine = Engine::new(&config).expect("wasmtime's default settings with epochs");
        let ticking = engine.clone();
        std::thread::Builder::new()
            .name("wasm-epoch".to_owned())
            .spawn(move || tick(&ticking))
            .expect("starting the epoch thread");
        engine
    })
}

fn tick(engine: &Engine) {
    loop {
        {
            let mut running = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
            while *running == 0 {
                running = WAKE.wait(running).unwrap_or_else(|e| e.into_inner());
            }
        }
        std::thread::sleep(TICK);
        engine.increment_epoch();
    }
}

/// Counts as a running call while it lives, so the epoch advances.
pub(crate) struct Running(());

impl Running {
    pub(crate) fn start() -> Self {
        let mut running = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
        *running += 1;
        WAKE.notify_one();
        Running(())
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let mut running = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
        *running -= 1;
    }
}
