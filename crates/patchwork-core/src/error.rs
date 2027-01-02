use std::error::Error as _;
use std::path::{Path, PathBuf};

use crate::fix::{Blocker, Fix};
use crate::hash::ContentHash;
use crate::i18n::and_list;
use crate::lock::LockedMod;
use crate::source::PendingDownload;
use crate::tr;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{}: {source}", path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("{}: {message}", path.display())]
    Parse { path: PathBuf, message: String },
    #[error(
        "{}",
        tr!(
            "error-schema",
            path = path.display().to_string(),
            kind = *kind,
            found = *found,
            supported = *supported
        )
    )]
    Schema {
        kind: &'static str,
        path: PathBuf,
        found: u32,
        supported: u32,
    },
    #[error("{}", reqwest_message(url, result))]
    Reqwest {
        url: String,
        #[source]
        result: reqwest::Error,
    },
    #[error("{}", tr!("error-json", error = .0.to_string()))]
    JsonDecode(#[from] serde_json::Error),
    #[error("{}", tr!("error-unknown-game", id = .0.as_str()))]
    UnknownGame(String),
    #[error("{}", tr!("error-unknown-source", id = .0.as_str()))]
    UnknownSource(String),
    #[error("{}", tr!("error-unknown-deployer", id = .0.as_str()))]
    UnknownDeployer(String),
    #[error("{}", tr!("error-unknown-format", id = .0.as_str()))]
    UnknownFormat(String),
    /// Nothing about an import said which format it's in (see
    /// [`crate::share::ProfileFormat::detect`]).
    #[error("{}", tr!("import-unknown-format"))]
    UnrecognizedImport,
    #[error("{format_id}: {message}")]
    Format { format_id: String, message: String },
    #[error("{}", tr!("error-source", id = source_id.as_str(), error = message.as_str()))]
    Source { source_id: String, message: String },
    /// Nothing of a mod suits the profile: no version for its game
    /// version, loader or system. Locking finds every mod like this before
    /// it gives up, and says so as one [`Error::Blocked`]; see
    /// [`Error::no_fit`].
    #[error("{}", tr!("error-source", id = source_id.as_str(), error = message.as_str()))]
    NoFit { source_id: String, message: String },
    #[error("{}", tr!("error-uuid", error = .0.to_string()))]
    UuidError(#[from] uuid::Error),
    #[error("{}", tr!("error-deployer", id = kind.as_str(), error = message.as_str()))]
    Deployer { kind: String, message: String },
    #[error("{}", tr!("error-extension", id = id.as_str(), error = message.as_str()))]
    Extension { id: String, message: String },
    #[error("{}", tr!("error-busy", path = .0.display().to_string()))]
    Busy(PathBuf),
    #[error("{}", needs_download(.0))]
    NeedsDownload(Vec<PendingDownload>),
    #[error("{}", tr!("error-self-update", error = .0.as_str()))]
    SelfUpdate(String),
    /// Called off through a [`crate::cancel::Cancel`].
    #[error("{}", tr!("error-cancelled"))]
    Cancelled,
    /// Locked mods' files came back different from the ones they were
    /// locked with, at the same version. Usually the mod's host repackaged
    /// it; [`crate::Patchwork::accept_changed`] takes the new file. Never
    /// empty.
    #[error("{}", changed_message(.0))]
    ArtifactChanged(Vec<ArtifactChanged>),
    /// Something's in the way that the user can clear; see
    /// [`crate::fix`]. Raised before anything was changed, so what failed
    /// can be tried again once it's cleared.
    #[error("{0}")]
    Blocked(Box<Blocked>),
    #[error("{0}")]
    Invalid(String),
}

/// What [`Error::ArtifactChanged`] says changed.
#[derive(Debug, Clone, thiserror::Error)]
#[error(
    "{}",
    tr!(
        "error-changed",
        name = name.as_str(),
        expected = expected.short(),
        got = got.short()
    )
)]
pub struct ArtifactChanged {
    /// The mod's key, `<source>:<id>`.
    pub key: String,
    pub name: String,
    pub version: Option<String>,
    pub expected: ContentHash,
    pub got: ContentHash,
    /// Whether it's one of the profile's own mods, under `name`, rather
    /// than something one of them depends on.
    pub in_profile: bool,
    /// Whether the profile pins its version.
    pub pinned: bool,
}

/// What [`Error::Blocked`] says is in the way.
#[derive(Debug, thiserror::Error)]
#[error("{message}")]
pub struct Blocked {
    /// What went wrong, in a sentence, for where only a message fits.
    pub message: String,
    pub blocker: Blocker,
}

impl Error {
    /// [`Error::Blocked`]: `message` for where only a message fits, and
    /// `title`, `detail` and `fix` for the [`Blocker`].
    pub fn blocked(
        message: impl Into<String>,
        title: impl Into<String>,
        detail: impl Into<String>,
        fix: Fix,
    ) -> Self {
        Self::blocked_by(message, Blocker::new(title, detail, fix))
    }

    /// [`Error::Blocked`] by `blocker`, with `message` for where only a
    /// message fits.
    pub fn blocked_by(message: impl Into<String>, blocker: Blocker) -> Self {
        Error::Blocked(Box::new(Blocked {
            message: message.into(),
            blocker,
        }))
    }

