//! Downloads: a record of each one that ran, for frontends to show as a
//! history, and picking a download that broke off back up where it stopped.
//!
//! The history is `<data>/download-history.json`, newest last, trimmed to
//! the last [`HISTORY_LIMIT`]. Records name the host a file came from but
//! never its URL, since download links (Nexus's, say) can carry keys.
//!
//! A download that can be picked up again is written to
//! `<cache>/downloads/partial/<key>.part`, with what the server said about
//! the file beside it (`<key>.json`). The key is the file's source and id
//! when it has them, as a source's links change from one download to the
//! next, or else its URL. The next download of the same file asks for just
//! the rest, but only on the condition (`If-Range`) that the server's file
//! is still the one it started on; if it isn't, the server sends all of it.

use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, SystemTime};

use jiff::Timestamp;
use reqwest::StatusCode;
use reqwest::header::{self, HeaderMap};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::IoContext;
#[cfg(test)]
use crate::event::Silent;
use crate::event::{Event, Reporter};
use crate::source::SourceFile;
use crate::{Error, Result, fsutil};

/// How many downloads the history keeps.
pub const HISTORY_LIMIT: usize = 200;

/// Partial downloads untouched for this long are given up on.
const PARTIAL_MAX_AGE: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// How often [`download`] reports its progress, at most.
const PROGRESS_EVERY: Duration = Duration::from_millis(100);

/// One download, finished or not.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadRecord {
    /// What its progress was reported as: the mod's name in the profile,
    /// or for a link from the browser, `source:id`.
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// The mod's id in its source.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mod_id: Option<String>,
    /// The source file it was, for one known by its source's id for it
    /// (like a link from the browser).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<SourceFile>,
    /// The profile being locked when it was downloaded, if any. Locking it
    /// again tries a failed download again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<Uuid>,
    /// The host it was downloaded from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    pub started: Timestamp,
    pub finished: Timestamp,
    /// How much of the file there is, counting what an earlier try got.
    pub bytes: u64,
    /// How big the file is, when the server said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<u64>,
    /// How much of it an earlier, broken-off try had already got.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub resumed: u64,
    /// Why it failed; none if it didn't.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Whether what it got so far is kept, so trying again carries on
    /// from there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub resumable: bool,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// What a download is for, for its [`DownloadRecord`] and for picking it
/// back up.
#[derive(Debug, Clone, Copy)]
pub(crate) struct DownloadFor<'a> {
    pub name: &'a str,
    pub game: Option<&'a str>,
    pub source: Option<&'a str>,
    pub mod_id: Option<&'a str>,
    pub file: Option<&'a SourceFile>,
    pub profile: Option<Uuid>,
}

impl DownloadFor<'_> {
    /// What tells this file from others across downloads: its source file
    /// when it's one, since a source's links for it change, or its URL.
    fn key(&self, url: &str) -> String {
        match self.file {
            Some(f) => format!("file\0{}\0{}\0{}\0{}", f.game, f.source, f.id, f.file),
            None => format!("url\0{url}"),
        }
    }
}

// The history

static HISTORY_WRITE: Mutex<()> = Mutex::new(());

pub(crate) fn history_file(data: &Path) -> PathBuf {
    data.join("download-history.json")
}

/// The downloads recorded in `<data>`, newest last. A history that can't be
/// read is taken as empty, since it's only for showing.
pub(crate) fn load_history(data: &Path) -> Vec<DownloadRecord> {
    fsutil::read_json(&history_file(data))
        .ok()
        .flatten()
        .unwrap_or_default()
}

pub(crate) fn record(data: &Path, record: DownloadRecord) -> Result<()> {
    let _write = HISTORY_WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let mut history = load_history(data);
    // a file tried again replaces its earlier failure, so the history says
    // how each one stands now rather than every try
    history.retain(|r| {
        r.error.is_none()
            || !(r.name == record.name && r.file == record.file && r.game == record.game)
    });
    history.push(record);
    let over = history.len().saturating_sub(HISTORY_LIMIT);
    history.drain(..over);
    fsutil::write_json(&history_file(data), &history)
}

