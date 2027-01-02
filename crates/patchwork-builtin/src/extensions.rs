//! Installing extensions compiled to WebAssembly, for frontends, and
//! loading the installed ones when patchwork opens (see [`crate::register`]).
//! Core keeps the files and records ([`patchwork_core::ext::install`]);
//! this looks inside a component before it's kept, which core can't.
//!
//! Installing is two steps, so frontends can ask the user in between:
//! [`prepare`] gets the component and says what it is and which hosts it
//! fetches from, and [`finish`] keeps it, allowed to fetch from them.
//! Without the `wasm` feature, [`prepare`] says this build can't run
//! them.

use std::path::{Path, PathBuf};

use patchwork_core::ext::install::{self, Listing, Origin};
use patchwork_core::paths::Paths;
use patchwork_core::{Error, Result};

/// What to install.
#[derive(Debug, Clone)]
pub enum Wanted {
    /// The registry's listing: its file, which has to have its hash and
    /// fetch only from the hosts it lists.
    Listed(Listing),
    /// A component at a link the user gave.
    Url(String),
    /// A component the user has.
    File(PathBuf),
}

/// A component got ready to install, for the user to say yes to.
#[derive(Debug)]
pub struct Prepared {
    /// Its id, from the component itself.
    pub id: String,
    /// The registry's version for it, if it's from there.
    pub version: Option<String>,
    pub from: Origin,
    /// Every host it fetches from.
    pub hosts: Vec<String>,
    /// Of `hosts`, those it isn't allowed to fetch from yet: what to ask
    /// the user about. All of them, unless it's installed already.
    pub new_hosts: Vec<String>,
    /// Whether it's an update of an installed one.
    pub update: bool,
    /// Whether it takes the place of an extension built into patchwork.
    pub replaces_builtin: bool,
    bytes: Vec<u8>,
}

/// Whether this build can run extensions compiled to WebAssembly.
pub fn supported() -> bool {
    cfg!(feature = "wasm")
}

/// Whether `id` is the id of an extension built into patchwork, which an
/// installed one of that id takes the place of.
pub fn is_builtin(id: &str) -> bool {
    crate::builtin_ids().contains(&id)
}

/// Gets `wanted` and looks inside it. Nothing is kept until [`finish`].
pub async fn prepare(paths: &Paths, wanted: Wanted) -> Result<Prepared> {
    if !supported() {
        return Err(Error::invalid(tr!("extensions-unsupported")));
    }
    let (bytes, from, version, listing) = match wanted {
        Wanted::Listed(listing) => {
            let bytes = install::download(&listing.url, Some(listing.hash)).await?;
            let version = Some(listing.version.clone());
            (bytes, Origin::Registry, version, Some(listing))
        }
        Wanted::Url(url) => {
            let bytes = install::download(&url, None).await?;
            (bytes, Origin::Url(url), None, None)
        }
        Wanted::File(path) => {
            let bytes = std::fs::read(&path).map_err(|source| Error::Io {
                path: path.clone(),
                source,
            })?;
            let path = std::path::absolute(&path).unwrap_or(path);
            (bytes, Origin::File(path), None, None)
        }
    };
    check(paths, bytes, from, version, listing.as_ref())
}

/// [`prepare`] once it has `bytes`: looks inside them, and checks they're
/// what `listing` says, if they're from the registry.
fn check(
    paths: &Paths,
    bytes: Vec<u8>,
    from: Origin,
    version: Option<String>,
    listing: Option<&Listing>,
) -> Result<Prepared> {
    let label = match &from {
        Origin::Registry => listing.map_or("", |l| l.url.as_str()).to_owned(),
        Origin::Url(url) => url.clone(),
        Origin::File(path) => path.display().to_string(),
    };
    let (id, hosts) = inspect(
        &bytes,
        Path::new(&label),
        Some(&paths.compiled_extensions()),
    )?;
    install::check_id(&id)?;
    if let Some(listing) = listing {
        if listing.id != id {
            return Err(Error::invalid(tr!(
                "extension-not-what-listed",
                listed = listing.id.as_str(),
                id = id.as_str()
            )));
        }
        let unlisted = install::new_hosts(&hosts, &listing.hosts);
        if !unlisted.is_empty() {
            return Err(Error::invalid(tr!(
                "extension-unlisted-hosts",
                id = id.as_str(),
                hosts = unlisted.join(", ")
            )));
        }
    }
    let installed = install::Installed::load(paths)?;
    let allowed = installed
        .get(&id)
        .map(|e| e.hosts.as_slice())
        .unwrap_or(&[]);
    Ok(Prepared {
        new_hosts: install::new_hosts(&hosts, allowed),
        update: installed.get(&id).is_some(),
        replaces_builtin: is_builtin(&id),
        id,
        version,
        from,
        hosts,
        bytes,
    })
}

