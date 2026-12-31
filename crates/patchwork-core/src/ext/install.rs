//! Extensions installed from outside the build: WebAssembly components the
//! registry lists (`extensions/<id>.toml`), or that the user gave by link
//! or file, kept in `<data>/extensions/` with a record of each in
//! `installed.toml`.
//!
//! Core only keeps the files and the records; it can't run them. Frontends
//! install through `patchwork-builtin`, which looks inside a component
//! (its id, and the hosts it fetches from) before anything is kept, and
//! loads the installed ones each time patchwork opens.
//!
//! An installed extension may fetch only from the hosts the user allowed
//! when it was installed ([`InstalledExt::hosts`]). A version that wants
//! more isn't loaded until they're allowed too.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::hash::ContentHash;
use crate::paths::Paths;
use crate::registry::Registry;
use crate::{Error, Result, fsutil, tr};

/// The registry kind that lists extensions to install.
pub const KIND: &str = "extensions";

/// An extension the registry offers (`extensions/<id>.toml`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Listing {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// The version `url` gives, for people; `hash` is what tells versions
    /// apart.
    pub version: String,
    /// Where the component (`.wasm`) is downloaded from: https only.
    pub url: String,
    /// BLAKE3 of the component, which a download has to match.
    pub hash: ContentHash,
    /// The hosts it fetches from. A component that says it fetches from
    /// any other isn't installed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hosts: Vec<String>,
    /// The games it's for, by id, for people looking for one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub games: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
}

/// Every extension the registry lists, by id, and the entries that aren't
/// valid listings.
pub fn listings(registry: &Registry) -> (Vec<Listing>, Vec<Error>) {
    let mut found = Vec::new();
    let mut problems = Vec::new();
    for id in registry.data_ids(KIND) {
        match listing(registry, id) {
            Ok(listing) => found.push(listing),
            Err(e) => problems.push(e),
        }
    }
    (found, problems)
}

/// The registry's listing for `id`.
pub fn listing(registry: &Registry, id: &str) -> Result<Listing> {
    let entry = registry
        .data(KIND, id)
        .ok_or_else(|| Error::invalid(tr!("extension-not-listed", id = id)))?;
    let invalid = |message: String| Error::parse(format!("{KIND}/{id}.toml"), message);
    let listing: Listing = entry
        .value
        .clone()
        .try_into()
        .map_err(|e: toml::de::Error| invalid(e.message().to_owned()))?;
    if listing.id != id {
        return Err(invalid(format!("its id is `{}`", listing.id)));
    }
    check_id(id)?;
    if !listing.url.starts_with("https://") {
        return Err(invalid(format!("{} isn't an https link", listing.url)));
    }
    Ok(listing)
}

/// Extension ids name files, so they're kept to lowercase letters, digits,
/// `-` and `_`.
pub fn check_id(id: &str) -> Result<()> {
    let ok = !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_');
    match ok {
        true => Ok(()),
        false => Err(Error::invalid(tr!("extension-bad-id", id = id))),
    }
}

/// Where an installed extension came from, so it knows where to look for
/// updates. Kept as `registry`, the link, or the file's (absolute) path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum Origin {
    /// The registry's listing of the same id.
    Registry,
    /// A link the user gave.
    Url(String),
    /// A file the user gave, by its path then.
    File(PathBuf),
}

impl From<String> for Origin {
    fn from(s: String) -> Self {
        if s == "registry" {
            Origin::Registry
        } else if s.starts_with("https://") || s.starts_with("http://") {
            Origin::Url(s)
        } else {
            Origin::File(s.into())
        }
    }
}

impl From<Origin> for String {
    fn from(origin: Origin) -> Self {
        origin.to_string()
    }
}

impl std::fmt::Display for Origin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Origin::Registry => f.write_str("registry"),
            Origin::Url(url) => f.write_str(url),
            Origin::File(path) => write!(f, "{}", path.display()),
        }
    }
}

/// What's kept about one installed extension.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledExt {
    /// The registry's version for it, when it came from there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// BLAKE3 of `<data>/extensions/<id>.wasm`, which has to match for it
    /// to be loaded.
    pub hash: ContentHash,
    pub from: Origin,
    /// Off keeps it installed without loading it.
    #[serde(default = "yes")]
    pub enabled: bool,
    /// The hosts the user allowed it to fetch from.
    #[serde(default)]
    pub hosts: Vec<String>,
    /// When it was installed (or updated), Unix seconds.
    #[serde(default)]
    pub installed: u64,
}