pub(crate) fn clear_history(data: &Path) -> Result<()> {
    let _write = HISTORY_WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let path = history_file(data);
    match fs::remove_file(&path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e).at(&path),
        _ => Ok(()),
    }
}

// Partial downloads

/// The partial downloads being written to right now, so two downloads of
/// the same file don't write to the same one.
static ACTIVE: LazyLock<Mutex<HashSet<PathBuf>>> = LazyLock::new(Default::default);

/// What the server said about a partly downloaded file, to ask for the rest
/// of that same file.
#[derive(Debug, Serialize, Deserialize)]
struct PartialMeta {
    /// A strong `ETag`, or else `Last-Modified`, for `If-Range`.
    validator: String,
    total: Option<u64>,
}

/// A partial download claimed by one download, freed when it's dropped.
pub(crate) struct Partial {
    pub path: PathBuf,
    meta: PathBuf,
}

impl Drop for Partial {
    fn drop(&mut self) {
        let mut active = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
        active.remove(&self.path);
    }
}

impl Partial {
    /// The partial download for `key` in `dir`, unless another download is
    /// writing to it. Gives up on other partial downloads that are too old
    /// while it's there.
    fn claim(dir: &Path, key: &str) -> Result<Option<Self>> {
        let dir = dir.join("partial");
        fs::create_dir_all(&dir).at(&dir)?;
        let stem = blake3::hash(key.as_bytes()).to_hex();
        let path = dir.join(format!("{}.part", &stem[..32]));
        let meta = path.with_extension("json");
        let mut active = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
        prune(&dir, &active);
        if !active.insert(path.clone()) {
            return Ok(None);
        }
        Ok(Some(Self { path, meta }))
    }

    /// How much of the file there is and how to ask for the rest, if any.
    fn resume_from(&self) -> Option<(u64, PartialMeta)> {
        let meta: PartialMeta = fsutil::read_json(&self.meta).ok().flatten()?;
        let len = fs::metadata(&self.path).ok()?.len();
        (len > 0).then_some((len, meta))
    }

    fn remember(&self, meta: Option<&PartialMeta>) -> Result<()> {
        match meta {
            Some(meta) => fsutil::write_json(&self.meta, meta),
            None => {
                let _ = fs::remove_file(&self.meta);
                Ok(())
            }
        }
    }

    /// Removes the partial download, which is done with.
    pub fn discard(&self) {
        let _ = fs::remove_file(&self.path);
        let _ = fs::remove_file(&self.meta);
    }

    fn keeps(&self) -> bool {
        self.meta.exists()
    }
}

/// Removes partial downloads in `dir` that no download is writing to and
/// that haven't been touched for [`PARTIAL_MAX_AGE`].
fn prune(dir: &Path, active: &HashSet<PathBuf>) {
    let now = SystemTime::now();
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "part") || active.contains(&path) {
            continue;
        }
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| now.duration_since(t).ok())
            .is_some_and(|age| age > PARTIAL_MAX_AGE);
        if old {
            let _ = fs::remove_file(&path);
            let _ = fs::remove_file(path.with_extension("json"));
        }
    }
}

/// Where a download is written: a partial download that outlives it, or a
/// file of its own that's removed once it's dropped.
pub(crate) enum Target {
    Partial(Partial),
    Temp(tempfile::TempPath),
}

impl Target {
    /// A target for downloading `url` for `what` into `dir`: the file's
    /// partial download, or a temporary file if another download has that.
    pub fn new(dir: &Path, url: &str, what: &DownloadFor) -> Result<Self> {
        fs::create_dir_all(dir).at(dir)?;
        if let Some(partial) = Partial::claim(dir, &what.key(url))? {
            return Ok(Self::Partial(partial));
        }
        let tmp = tempfile::Builder::new()
            .suffix(".tmp")
            .tempfile_in(dir)
            .at(dir)?
            .into_temp_path();
        Ok(Self::Temp(tmp))
    }