    /// What's in the way, and what clears it, for errors the user can do
    /// something about.
    pub fn blocker(&self) -> Option<Blocker> {
        match self {
            Error::Blocked(b) => Some(b.blocker.clone()),
            Error::ArtifactChanged(changed) => Some(changed_blocker(changed)),
            Error::Schema {
                kind,
                path,
                found,
                supported,
            } => Some(Blocker::new(
                tr!("schema-title"),
                tr!(
                    "schema-detail",
                    path = path.display().to_string(),
                    kind = *kind,
                    found = *found,
                    supported = *supported
                ),
                Fix::UpdatePatchwork,
            )),
            _ => None,
        }
    }

    /// The fix to suggest for the error, if there is one; see
    /// [`Error::blocker`].
    pub fn fix(&self) -> Option<Fix> {
        self.blocker()?.fixes.into_iter().next()
    }

    /// [`Error::NoFit`]: `message` says which mod has nothing for what,
    /// like "sodium has no version for Minecraft 1.21.1 with Fabric".
    pub fn no_fit(source_id: impl Into<String>, message: impl Into<String>) -> Self {
        Error::NoFit {
            source_id: source_id.into(),
            message: message.into(),
        }
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Error::Invalid(message.into())
    }

    pub fn parse(path: impl Into<PathBuf>, message: impl ToString) -> Self {
        Error::Parse {
            path: path.into(),
            message: message.to_string(),
        }
    }
}

impl ArtifactChanged {
    /// `locked` (one of the profile's own mods if `in_profile`), whose file
    /// hashes to `got` now.
    pub fn new(locked: &LockedMod, got: ContentHash, in_profile: bool) -> Self {
        ArtifactChanged {
            key: locked.key(),
            name: locked.name.clone(),
            version: locked.version.clone(),
            expected: locked.hash,
            got,
            in_profile,
            pinned: locked.requested.is_some(),
        }
    }
}

/// What went wrong with a request, with its causes: reqwest's own message
/// ("error sending request") leaves out why, like the connection being
/// reset or the name not resolving. The URL's left out, being shown already.
/// What [`Error::Reqwest`] says: the URL and what went wrong, or, when
/// it's being offline that did, just which host couldn't be reached, rather
/// than a long DNS error for every mod.
fn reqwest_message(url: &str, e: &reqwest::Error) -> String {
    if crate::net::is_offline_error(e) {
        let host = reqwest::Url::parse(url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_owned))
            .unwrap_or_else(|| url.to_owned());
        return tr!("error-offline", host = host);
    }
    format!("{url}: {}", reqwest_cause(e))
}

fn reqwest_cause(e: &reqwest::Error) -> String {
    let mut message = e.to_string();
    if let Some(url) = e.url() {
        message = message.replace(&format!(" for url ({url})"), "");
    }
    let mut source = e.source();
    while let Some(cause) = source {
        let text = cause.to_string();
        if !message.ends_with(&text) {
            message = format!("{message}: {text}");
        }
        source = cause.source();
    }
    message
}

fn changed_message(changed: &[ArtifactChanged]) -> String {
    match changed {
        [one] => one.to_string(),
        _ => tr!(
            "error-changed-many",
            names = and_list(
                &changed
                    .iter()
                    .map(|c| format!("`{}`", c.name))
                    .collect::<Vec<_>>()
            )
        ),
    }
}

/// What [`Error::ArtifactChanged`] is in the way of: every fix applies to
/// all the mods, so updating is only offered if none is pinned, and
/// removing if they're all the profile's own.
fn changed_blocker(changed: &[ArtifactChanged]) -> Blocker {
    let keys: Vec<String> = changed.iter().map(|c| c.key.clone()).collect();
    let names: Vec<String> = changed.iter().map(|c| c.name.clone()).collect();
    let (title, detail) = match changed {
        [ArtifactChanged { name, version, .. }] => {
            let name = name.as_str();
            let detail = match version {
                Some(v) => tr!("changed-detail-version", name = name, version = v.as_str()),
                None => tr!("changed-detail", name = name),
            };
            (tr!("changed-title", name = name), detail)
        }
        _ => (
            tr!("changed-title-many", count = changed.len()),
            tr!("changed-detail-many", names = and_list(&names)),
        ),
    };
    let mut fixes = vec![Fix::AcceptChanged {
        keys: keys.clone(),
        names: names.clone(),
    }];
    if changed.iter().all(|c| !c.pinned) {
        fixes.push(Fix::UpdateMods {
            keys,
            names: names.clone(),
        });
    }
    if changed.iter().all(|c| c.in_profile) {
        fixes.push(Fix::RemoveMods { names });
    }
    Blocker::with_fixes(title, detail, fixes)
}

fn needs_download(pending: &[PendingDownload]) -> String {
    let mut message = tr!("error-needs-download", count = pending.len());
    for p in pending {
        message.push_str(&format!("\n  {}: {}", p.name, p.page));
        if let Some(expect) = &p.expect {
            message.push_str(&format!(" ({})", expect.name));
        }
    }
    message
}

/// Attaches the offending path to I/O errors.
pub trait IoContext<T> {
    fn at(self, path: &Path) -> Result<T>;
}

impl<T> IoContext<T> for std::io::Result<T> {
    fn at(self, path: &Path) -> Result<T> {
        self.map_err(|source| Error::Io {
            path: path.to_owned(),
            source,
        })
    }
}
