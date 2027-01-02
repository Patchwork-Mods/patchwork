//! Whether this machine can reach the internet, so frontends can say so
//! (and stop trying what can't work) rather than showing a DNS error for
//! every mod.
//!
//! Nothing here polls on its own. The shared [`crate::http`] client's name
//! lookups report failures, which start a [`check`]; frontends run one when
//! the network changes, and every so often while offline, and
//! [`subscribe`] to hear the answer. A check opens a connection to a host
//! patchwork talks to anyway, so it tells nobody new anything.
//!
//! `PATCHWORK_OFFLINE=1` makes every check say offline, to try the offline
//! look without pulling the cable.

use std::sync::LazyLock;
use std::time::Duration;

use tokio::sync::{Mutex, watch};

/// Where a [`check`] tries to connect: hosts patchwork already talks to,
/// so that trying them tells nobody anything new. Any one answering will do.
const PROBES: &[(&str, u16)] = &[("github.com", 443), ("thunderstore.io", 443)];

/// How long a [`check`] waits on each probe.
const PROBE_TIMEOUT: Duration = Duration::from_secs(4);

struct State {
    online: watch::Sender<bool>,
    /// Held while a check runs, so checks started together share one.
    checking: Mutex<()>,
}

static STATE: LazyLock<State> = LazyLock::new(|| State {
    // assumed online until something says otherwise, so nothing's held
    // back at startup
    online: watch::Sender::new(true),
    checking: Mutex::new(()),
});

/// Whether the last [`check`] (or anything since) found the internet.
pub fn online() -> bool {
    *STATE.online.borrow()
}

/// Hears each change of [`online`].
pub fn subscribe() -> watch::Receiver<bool> {
    STATE.online.subscribe()
}

/// Says whether the internet's reachable, which changes [`online`] (and
/// tells [`subscribe`]rs) if it's different. Checks asked for while one
/// runs wait for it, and take its answer.
pub async fn check() -> bool {
    let before = online();
    let Ok(_guard) = STATE.checking.try_lock() else {
        // one's running: wait for it, then take what it found
        let _ = STATE.checking.lock().await;
        return online();
    };
    let now = probe().await;
    if now != before {
        STATE.online.send_replace(now);
    }
    now
}

/// [`check`] in the background, when there's a tokio runtime to run it on;
/// for when a request's failure hints the internet's gone.
pub fn check_soon() {
    if let Ok(runtime) = tokio::runtime::Handle::try_current() {
        runtime.spawn(check());
    }
}

async fn probe() -> bool {
    if forced_offline() {
        return false;
    }
    let tries = PROBES.iter().map(|&(host, port)| {
        Box::pin(async move {
            match tokio::time::timeout(PROBE_TIMEOUT, tokio::net::TcpStream::connect((host, port)))
                .await
            {
                Ok(Ok(_)) => Ok(()),
                _ => Err(()),
            }
        })
    });
    futures_util::future::select_ok(tries).await.is_ok()
}

fn forced_offline() -> bool {
    std::env::var_os("PATCHWORK_OFFLINE").is_some_and(|v| !v.is_empty() && v != "0")
}

/// Whether `e` is the kind of failure being offline gives: a host's name
/// not looking up, or no way to connect at all. A server that's down or
/// refusing connections isn't one.
pub fn is_offline_error(e: &reqwest::Error) -> bool {
    if !e.is_connect() {
        return false;
    }
    let mut source = std::error::Error::source(e);
    while let Some(cause) = source {
        if let Some(io) = cause.downcast_ref::<std::io::Error>() {
            use std::io::ErrorKind::*;
            if matches!(
                io.kind(),
                NetworkUnreachable | HostUnreachable | NetworkDown
            ) {
                return true;
            }
        }
        if cause.to_string().starts_with("dns error") {
            return true;
        }
        source = cause.source();
    }
    false
}

/// Name lookups for the shared [`crate::http`] client: the system's, as
/// reqwest's own are, but a failure starts a [`check`], since it's the
/// first sign of the internet being gone.
pub(crate) struct Resolver;

impl reqwest::dns::Resolve for Resolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_owned();
        Box::pin(async move {
            // port 0: reqwest puts the URL's own in
            match tokio::net::lookup_host((host.as_str(), 0)).await {
                Ok(addrs) => {
                    let addrs: Vec<_> = addrs.collect();
                    Ok(Box::new(addrs.into_iter()) as reqwest::dns::Addrs)
                }
                Err(e) => {
                    if online() {
                        check_soon();
                    }
                    Err(Box::new(e) as Box<dyn std::error::Error + Send + Sync>)
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_name_that_does_not_look_up_is_an_offline_error() {
        let client = reqwest::Client::builder()
            .dns_resolver(std::sync::Arc::new(Resolver))
            .build()
            .unwrap();
        // .invalid never resolves (RFC 2606)
        let e = client
            .get("https://nothing.invalid/")
            .send()
            .await
            .unwrap_err();
        assert!(is_offline_error(&e), "{e:?}");
    }

    #[tokio::test]
    async fn a_refused_connection_is_not() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let e = reqwest::get(format!("http://127.0.0.1:{port}/"))
            .await
            .unwrap_err();
        assert!(!is_offline_error(&e), "{e:?}");
    }
}