fn yes() -> bool {
    true
}

/// `<data>/extensions/installed.toml`: every installed extension, by id.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Installed {
    #[serde(flatten)]
    pub extensions: BTreeMap<String, InstalledExt>,
}

impl Installed {
    pub fn load(paths: &Paths) -> Result<Self> {
        Ok(fsutil::read_toml(&record(paths))?.unwrap_or_default())
    }

    fn save(&self, paths: &Paths) -> Result<()> {
        fsutil::write_toml(&record(paths), self)
    }

    pub fn get(&self, id: &str) -> Option<&InstalledExt> {
        self.extensions.get(id)
    }

    /// Those that came from the registry and whose listing is for another
    /// file now: `(id, installed, listing)`.
    pub fn updates<'a>(
        &'a self,
        listings: &'a [Listing],
    ) -> impl Iterator<Item = (&'a str, &'a InstalledExt, &'a Listing)> {
        self.extensions.iter().filter_map(|(id, ext)| {
            let listing = listings.iter().find(|l| l.id == *id)?;
            (ext.from == Origin::Registry && ext.hash != listing.hash).then_some((
                id.as_str(),
                ext,
                listing,
            ))
        })
    }
}

fn record(paths: &Paths) -> PathBuf {
    paths.extensions().join("installed.toml")
}

/// Where the installed extension `id`'s component is kept.
pub fn file(paths: &Paths, id: &str) -> PathBuf {
    paths.extensions().join(format!("{id}.wasm"))
}

/// Of `wanted`, the hosts `allowed` doesn't have (ignoring ASCII case).
pub fn new_hosts(wanted: &[String], allowed: &[String]) -> Vec<String> {
    wanted
        .iter()
        .filter(|w| !allowed.iter().any(|a| a.eq_ignore_ascii_case(w)))
        .cloned()
        .collect()
}

/// Downloads `url`, which has to be `hash` when one is given.
pub async fn download(url: &str, hash: Option<ContentHash>) -> Result<Vec<u8>> {
    let reqwest_error = |result| Error::Reqwest {
        url: url.to_owned(),
        result,
    };
    let response = crate::http_get(url)
        .await
        .and_then(|r| r.error_for_status())
        .map_err(reqwest_error)?;
    if crate::is_web_page(&response) {
        return Err(Error::invalid(tr!("extension-web-page", url = url)));
    }
    let bytes = response.bytes().await.map_err(reqwest_error)?.to_vec();
    if let Some(hash) = hash {
        let got = ContentHash::of(&bytes);
        if got != hash {
            return Err(Error::invalid(tr!(
                "extension-hash-mismatch",
                url = url,
                expected = hash.to_string(),
                got = got.to_string()
            )));
        }
    }
    Ok(bytes)
}

/// Keeps `bytes` as the installed extension `id`, replacing any version
/// already there, with `hosts` the ones it may fetch from. Whoever calls
/// this has looked inside the component, so it really is `id`, and asked
/// the user about `hosts`.
pub fn install(
    paths: &Paths,
    id: &str,
    bytes: &[u8],
    from: Origin,
    version: Option<String>,
    hosts: Vec<String>,
) -> Result<()> {
    check_id(id)?;
    let mut installed = Installed::load(paths)?;
    let enabled = installed.get(id).is_none_or(|e| e.enabled);
    fsutil::atomic_write(&file(paths, id), bytes)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    installed.extensions.insert(
        id.to_owned(),
        InstalledExt {
            version,
            hash: ContentHash::of(bytes),
            from,
            enabled,
            hosts,
            installed: now,
        },
    );
    installed.save(paths)
}

/// Removes the installed extension `id`. What it kept for profiles stays
/// in them, as with any extension a build doesn't have.
pub fn remove(paths: &Paths, id: &str) -> Result<()> {
    let mut installed = Installed::load(paths)?;
    if installed.extensions.remove(id).is_none() {
        return Err(Error::invalid(tr!("extension-not-installed", id = id)));
    }
    let path = file(paths, id);
    match std::fs::remove_file(&path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(source) => return Err(Error::Io { path, source }),
    }
    installed.save(paths)
}

/// Turns the installed extension `id` on or off.
pub fn set_enabled(paths: &Paths, id: &str, enabled: bool) -> Result<()> {
    edit(paths, id, |ext| ext.enabled = enabled)
}

/// Lets the installed extension `id` fetch from `hosts` too.
pub fn allow_hosts(paths: &Paths, id: &str, hosts: &[String]) -> Result<()> {
    edit(paths, id, |ext| {
        let more = new_hosts(hosts, &ext.hosts);
        ext.hosts.extend(more);
    })
}

