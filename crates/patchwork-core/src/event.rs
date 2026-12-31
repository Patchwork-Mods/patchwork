use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::deploy::DeployOp;

/// Progress reported by long-running operations. The core never prints; the
/// CLI (and later the GUI) decides how to show these.
#[derive(Debug, Clone)]
pub enum Event {
    Resolving {
        name: String,
    },
    /// A download for `name` is starting. Sent only when something is
    /// really downloaded: not for a file the store has, nor for one the
    /// user has to download from the browser.
    Fetching {
        name: String,
    },
    /// How far a download for `name` has got, sent every so often while it
    /// runs (and once at its start and end). `total` is `None` when the
    /// server doesn't say how big it is.
    Downloading {
        name: String,
        downloaded: u64,
        total: Option<u64>,
    },
    /// A download for `name` stopped, whether it finished or failed (with
    /// `error` saying why). It's in [`crate::Patchwork::download_history`]
    /// by now.
    Downloaded {
        name: String,
        error: Option<String>,
    },
    Building {
        step: String,
    },
    /// How far a stage of a longer job (locking, deploying, setting a game
    /// up) has got, as a whole: sent when it starts, every so often as it
    /// goes (see [`Meter`]) and when it's done. The events about each mod
    /// or file it works through come as well.
    Progress(Progress),
    Applying(DeployOp),
    Warning(String),
    /// A mod in `profile` locked for the first time lists the mods in
    /// `missing` without saying whether it needs them, and the profile
    /// doesn't have them. Not a problem, just worth knowing, once.
    MaybeNeeded {
        profile: String,
        name: String,
        missing: Vec<String>,
    },
}

pub trait Reporter: Send + Sync {
    fn report(&self, event: Event);
}

pub struct Silent;

impl Reporter for Silent {
    fn report(&self, _: Event) {}
}

/// A part of a longer job, as [`Event::Progress`] reports it. A job goes
/// through some of these, in this order: locking resolves then downloads,
/// setting a game up downloads its files then runs its steps, and deploying
/// builds then applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// Finding which file of each mod to use, and what they need. Its
    /// total grows as dependencies turn up.
    Resolving,
    /// Downloading the files of the mods resolved.
    Downloading,
    /// Downloading what the game itself needs to run (the game, its
    /// libraries and assets, a Java runtime).
    GameFiles,
    /// Steps that set the game up once its files are here, like a mod
    /// loader's installer.
    SetUp,
    /// Putting files in place in the game.
    Applying,
}

/// How far a [`Stage`] has got.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    pub stage: Stage,
    /// How many of its items (mods, files, steps) are done.
    pub done: usize,
    /// How many there are. For [`Stage::Resolving`], as many as are known
    /// so far.
    pub total: usize,
    /// How many bytes have been downloaded, for the stages that download.
    pub bytes: u64,
    /// How many there are to download in all, when every file's size is
    /// known.
    pub total_bytes: Option<u64>,
    /// How many items are left to the user, like files only the browser
    /// can download. They're counted in `done` too.
    pub waiting: usize,
    /// How many failed. They're counted in `done` too.
    pub failed: usize,
}

impl Progress {
    pub fn new(stage: Stage, total: usize, total_bytes: Option<u64>) -> Self {
        Self {
            stage,
            done: 0,
            total,
            bytes: 0,
            total_bytes,
            waiting: 0,
            failed: 0,
        }
    }
}

/// Where a [`Meter`] reports to.
enum To<'a> {
    Borrowed(&'a dyn Reporter),
    Shared(Arc<dyn Reporter>),
}

/// Keeps a stage's [`Progress`] and reports it: at once when it starts and
/// finishes, and at most every [`Meter::EVERY`] in between, so a stage of
/// thousands of small files doesn't flood the reporter. Shared by the
/// tasks working through the stage.
pub struct Meter<'a> {
    to: To<'a>,
    state: Mutex<(Progress, Option<Instant>)>,
}

impl<'a> Meter<'a> {
    pub const EVERY: Duration = Duration::from_millis(100);

    /// Starts `stage`, with `total` items and `total_bytes` to download,
    /// and says so.
    pub fn start(
        reporter: &'a dyn Reporter,
        stage: Stage,
        total: usize,
        total_bytes: Option<u64>,
    ) -> Self {
        Self::with(To::Borrowed(reporter), stage, total, total_bytes)
    }

    fn with(to: To<'a>, stage: Stage, total: usize, total_bytes: Option<u64>) -> Self {
        let meter = Self {
            to,
            state: Mutex::new((Progress::new(stage, total, total_bytes), None)),
        };
        meter.update(true, |_| {});
        meter
    }

    /// Changes the progress with `change`, and reports it if it's been
    /// long enough, or `now`.
    pub fn update(&self, now: bool, change: impl FnOnce(&mut Progress)) {
        let report = {
            let mut state = self.state.lock().unwrap();
            change(&mut state.0);
            let due = now || state.1.is_none_or(|last| last.elapsed() >= Self::EVERY);
            due.then(|| {
                state.1 = Some(Instant::now());
                state.0.clone()
            })
        };
        if let Some(progress) = report {
            let event = Event::Progress(progress);
            match &self.to {
                To::Borrowed(reporter) => reporter.report(event),
                To::Shared(reporter) => reporter.report(event),
            }
        }
    }

    /// One more item done.
    pub fn done_one(&self) {
        self.update(false, |p| p.done += 1);
    }

    /// `bytes` more downloaded.
    pub fn add_bytes(&self, bytes: u64) {
        self.update(false, |p| p.bytes += bytes);
    }

    /// Reports where it's got to, as the stage ends.
    pub fn finish(&self) {
        self.update(true, |p| p.done = p.done.max(p.total));
    }
}

impl Meter<'static> {
    /// [`Meter::start`] for a meter that has to own its reporter, to be
    /// shared by tasks that own what they need.
    pub fn shared(
        reporter: Arc<dyn Reporter>,
        stage: Stage,
        total: usize,
        total_bytes: Option<u64>,
    ) -> Self {
        Self::with(To::Shared(reporter), stage, total, total_bytes)
    }
}