    pub fn path(&self) -> &Path {
        match self {
            Self::Partial(p) => &p.path,
            Self::Temp(t) => t,
        }
    }

    /// Done with: removes a partial download, which is in the store now or
    /// was no good.
    pub fn finish(&self) {
        if let Self::Partial(p) = self {
            p.discard();
        }
    }
}

/// How a [`download`] went.
#[derive(Debug, Default)]
pub(crate) struct Downloaded {
    pub bytes: u64,
    pub total: Option<u64>,
    pub resumed: u64,
    pub resumable: bool,
}

/// The validator to ask for the rest of a file with, from its response's
/// headers: a strong `ETag`, or else `Last-Modified`. None if the server
/// says it won't send parts.
fn validator(headers: &HeaderMap) -> Option<String> {
    let get = |name| headers.get(name).and_then(|v| v.to_str().ok());
    if get(header::ACCEPT_RANGES).is_some_and(|v| v.eq_ignore_ascii_case("none")) {
        return None;
    }
    get(header::ETAG)
        .filter(|tag| !tag.starts_with("W/"))
        .or_else(|| get(header::LAST_MODIFIED))
        .map(str::to_owned)
}

/// Where a `206 Partial Content` response's part starts, and how big the
/// whole file is, from its `Content-Range` (`bytes 100-199/200`).
fn content_range(headers: &HeaderMap) -> Option<(u64, Option<u64>)> {
    let range = headers.get(header::CONTENT_RANGE)?.to_str().ok()?;
    let (unit, rest) = range.split_once(' ')?;
    if !unit.eq_ignore_ascii_case("bytes") {
        return None;
    }
    let (span, total) = rest.split_once('/')?;
    let start = span.split_once('-')?.0.trim().parse().ok()?;
    Some((start, total.trim().parse().ok()))
}

/// Streams `url` into `target`, reporting its progress as `name`'s. A
/// partial download is carried on from where it got to, if the server can
/// send the rest of the same file. How it went is given whether or not it
/// failed, so the failure can be recorded with how far it got.
pub(crate) async fn download(
    url: &str,
    target: &Target,
    name: &str,
    reporter: &dyn Reporter,
) -> (Downloaded, Result<()>) {
    let mut stats = Downloaded::default();
    let result = download_into(url, target, name, reporter, &mut stats).await;
    if let Target::Partial(partial) = target {
        stats.resumable = result.is_err() && stats.bytes > 0 && partial.keeps();
        if result.is_err() && !stats.resumable {
            partial.discard();
        }
    }
    (stats, result)
}

