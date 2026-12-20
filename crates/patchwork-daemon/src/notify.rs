//! Desktop notifications, for tasks to tell the user about something (see
//! [`crate::Cx::notify`]). Clicking one opens the app at its [`Place`],
//! where whatever it's about can be dealt with, if whoever runs the daemon
//! has said how ([`open_app_with`]). That works on Linux and Windows;
//! macOS only tells the daemon about a click while its main thread runs
//! the system's event loop, which it doesn't, so there the system opens
//! the app as it is.

use std::fmt;
use std::str::FromStr;
use std::sync::{Arc, OnceLock};

use anyhow::Result;
use notify_rust::Notification;
use uuid::Uuid;

/// The app's identifier (`identifier` in `tauri.conf.json`), which Windows
/// and macOS go by to say who a notification's from.
#[cfg(any(windows, target_os = "macos"))]
const APP_ID: &str = "dev.patchwork.app";

/// Where in the app a notification takes the user when it's clicked. Its
/// text (see [`fmt::Display`]) is what the app gets after `--open`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// Just the app, as it opens.
    App,
    /// A profile, as by picking it in the sidebar.
    Profile(Uuid),
    /// A profile's problems, in Activity, each with its fixes.
    Problems(Uuid),
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Place::App => write!(f, "app"),
            Place::Profile(id) => write!(f, "profile/{id}"),
            Place::Problems(id) => write!(f, "problems/{id}"),
        }
    }
}

impl FromStr for Place {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let bad = || format!("`{s}` isn't somewhere in patchwork");
        if s == "app" {
            return Ok(Place::App);
        }
        let (what, id) = s.split_once('/').ok_or_else(bad)?;
        let id = Uuid::parse_str(id).map_err(|_| bad())?;
        match what {
            "profile" => Ok(Place::Profile(id)),
            "problems" => Ok(Place::Problems(id)),
            _ => Err(bad()),
        }
    }
}

/// What the app takes before a [`Place`] to open at.
pub const OPEN_FLAG: &str = "--open";

type Opener = Arc<dyn Fn(Place) -> Result<()> + Send + Sync>;

static OPENER: OnceLock<Opener> = OnceLock::new();

/// Says how to open the app at a place, for clicking a notification. The
/// app runs itself with [`OPEN_FLAG`]; the CLI looks for the app. Without
/// it (or before it's said), clicking one does what the system does.
pub fn open_app_with(open: impl Fn(Place) -> Result<()> + Send + Sync + 'static) {
    let _ = OPENER.set(Arc::new(open));
}

/// Shows a notification, and opens the app at `place` if it's clicked.
/// Returns once it's shown; the click's waited for in the background.
/// `failed` notes a click that couldn't open the app.
pub async fn show(
    summary: &str,
    body: &str,
    place: Place,
    failed: impl Fn(String) + Send + 'static,
) -> Result<()> {
    let mut n = Notification::new();
    n.summary(summary).body(body).appname("Patchwork");
    let opener = OPENER.get().cloned();
    let clicked = move |response: &notify_rust::NotificationResponse| {
        if let (notify_rust::NotificationResponse::Default, Some(open)) = (response, &opener)
            && let Err(e) = open(place)
        {
            failed(format!("couldn't open patchwork at {place}: {e:#}"));
        }
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        // the name the app's icon is installed under (see packaging/nix)
        n.icon("patchwork");
        if OPENER.get().is_some() {
            // "default" is clicking the notification itself, which servers
            // only offer when it's among the actions
            n.action("default", &patchwork_core::tr!("notify-open"));
        }
        let handle = n.show_async().await?;
        tokio::spawn(async move { handle.wait_for_action_async(clicked).await });
    }
    #[cfg(windows)]
    {
        n.app_id(APP_ID);
        let handle = tokio::task::spawn_blocking(move || n.show()).await??;
        // waits until it's clicked or dismissed, or for good if it's left
        // in the Action Center, which is what a thread of its own is for
        std::thread::spawn(move || handle.wait_for_response(clicked));
    }
    #[cfg(target_os = "macos")]
    {
        drop((place, clicked));
        static APP: std::sync::Once = std::sync::Once::new();
        // macOS only lets this be set once, and it's the same every time
        APP.call_once(|| drop(notify_rust::set_application(APP_ID)));
        tokio::task::spawn_blocking(move || n.show()).await??;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_read_back_as_written() {
        let id = Uuid::new_v4();
        for place in [Place::App, Place::Profile(id), Place::Problems(id)] {
            assert_eq!(place.to_string().parse::<Place>(), Ok(place));
        }
        assert!("profile/nope".parse::<Place>().is_err());
        assert!(format!("mods/{id}").parse::<Place>().is_err());
    }
}