fn edit(paths: &Paths, id: &str, change: impl FnOnce(&mut InstalledExt)) -> Result<()> {
    let mut installed = Installed::load(paths)?;
    let ext = installed
        .extensions
        .get_mut(id)
        .ok_or_else(|| Error::invalid(tr!("extension-not-installed", id = id)))?;
    change(ext);
    installed.save(paths)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths() -> (tempfile::TempDir, Paths) {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::rooted(dir.path());
        (dir, paths)
    }

    #[test]
    fn install_keeps_the_file_and_record() {
        let (_dir, paths) = paths();
        install(
            &paths,
            "celeste",
            b"one",
            Origin::Registry,
            Some("1.0".into()),
            vec!["maddie480.ovh".into()],
        )
        .unwrap();
        assert_eq!(std::fs::read(file(&paths, "celeste")).unwrap(), b"one");
        let installed = Installed::load(&paths).unwrap();
        let ext = installed.get("celeste").unwrap();
        assert_eq!(ext.hash, ContentHash::of(b"one"));
        assert!(ext.enabled);
        assert_eq!(ext.hosts, ["maddie480.ovh"]);

        // turned off, it stays off when updated
        set_enabled(&paths, "celeste", false).unwrap();
        install(&paths, "celeste", b"two", Origin::Registry, None, vec![]).unwrap();
        let installed = Installed::load(&paths).unwrap();
        assert!(!installed.get("celeste").unwrap().enabled);

        remove(&paths, "celeste").unwrap();
        assert!(!file(&paths, "celeste").exists());
        assert!(Installed::load(&paths).unwrap().extensions.is_empty());
        assert!(remove(&paths, "celeste").is_err());
    }

    #[test]
    fn origins_are_plain_strings() {
        for origin in [
            Origin::Registry,
            Origin::Url("https://example.com/x.wasm".into()),
            Origin::File("/home/me/x.wasm".into()),
        ] {
            assert_eq!(Origin::from(String::from(origin.clone())), origin);
        }
    }

    #[test]
    fn ids_name_files() {
        assert!(check_id("my-ext_2").is_ok());
        for bad in ["", "../x", "A", "a.b", "a/b"] {
            assert!(check_id(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn hosts_are_allowed_once() {
        let (_dir, paths) = paths();
        install(
            &paths,
            "x",
            b"",
            Origin::Registry,
            None,
            vec!["a.com".into()],
        )
        .unwrap();
        allow_hosts(&paths, "x", &["A.com".into(), "b.com".into()]).unwrap();
        let installed = Installed::load(&paths).unwrap();
        assert_eq!(installed.get("x").unwrap().hosts, ["a.com", "b.com"]);
        assert_eq!(
            new_hosts(&["a.com".into(), "c.com".into()], &["A.COM".into()]),
            ["c.com"]
        );
    }

    #[test]
    fn listings_and_updates() {
        let mut registry = Registry::default();
        let hash = ContentHash::of(b"new");
        registry.add_data(
            KIND,
            "celeste",
            &format!(
                r#"id = "celeste"
name = "Celeste"
version = "1.1"
url = "https://example.com/celeste.wasm"
hash = "{hash}"
hosts = ["maddie480.ovh"]
games = ["celeste"]
"#
            ),
        );
        registry.add_data(
            KIND,
            "plain",
            r#"id = "plain"
name = "Plain"
version = "1"
url = "http://example.com/plain.wasm"
hash = "00"
"#,
        );
        let (found, problems) = listings(&registry);
        assert_eq!(found.len(), 1);
        assert_eq!(problems.len(), 1);
        assert_eq!(found[0].hosts, ["maddie480.ovh"]);

        let mut installed = Installed::default();
        let old = InstalledExt {
            version: Some("1.0".into()),
            hash: ContentHash::of(b"old"),
            from: Origin::Registry,
            enabled: true,
            hosts: vec![],
            installed: 0,
        };
        installed.extensions.insert("celeste".into(), old.clone());
        let updates: Vec<_> = installed.updates(&found).map(|(id, ..)| id).collect();
        assert_eq!(updates, ["celeste"]);

        // one from a file isn't the registry's to update
        let file = InstalledExt {
            from: Origin::File("/x.wasm".into()),
            ..old
        };
        installed.extensions.insert("celeste".into(), file);
        assert_eq!(installed.updates(&found).count(), 0);
    }
}