async fn download_into(
    url: &str,
    target: &Target,
    name: &str,
    reporter: &dyn Reporter,
    stats: &mut Downloaded,
) -> Result<()> {
    let reqwest_error = |result| Error::Reqwest {
        url: url.to_owned(),
        result,
    };
    let partial = match target {
        Target::Partial(p) => Some(p),
        Target::Temp(_) => None,
    };
    let from = partial.and_then(Partial::resume_from);
    let mut response = crate::http_get_with(url, |request| match &from {
        Some((len, meta)) => request
            .header(header::RANGE, format!("bytes={len}-"))
            .header(header::IF_RANGE, &meta.validator),
        None => request,
    })
    .await
    .map_err(reqwest_error)?;
    // the part asked for is past the end: the file's changed under the
    // same validator, so start over
    if from.is_some() && response.status() == StatusCode::RANGE_NOT_SATISFIABLE {
        response = crate::http_get(url).await.map_err(reqwest_error)?;
    }
    let mut response = response.error_for_status().map_err(reqwest_error)?;
    // No mod is a web page; this is a link to a folder or a mod's page, or
    // a host wanting a sign-in.
    if crate::is_web_page(&response) {
        return Err(Error::invalid(format!(
            "{url} sent a web page instead of a file; it may need a sign-in, or link to a \
             page about the file rather than the file itself"
        )));
    }
    let dest = target.path();
    let carry_on = match (&from, response.status()) {
        (Some((len, _)), StatusCode::PARTIAL_CONTENT) => {
            content_range(response.headers()).is_some_and(|(start, _)| start == *len)
        }
        _ => false,
    };
    let mut file = if carry_on {
        let (len, meta) = from.as_ref().expect("carrying on from a partial download");
        stats.resumed = *len;
        stats.bytes = *len;
        stats.total = content_range(response.headers())
            .and_then(|(_, total)| total)
            .or(meta.total);
        fs::OpenOptions::new().append(true).open(dest).at(dest)?
    } else {
        if response.status() == StatusCode::PARTIAL_CONTENT {
            // a part that doesn't start where ours ends is no use
            return Err(Error::invalid(format!(
                "{url} sent part of the file that doesn't follow on from what was downloaded"
            )));
        }
        stats.total = response.content_length();
        if let Some(partial) = partial {
            let meta = validator(response.headers()).map(|validator| PartialMeta {
                validator,
                total: stats.total,
            });
            partial.remember(meta.as_ref())?;
        }
        fs::File::create(dest).at(dest)?
    };
    let total = stats.total;
    let progress = |downloaded| {
        reporter.report(Event::Downloading {
            name: name.to_owned(),
            downloaded,
            total,
        });
    };
    progress(stats.bytes);
    let mut last = std::time::Instant::now();
    while let Some(chunk) = response.chunk().await.map_err(reqwest_error)? {
        file.write_all(&chunk).at(dest)?;
        stats.bytes += chunk.len() as u64;
        if last.elapsed() >= PROGRESS_EVERY {
            last = std::time::Instant::now();
            progress(stats.bytes);
        }
    }
    file.flush().at(dest)?;
    progress(stats.bytes);
    if total.is_some_and(|total| stats.bytes < total) {
        return Err(Error::invalid(format!(
            "the download from {url} stopped before the end of the file"
        )));
    }
    Ok(())
}