/// Keeps `prepared`, allowed to fetch from the hosts it said. It's loaded
/// the next time patchwork opens.
pub fn finish(paths: &Paths, prepared: Prepared) -> Result<()> {
    install::install(
        paths,
        &prepared.id,
        &prepared.bytes,
        prepared.from,
        prepared.version,
        prepared.hosts,
    )
}

/// The hosts the installed extension `id` fetches from that it isn't
/// allowed to yet, for [`install::allow_hosts`] once the user says yes.
pub fn hosts_to_allow(paths: &Paths, id: &str) -> Result<Vec<String>> {
    let installed = install::Installed::load(paths)?;
    let record = installed
        .get(id)
        .ok_or_else(|| Error::invalid(patchwork_core::tr!("extension-not-installed", id = id)))?;
    let path = install::file(paths, id);
    let bytes = std::fs::read(&path).map_err(|source| Error::Io {
        path: path.clone(),
        source,
    })?;
    let (_, hosts) = inspect(&bytes, &path, Some(&paths.compiled_extensions()))?;
    Ok(install::new_hosts(&hosts, &record.hosts))
}

/// What a component file says about itself, for writing its registry
/// listing: its id and the hosts it fetches from. Nothing is kept.
pub fn describe(path: &Path) -> Result<(String, Vec<String>)> {
    if !supported() {
        return Err(Error::invalid(tr!("extensions-unsupported")));
    }
    let bytes = std::fs::read(path).map_err(|source| Error::Io {
        path: path.to_owned(),
        source,
    })?;
    inspect(&bytes, path, None)
}

/// The component's id and the hosts it fetches from. Compiling it keeps
/// what's compiled in `compiled`, if given, ready for when it's loaded.
#[cfg(feature = "wasm")]
fn inspect(bytes: &[u8], label: &Path, compiled: Option<&Path>) -> Result<(String, Vec<String>)> {
    let ext = patchwork_wasm::WasmExtension::from_bytes(bytes, label, compiled)?;
    Ok((
        patchwork_core::ext::Extension::id(&ext).to_owned(),
        ext.hosts().to_vec(),
    ))
}

#[cfg(not(feature = "wasm"))]
fn inspect(_: &[u8], _: &Path, _: Option<&Path>) -> Result<(String, Vec<String>)> {
    Err(Error::invalid(tr!("extensions-unsupported")))
}

