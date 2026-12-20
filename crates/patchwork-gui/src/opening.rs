//! Opening the window at a place: where the daemon's notifications send
//! the user when they're clicked (see `patchwork_daemon::notify`). The
//! daemon starts the app with `--open <place>`; if it's already open, the
//! new copy hands its arguments to this one (the single-instance plugin)
//! and exits. Either way the place waits here until the page takes it
//! (`take_place`), which it does once it's loaded and whenever it's told
//! one has come (`patchwork://open`), so one that comes while it's still
//! loading isn't lost.

use std::sync::Mutex;

use patchwork_daemon::{OPEN_FLAG, Place};
use tauri::{AppHandle, Emitter};

static WAITING: Mutex<Option<Place>> = Mutex::new(None);

/// The place in a command line, if it names one.
fn place_in(args: &[String]) -> Option<Place> {
    let at = args.iter().position(|a| a == OPEN_FLAG)?;
    match args.get(at + 1)?.parse() {
        Ok(place) => Some(place),
        Err(e) => {
            eprintln!("{e}");
            None
        }
    }
}

/// Keeps the place in `args`, this copy's command line, for the page.
pub fn at_startup(args: &[String]) {
    if let Some(place) = place_in(args) {
        *WAITING.lock().unwrap() = Some(place);
    }
}

/// Takes the place in `args`, another copy's command line, and tells the
/// page.
pub fn from_another(handle: &AppHandle, args: &[String]) {
    if let Some(place) = place_in(args) {
        *WAITING.lock().unwrap() = Some(place);
        let _ = handle.emit("patchwork://open", ());
    }
}

/// The place the window's been asked to open at, if any, as
/// `profile/<id>` or `problems/<id>` (or `app`), once.
#[tauri::command]
pub fn take_place() -> Option<String> {
    WAITING.lock().unwrap().take().map(|p| p.to_string())
}

/// Has the daemon open the app at a notification's place when it's
/// clicked, by starting this program with [`OPEN_FLAG`].
pub fn open_from_notifications() {
    patchwork_daemon::open_app_with(|place| {
        patchwork_daemon::service::Program::current(&[OPEN_FLAG, &place.to_string()])?.spawn()
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_is_read_from_after_the_flag() {
        let id = uuid::Uuid::new_v4();
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            place_in(&args(&[
                "patchwork-gui",
                "--open",
                &format!("problems/{id}")
            ])),
            Some(Place::Problems(id))
        );
        assert_eq!(place_in(&args(&["patchwork-gui"])), None);
        assert_eq!(place_in(&args(&["patchwork-gui", "--open"])), None);
        assert_eq!(
            place_in(&args(&["patchwork-gui", "--open", "nowhere"])),
            None
        );
    }
}