/// The record of a download of `url` for `what` that started at `started`.
pub(crate) fn record_of(
    url: &str,
    what: &DownloadFor,
    started: Timestamp,
    stats: &Downloaded,
    error: Option<&Error>,
) -> DownloadRecord {
    DownloadRecord {
        name: what.name.to_owned(),
        game: what.game.map(str::to_owned),
        source: what.source.map(str::to_owned),
        mod_id: what.mod_id.map(str::to_owned),
        file: what.file.cloned(),
        profile: what.profile,
        host: reqwest::Url::parse(url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_owned)),
        started,
        finished: Timestamp::now(),
        bytes: stats.bytes,
        total: stats.total,
        resumed: stats.resumed,
        error: error.map(|e| e.to_string()),
        resumable: stats.resumable,
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::net::TcpListener;
    use std::sync::Arc;

    use super::*;

    /// Answers one request after another with `responses`, each the status
    /// line's rest and headers, and the body, cut short at `send` bytes if
    /// given. Gives the URL and the requests it got.
    fn serve(
        responses: Vec<(&'static str, &'static [u8], Option<usize>)>,
    ) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/mod.zip", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let seen = requests.clone();
        std::thread::spawn(move || {
            for (head, body, send) in responses {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = [0; 2048];
                let n = stream.read(&mut request).unwrap();
                seen.lock()
                    .unwrap()
                    .push(String::from_utf8_lossy(&request[..n]).to_lowercase());
                write!(
                    stream,
                    "HTTP/1.1 {head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                )
                .unwrap();
                let _ = stream.write_all(&body[..send.unwrap_or(body.len())]);
            }
        });
        (url, requests)
    }

    /// Keeps the download progress it's given.
    #[derive(Default)]
    struct Progress(Mutex<Vec<(String, u64, Option<u64>)>>);

    impl Reporter for Progress {
        fn report(&self, event: Event) {
            if let Event::Downloading {
                name,
                downloaded,
                total,
            } = event
            {
                self.0.lock().unwrap().push((name, downloaded, total));
            }
        }
    }

    const FOR: DownloadFor = DownloadFor {
        name: "Mod",
        game: None,
        source: None,
        mod_id: None,
        file: None,
        profile: None,
    };

    #[tokio::test]
    async fn downloads_to_a_file() {
        let tmp = tempfile::tempdir().unwrap();
        let (url, _) = serve(vec![("200 OK", b"zip bytes", None)]);
        let target = Target::new(tmp.path(), &url, &FOR).unwrap();
        let progress = Progress::default();
        let (stats, result) = download(&url, &target, "Mod", &progress).await;
        result.unwrap();
        assert_eq!(fs::read(target.path()).unwrap(), b"zip bytes");
        assert_eq!((stats.bytes, stats.total, stats.resumed), (9, Some(9), 0));
        let seen = progress.0.lock().unwrap();
        // it starts at nothing and ends with all of it, sized from the response
        assert_eq!(seen.first(), Some(&("Mod".to_owned(), 0, Some(9))));
        assert_eq!(seen.last(), Some(&("Mod".to_owned(), 9, Some(9))));
    }

    #[tokio::test]
    async fn web_pages_fail_the_download() {
        let tmp = tempfile::tempdir().unwrap();
        let (url, _) = serve(vec![(
            "200 OK\r\nContent-Type: text/html; charset=utf-8",
            b"<html>a folder</html>",
            None,
        )]);
        let target = Target::new(tmp.path(), &url, &FOR).unwrap();
        let err = download(&url, &target, "Mod", &Silent).await.1.unwrap_err();
        assert!(err.to_string().contains("web page"), "{err}");
        assert!(!target.path().exists());
    }

    #[tokio::test]
    async fn http_errors_fail_the_download() {
        let tmp = tempfile::tempdir().unwrap();
        let (url, _) = serve(vec![("404 Not Found", b"", None)]);
        let target = Target::new(tmp.path(), &url, &FOR).unwrap();
        let err = download(&url, &target, "Mod", &Silent).await.1.unwrap_err();
        assert!(err.to_string().contains("404"), "{err}");
    }

    #[tokio::test]
    async fn a_broken_off_download_carries_on() {
        let tmp = tempfile::tempdir().unwrap();
        let (url, requests) = serve(vec![
            ("200 OK\r\nETag: \"v1\"", b"zip bytes", Some(4)),
            (
                "206 Partial Content\r\nContent-Range: bytes 4-8/9",
                b"bytes",
                None,
            ),
        ]);
        let target = Target::new(tmp.path(), &url, &FOR).unwrap();
        let (stats, result) = download(&url, &target, "Mod", &Silent).await;
        assert!(result.is_err());
        assert!(stats.resumable, "{stats:?}");
        drop(target);

        let target = Target::new(tmp.path(), &url, &FOR).unwrap();
        let (stats, result) = download(&url, &target, "Mod", &Silent).await;
        result.unwrap();
        assert_eq!(fs::read(target.path()).unwrap(), b"zip bytes");
        assert_eq!((stats.bytes, stats.resumed), (9, 4));
        let second = &requests.lock().unwrap()[1];
        assert!(second.contains("range: bytes=4-"), "{second}");
        assert!(second.contains("if-range: \"v1\""), "{second}");
        target.finish();
        assert!(!target.path().exists());
    }

    #[tokio::test]
    async fn a_changed_file_starts_over() {
        let tmp = tempfile::tempdir().unwrap();
        let (url, _) = serve(vec![
            ("200 OK\r\nETag: \"v1\"", b"old bytes", Some(4)),
            // If-Range didn't match, so it's all of the new file
            ("200 OK\r\nETag: \"v2\"", b"new bytes", None),
        ]);
        let target = Target::new(tmp.path(), &url, &FOR).unwrap();
        assert!(download(&url, &target, "Mod", &Silent).await.1.is_err());
        drop(target);
        let target = Target::new(tmp.path(), &url, &FOR).unwrap();
        let (stats, result) = download(&url, &target, "Mod", &Silent).await;
        result.unwrap();
        assert_eq!(fs::read(target.path()).unwrap(), b"new bytes");
        assert_eq!(stats.resumed, 0);
    }

    #[tokio::test]
    async fn without_a_validator_nothing_is_kept() {
        let tmp = tempfile::tempdir().unwrap();
        let (url, _) = serve(vec![("200 OK", b"zip bytes", Some(4))]);
        let target = Target::new(tmp.path(), &url, &FOR).unwrap();
        let (stats, result) = download(&url, &target, "Mod", &Silent).await;
        assert!(result.is_err());
        assert!(!stats.resumable);
        assert!(!target.path().exists());
    }

    fn headers(pairs: &[(header::HeaderName, &str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.insert(name.clone(), value.parse().unwrap());
        }
        map
    }

    #[test]
    fn validators_are_strong_etags_or_last_modified() {
        assert_eq!(
            validator(&headers(&[(header::ETAG, "\"abc\"")])).as_deref(),
            Some("\"abc\"")
        );
        let date = "Wed, 21 Oct 2015 07:28:00 GMT";
        assert_eq!(
            validator(&headers(&[
                (header::ETAG, "W/\"abc\""),
                (header::LAST_MODIFIED, date)
            ]))
            .as_deref(),
            Some(date)
        );
        assert_eq!(validator(&headers(&[(header::ETAG, "W/\"abc\"")])), None);
        assert_eq!(
            validator(&headers(&[
                (header::ETAG, "\"abc\""),
                (header::ACCEPT_RANGES, "none")
            ])),
            None
        );
    }

    #[test]
    fn content_ranges() {
        let range = |v| content_range(&headers(&[(header::CONTENT_RANGE, v)]));
        assert_eq!(range("bytes 100-199/200"), Some((100, Some(200))));
        assert_eq!(range("bytes 100-199/*"), Some((100, None)));
        assert_eq!(range("items 1-2/3"), None);
    }

    fn record(name: &str, error: Option<&str>) -> DownloadRecord {
        DownloadRecord {
            name: name.to_owned(),
            game: Some("g".to_owned()),
            source: None,
            mod_id: None,
            file: None,
            profile: None,
            host: None,
            started: Timestamp::UNIX_EPOCH,
            finished: Timestamp::UNIX_EPOCH,
            bytes: 1,
            total: None,
            resumed: 0,
            error: error.map(str::to_owned),
            resumable: false,
        }
    }

    #[test]
    fn a_file_tried_again_replaces_its_failure() {
        let dir = tempfile::tempdir().unwrap();
        super::record(dir.path(), record("a", Some("broke"))).unwrap();
        super::record(dir.path(), record("b", None)).unwrap();
        super::record(dir.path(), record("a", None)).unwrap();
        let names: Vec<_> = load_history(dir.path())
            .into_iter()
            .map(|r| (r.name, r.error.is_some()))
            .collect();
        assert_eq!(names, [("b".to_owned(), false), ("a".to_owned(), false)]);
    }

    #[test]
    fn the_history_is_trimmed() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..HISTORY_LIMIT + 5 {
            super::record(dir.path(), record(&i.to_string(), None)).unwrap();
        }
        let history = load_history(dir.path());
        assert_eq!(history.len(), HISTORY_LIMIT);
        assert_eq!(history[0].name, "5");
    }

    #[test]
    fn partials_are_claimed_once() {
        let dir = tempfile::tempdir().unwrap();
        let first = Partial::claim(dir.path(), "k").unwrap().unwrap();
        assert!(Partial::claim(dir.path(), "k").unwrap().is_none());
        drop(first);
        assert!(Partial::claim(dir.path(), "k").unwrap().is_some());
    }
}