/// Adds the installed extensions that are turned on to `builder`, except
/// those whose ids are in `taken`, and gives the ids it added. One that
/// can't be loaded, has changed since it was installed, or wants to fetch
/// from a host that wasn't allowed, is left out with a warning.
#[cfg(feature = "wasm")]
pub(crate) fn load_installed(
    mut builder: patchwork_core::Builder,
    taken: &[&'static str],
) -> (patchwork_core::Builder, Vec<&'static str>) {
    use patchwork_core::ext::Extension;
    use patchwork_core::hash::ContentHash;

    let mut ids = Vec::new();
    let paths = builder.paths().clone();
    let installed = match install::Installed::load(&paths) {
        Ok(installed) => installed,
        Err(e) => return (builder.warn(e.to_string()), ids),
    };
    let compiled = paths.compiled_extensions();
    for (id, record) in &installed.extensions {
        if !record.enabled || taken.contains(&id.as_str()) {
            continue;
        }
        let path = install::file(&paths, id);
        let loaded = std::fs::read(&path)
            .map_err(|source| Error::Io {
                path: path.clone(),
                source,
            })
            .and_then(|bytes| {
                if ContentHash::of(&bytes) != record.hash {
                    return Err(Error::invalid(tr!("extension-changed", id = id.as_str())));
                }
                patchwork_wasm::WasmExtension::from_bytes(&bytes, &path, Some(&compiled))
            });
        let ext = match loaded {
            Ok(ext) if ext.id() != id => Err(tr!(
                "extension-not-what-listed",
                listed = id.as_str(),
                id = ext.id()
            )),
            Ok(ext) => Ok(ext),
            Err(e) => Err(e.to_string()),
        };
        match ext {
            Ok(ext) => {
                let more = install::new_hosts(ext.hosts(), &record.hosts);
                if more.is_empty() {
                    ids.push(ext.id());
                    builder = builder.extension(ext);
                } else {
                    let hosts = more.join(", ");
                    builder = builder.warn(tr!(
                        "extension-wants-hosts",
                        id = id.as_str(),
                        hosts = hosts
                    ));
                }
            }
            Err(e) => {
                builder = builder.warn(tr!("extension-left-out", id = id.as_str(), error = e))
            }
        }
    }
    (builder, ids)
}

/// Without the `wasm` feature, only says installed extensions are left
/// out.
#[cfg(not(feature = "wasm"))]
pub(crate) fn load_installed(
    builder: patchwork_core::Builder,
    _taken: &[&'static str],
) -> (patchwork_core::Builder, Vec<&'static str>) {
    let on = install::Installed::load(builder.paths())
        .map(|i| i.extensions.values().filter(|e| e.enabled).count())
        .unwrap_or(0);
    match on {
        0 => (builder, Vec::new()),
        count => (
            builder.warn(tr!("extensions-installed-unsupported", count = count)),
            Vec::new(),
        ),
    }
}

/// The install checks, on the Celeste port in `wasm/`, which is built
/// first (it needs the `wasm32-wasip2` target, which the dev shell has).
/// Only with the `wasm` feature: `cargo test -p patchwork-builtin
/// --features wasm`.
#[cfg(all(test, feature = "wasm"))]
mod tests {
    use std::path::Path;

    use patchwork_core::Patchwork;
    use patchwork_core::hash::ContentHash;

    use super::*;

    fn celeste() -> Vec<u8> {
        let wasm = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../wasm");
        let target = wasm.join("target");
        let status = std::process::Command::new(env!("CARGO"))
            .args([
                "build",
                "--release",
                "--locked",
                "--target",
                "wasm32-wasip2",
            ])
            .args(["-p", "celeste", "--manifest-path"])
            .arg(wasm.join("Cargo.toml"))
            .arg("--target-dir")
            .arg(&target)
            .env_remove("RUSTFLAGS")
            .env_remove("CARGO_ENCODED_RUSTFLAGS")
            .status()
            .expect("cargo runs");
        assert!(status.success(), "building wasm/celeste failed");
        std::fs::read(target.join("wasm32-wasip2/release/celeste.wasm")).unwrap()
    }

    fn listing(bytes: &[u8], id: &str, hosts: &[&str]) -> Listing {
        Listing {
            id: id.into(),
            name: "Celeste".into(),
            description: String::new(),
            version: "1.0".into(),
            url: "https://example.com/celeste.wasm".into(),
            hash: ContentHash::of(bytes),
            hosts: hosts.iter().map(|h| h.to_string()).collect(),
            games: vec![],
            homepage: None,
        }
    }

    #[test]
    fn installs_checks_and_loads() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::rooted(dir.path());
        let bytes = celeste();
        let hosts = ["maddie480.ovh", "everestapi.github.io"];
        let from = || Origin::Registry;
        let version = || Some("1.0".to_owned());

        // the registry has to list it as what it is, with every host
        let wrong_id = listing(&bytes, "other", &hosts);
        let e = check(&paths, bytes.clone(), from(), version(), Some(&wrong_id)).unwrap_err();
        assert!(e.to_string().contains("is extension `celeste`"), "{e}");
        let fewer = listing(&bytes, "celeste", &hosts[..1]);
        let e = check(&paths, bytes.clone(), from(), version(), Some(&fewer)).unwrap_err();
        assert!(e.to_string().contains("everestapi.github.io"), "{e}");

        let good = listing(&bytes, "celeste", &hosts);
        let prepared = check(&paths, bytes.clone(), from(), version(), Some(&good)).unwrap();
        assert_eq!(prepared.id, "celeste");
        assert_eq!(prepared.new_hosts, hosts);
        assert!(!prepared.update);
        assert!(prepared.replaces_builtin == cfg!(feature = "celeste"));
        finish(&paths, prepared).unwrap();

        // installed, it's loaded in place of the built-in one
        let pw = crate::register(Patchwork::builder(paths.clone()))
            .open()
            .unwrap();
        assert!(pw.extensions().any(|e| e == "celeste"));
        drop(pw);
        assert_eq!(
            hosts_to_allow(&paths, "celeste").unwrap(),
            Vec::<String>::new()
        );

        // again, it's an update that asks about nothing
        let again = check(&paths, bytes, from(), version(), Some(&good)).unwrap();
        assert!(again.update);
        assert!(again.new_hosts.is_empty());

        // with a host taken away, it's left out until it's allowed again
        let mut installed = install::Installed::load(&paths).unwrap();
        installed
            .extensions
            .get_mut("celeste")
            .unwrap()
            .hosts
            .truncate(1);
        patchwork_core::fsutil::write_toml(&paths.extensions().join("installed.toml"), &installed)
            .unwrap();
        assert_eq!(
            hosts_to_allow(&paths, "celeste").unwrap(),
            ["everestapi.github.io"]
        );
        let builder = Patchwork::builder(paths.clone());
        let (_, loaded) = load_installed(builder, &[]);
        assert!(loaded.is_empty());
    }
}
