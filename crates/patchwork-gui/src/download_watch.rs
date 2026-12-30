//! Watches the browser's downloads folder while mods wait on downloads from
//! the browser (see downloads.js), and hands patchwork each file that turns
//! up there, when its source said what it would be (CurseForge's do). The
//! window hears of each as a `patchwork://link` `downloaded` event, as if a
//! link from the browser had brought it.

use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use patchwork_core::source::PendingDownload;
use tauri::{AppHandle, Emitter, Manager};

use crate::{App, LinkEvent};

/// How long to wait for more changes before looking, since a browser
/// finishing a download is several events (a `.part` file written, then
/// moved into place).
const SETTLE: Duration = Duration::from_millis(500);

/// The watch, while there's anything to watch for.
#[derive(Default)]
pub struct DownloadWatch(Mutex<Option<Watching>>);

struct Watching {
    /// Dropping it stops the thread, which waits on what it sends.
    _watcher: RecommendedWatcher,
    /// Has the thread look now.
    poke: Sender<()>,
    waiting: Arc<Mutex<Vec<PendingDownload>>>,
}

impl DownloadWatch {
    /// Watches for `pending`, in place of whatever was watched for before,
    /// and looks straight away, for files downloaded already. Those whose
    /// source didn't say what they'd be are left out; with none left, it
    /// stops watching.
    pub fn set(&self, handle: &AppHandle, pending: Vec<PendingDownload>) {
        let pending: Vec<_> = pending.into_iter().filter(|p| p.expect.is_some()).collect();
        let mut watching = self.0.lock().unwrap();
        let dir = handle.state::<App>().pw.paths().browser_downloads.clone();
        let Some(dir) = dir.filter(|d| d.is_dir() && !pending.is_empty()) else {
            *watching = None;
            return;
        };
        if let Some(w) = watching.as_ref() {
            *w.waiting.lock().unwrap() = pending;
            let _ = w.poke.send(());
            return;
        }
        let (tx, rx) = mpsc::channel();
        let poke = tx.clone();
        let mut watcher =
            match notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
                if let Ok(event) = res
                    && matches!(event.kind, EventKind::Create(_) | EventKind::Modify(_))
                {
                    let _ = tx.send(());
                }
            }) {
                Ok(w) => w,
                Err(e) => {
                    eprintln!("couldn't watch {}: {e}", dir.display());
                    return;
                }
            };
        if let Err(e) = watcher.watch(&dir, RecursiveMode::NonRecursive) {
            eprintln!("couldn't watch {}: {e}", dir.display());
            return;
        }
        let waiting = Arc::new(Mutex::new(pending));
        let theirs = waiting.clone();
        let handle = handle.clone();
        std::thread::spawn(move || {
            // ends once the watch is dropped, along with both senders
            while rx.recv().is_ok() {
                while rx.recv_timeout(SETTLE).is_ok() {}
                pick_up(&handle, &theirs);
            }
        });
        let _ = poke.send(());
        *watching = Some(Watching {
            _watcher: watcher,
            poke,
            waiting,
        });
    }
}

/// Takes what's in the downloads folder for `waiting`, and tells the window.
fn pick_up(handle: &AppHandle, waiting: &Mutex<Vec<PendingDownload>>) {
    let list = waiting.lock().unwrap().clone();
    if list.is_empty() {
        return;
    }
    let app = handle.state::<App>();
    // an update's waiting to be installed; the user can still choose files
    let Ok(_work) = app.work.start() else {
        return;
    };
    let found = app.pw.pick_up_downloads(&list);
    if found.is_empty() {
        return;
    }
    waiting.lock().unwrap().retain(|p| !found.contains(&p.file));
    for file in found {
        eprintln!("picked up {} from the downloads folder", file.key());
        let _ = handle.emit("patchwork://link", LinkEvent::Downloaded { file });
    }
}
