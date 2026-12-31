//! Fetching, which game setups' `plan` and `versions` and sources' calls
//! can do.
//!
//! Core's hooks that fetch are async, but a component's calls block. So the
//! component runs on a thread of its own, and its `fetch` sends the URL
//! back to the async call, which fetches it with the extension's [`Fetch`]
//! and sends the answer back. That keeps fetching on the caller's runtime
//! (and the shared HTTP client), whichever kind of runtime that is, without
//! the component model's async (WASI 0.3).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use patchwork_core::action::Fetch;
use patchwork_core::{Error, Result};
use wasmtime::Store;

use crate::bindings::Extension as Bindings;
use crate::{Call, Env, Inner};

/// What a component's `fetch` asks for.
pub(crate) struct FetchRequest {
    pub url: String,
    /// For `fetch-cached`: how old a kept answer can be.
    pub max_age: Option<Duration>,
    pub reply: std::sync::mpsc::Sender<std::result::Result<Arc<[u8]>, String>>,
}

/// How a component's `fetch` reaches the async call it's in.
pub(crate) struct Fetcher(pub tokio::sync::mpsc::UnboundedSender<FetchRequest>);

impl Fetcher {
    /// What's at `url`, once the call has fetched it.
    pub fn fetch(
        &self,
        url: String,
        max_age: Option<Duration>,
    ) -> std::result::Result<Vec<u8>, String> {
        let gone = || "the call it was fetching for was given up on".to_owned();
        let (reply, rx) = std::sync::mpsc::channel();
        self.0
            .send(FetchRequest {
                url,
                max_age,
                reply,
            })
            .map_err(|_| gone())?;
        rx.recv().map_err(|_| gone())?.map(|bytes| bytes.to_vec())
    }
}

/// Fetches with the shared HTTP client, keeping nothing.
pub(crate) struct HttpFetch;

#[async_trait]
impl Fetch for HttpFetch {
    async fn fetch(&self, url: &str) -> Result<(Vec<u8>, Option<String>)> {
        let reqwest_error = |result| Error::Reqwest {
            url: url.to_owned(),
            result,
        };
        let bytes = patchwork_core::http_get(url)
            .await
            .and_then(|r| r.error_for_status())
            .map_err(reqwest_error)?
            .bytes()
            .await
            .map_err(reqwest_error)?;
        Ok((bytes.to_vec(), None))
    }
}

/// Whether `url` is http or https on one of `hosts`, or a subdomain of
/// one.
pub(crate) fn allowed(hosts: &[String], url: &str) -> std::result::Result<(), String> {
    let parsed = reqwest::Url::parse(url).map_err(|e| format!("{url} isn't a URL: {e}"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(format!("{url} isn't an http or https URL"));
    }
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    let ok = hosts.iter().any(|h| {
        let h = h.to_ascii_lowercase();
        host == h || host.strip_suffix(&h).is_some_and(|sub| sub.ends_with('.'))
    });
    match ok {
        true => Ok(()),
        false => Err(format!(
            "it can't fetch from {host}, since it doesn't say it fetches from there"
        )),
    }
}

/// The most `fetch-cached` keeps anything for, whatever it asks.
const LONGEST: Duration = Duration::from_secs(60 * 60);

/// Something `fetch-cached` fetched, and when.
type Fetched = (Instant, Arc<[u8]>);

/// What `fetch-cached` fetched, by URL. Each extension has its own.
#[derive(Default)]
pub(crate) struct Kept(Mutex<HashMap<String, Fetched>>);

impl Kept {
    fn get(&self, url: &str, max_age: Duration) -> Option<Arc<[u8]>> {
        let kept = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let (at, bytes) = kept.get(url)?;
        (at.elapsed() < max_age.min(LONGEST)).then(|| bytes.clone())
    }

    fn put(&self, url: String, bytes: Arc<[u8]>) {
        let mut kept = self.0.lock().unwrap_or_else(|e| e.into_inner());
        kept.retain(|_, (at, _)| at.elapsed() < LONGEST);
        kept.insert(url, (Instant::now(), bytes));
    }
}

impl Inner {
    /// Runs `f` on a fresh instance, on a thread of its own, answering its
    /// fetches with `fetcher` meanwhile. `game_dir` is the game's folder,
    /// for a game setup's calls.
    pub(crate) async fn fetching<R: Send + 'static>(
        self: &Arc<Self>,
        fetcher: &dyn Fetch,
        game_dir: Option<PathBuf>,
        f: impl FnOnce(&mut Store<Call>, &Bindings) -> wasmtime::Result<R> + Send + 'static,
    ) -> std::result::Result<R, String> {
        let (tx, mut requests) = tokio::sync::mpsc::unbounded_channel::<FetchRequest>();
        let (done_tx, mut done) = tokio::sync::oneshot::channel();
        let inner = self.clone();
        std::thread::spawn(move || {
            let fetcher = Fetcher(tx);
            let env = Env {
                game_dir: game_dir.as_deref(),
                fetch: Some(&fetcher),
                ..Env::default()
            };
            let _ = done_tx.send(inner.call_here(env, None, f));
        });
        loop {
            tokio::select! {
                Some(request) = requests.recv() => {
                    let got = self.answer(fetcher, &request.url, request.max_age).await;
                    let _ = request.reply.send(got);
                }
                result = &mut done => {
                    return result.unwrap_or_else(|_| Err("calling it panicked".to_owned()));
                }
            }
        }
    }

    async fn answer(
        &self,
        fetcher: &dyn Fetch,
        url: &str,
        max_age: Option<Duration>,
    ) -> std::result::Result<Arc<[u8]>, String> {
        allowed(self.hosts, url)?;
        if let Some(max_age) = max_age
            && let Some(bytes) = self.kept.get(url, max_age)
        {
            return Ok(bytes);
        }
        let (bytes, _) = fetcher.fetch(url).await.map_err(|e| e.to_string())?;
        let bytes: Arc<[u8]> = bytes.into();
        if max_age.is_some() {
            self.kept.put(url.to_owned(), bytes.clone());
        }
        Ok(bytes)
    }
}
