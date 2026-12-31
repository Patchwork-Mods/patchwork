//! Extensions compiled to WebAssembly: components written with the
//! `patchwork-ext` SDK (`wasm/` in the repository) against
//! `wit/extension.wit`, loaded at runtime and registered like the built-in
//! ones.
//!
//! A [`WasmExtension`] wraps each of the component's hooks in core's trait
//! for it ([`Deployer`], [`Check`], [`ModTransform`],
//! [`GameSetup`](patchwork_core::game_setup::GameSetup),
//! [`Source`](patchwork_core::source::Source)), so core can't tell
//! them from built-in ones. Every call gets a fresh instance, which keeps
//! hooks as stateless as core's traits expect them to be and lets calls run
//! side by side. The component only sees what the call is about:
//!
//! - the game's files through [`GameFiles`] (`game-files`, and
//!   `read-game-file-at` for their contents, a piece at a time), and mods'
//!   through the `read-mod-file*` and `peek-*` host functions, which only
//!   know the mods it was given;
//! - a build's `out` and `cache` folders, as `/out` and `/cache`, which are
//!   the only filesystem it has;
//! - in a game setup's calls, the game's folder's files, through
//!   `read-game-file`;
//! - the network only through `fetch`, only from the hosts it says it
//!   fetches from, and only in a game setup's `plan` and `versions` and a
//!   source's calls (`fetch-cached` keeps answers for a while, since
//!   nothing in an instance outlives its call);
//! - no environment variables or clock beyond what WASI gives every
//!   component.
//!
//! A call that keeps the component busy for over 30 seconds is stopped,
//! except a build, which is stopped when the deploy is cancelled instead
//! (see [`limits`]).
//!
//! See "WebAssembly extensions" in `docs/design/extensions.md`.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use patchwork_core::action::Fetch;
use patchwork_core::cancel::Cancel;
use patchwork_core::check::{Check, CheckContext, Problem};
use patchwork_core::deploy::{
    BuildContext, DeployContext, Deployer, DesiredState, Dest, GameFiles, InstalledMod, Placement,
    RootId, Src,
};
use patchwork_core::event::{Event, Reporter};
use patchwork_core::ext::{Extension, Registrar};
use patchwork_core::hash::ContentHash;
use patchwork_core::i18n::{self, Catalog, FluentArgs};
use patchwork_core::issue::Severity;
use patchwork_core::options::{ModContext, ModPeek, ModTransform, Transformed};
use patchwork_core::relpath::RelPath;
use patchwork_core::{Error, Result};
use wasmtime::component::{Component, HasSelf, Linker, ResourceTable};
use wasmtime::{Engine, Store, StoreLimits, StoreLimitsBuilder, UpdateDeadline};
use wasmtime_wasi::{FsPerms, WasiCtx, WasiCtxBuilder, WasiCtxView, WasiView};

mod bindings {
    wasmtime::component::bindgen!({
        path: "wit",
        world: "extension",
    });
}

use bindings::patchwork::extension::{host, types as wit};
use bindings::{Extension as Bindings, ExtensionPre};

mod fetch;
mod limits;
mod setup;
mod source;

use fetch::{Fetcher, HttpFetch, Kept};
use setup::{Stamp, WasmGameSetup};
use source::WasmSource;

/// The most memory one call's instance can have. Extensions that need
/// more belong in patchwork itself, for now.
const MEMORY_LIMIT: usize = 1 << 30;

/// An extension loaded from a WebAssembly component.
pub struct WasmExtension {
    id: &'static str,
    state_version: u32,
    hooks: bindings::exports::patchwork::extension::meta::Registered,
    inner: Arc<Inner>,
    fetcher: Arc<dyn Fetch>,
}

struct Inner {
    id: &'static str,
    /// The hosts it says it fetches from.
    hosts: &'static [String],
    path: PathBuf,
    engine: Engine,
    pre: ExtensionPre<Call>,
    /// The extension's messages, made `'static` when it's loaded, since
    /// core's catalogs are.
    messages: Catalog,
    /// What `fetch-cached` fetched.
    kept: Kept,
    /// How many epoch ticks a call other than a build can keep it busy
    /// for: [`limits::BUSY_TICKS`], less in tests.
    busy_ticks: u64,
}

impl WasmExtension {
    /// Compiles the component at `path` and asks it what it is.
    pub fn load(path: &Path) -> Result<Self> {
        Self::load_with(path, None)
    }

    /// [`WasmExtension::load`], keeping what it compiles in `compiled` for
    /// next time (see [`WasmExtension::from_bytes`]).
    pub fn load_with(path: &Path, compiled: Option<&Path>) -> Result<Self> {
        let bytes = std::fs::read(path).map_err(|source| Error::Io {
            path: path.to_owned(),
            source,
        })?;
        Self::from_bytes(&bytes, path, compiled)
    }

    /// Compiles the component `bytes` and asks it what it is. `path` is
    /// where it's from, for messages. With `compiled`, what's compiled is
    /// kept in that folder (named by the component's hash and what
    /// compiled it), and used instead of compiling it again; entries
    /// unused for a month are removed.
    pub fn from_bytes(bytes: &[u8], path: &Path, compiled: Option<&Path>) -> Result<Self> {
        let fail = |message: String| Error::Extension {
            id: path.display().to_string(),
            message,
        };
        let engine = limits::engine().clone();
        let component = compile(&engine, bytes, compiled).map_err(|e| fail(e.to_string()))?;
        let mut linker = Linker::new(&engine);
        wasmtime_wasi::p2::add_to_linker_sync(&mut linker).map_err(|e| fail(e.to_string()))?;
        host::add_to_linker::<_, HasSelf<Call>>(&mut linker, |call| call)
            .map_err(|e| fail(e.to_string()))?;
        let pre = linker
            .instantiate_pre(&component)
            .map_err(|e| fail(format!("it isn't a patchwork extension: {e}")))?;
        let pre = ExtensionPre::new(pre).map_err(|e| fail(e.to_string()))?;
        let mut inner = Inner {
            id: "",
            hosts: &[],
            path: path.to_owned(),
            engine,
            pre,
            messages: &[],
            kept: Kept::default(),
            busy_ticks: limits::BUSY_TICKS,
        };
        let (id, state_version, hooks, messages) = inner
            .call(Env::default(), None, |store, ext| {
                let meta = ext.patchwork_extension_meta();
                Ok((
                    meta.call_id(&mut *store)?,
                    meta.call_state_version(&mut *store)?,
                    meta.call_hooks(&mut *store)?,
                    meta.call_messages(&mut *store)?,
                ))
            })
            .map_err(|e| fail(e.to_string()))?;
        let id: &'static str = Box::leak(id.into_boxed_str());
        let messages: Vec<(&'static str, &'static str)> = messages
            .into_iter()
            .map(|(lang, ftl)| {
                let lang: &'static str = Box::leak(lang.into_boxed_str());
                let ftl: &'static str = Box::leak(ftl.into_boxed_str());
                (lang, ftl)
            })
            .collect();
        inner.id = id;
        inner.messages = Box::leak(messages.into_boxed_slice());
        inner.hosts = Box::leak(hooks.hosts.clone().into_boxed_slice());
        Ok(Self {
            id,
            state_version,
            hooks,
            inner: Arc::new(inner),
            fetcher: Arc::new(HttpFetch),
        })
    }

    /// Has its game setups and sources fetch with `fetcher` instead of straight from
    /// the internet (with nothing kept), as core's actions do.
    pub fn with_fetcher(mut self, fetcher: Arc<dyn Fetch>) -> Self {
        self.fetcher = fetcher;
        self
    }

    /// Every `.wasm` file directly in `dir`, by name, or `dir` itself if
    /// it's a file. Ones that fail to load are given back as errors, so one
    /// broken extension doesn't stop the rest.
    pub fn load_all(dir: &Path) -> Vec<Result<Self>> {
        if dir.is_file() {
            return vec![Self::load(dir)];
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut paths: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "wasm"))
            .collect();
        paths.sort();
        paths.iter().map(|p| Self::load(p)).collect()
    }

    /// Where it was loaded from.
    pub fn path(&self) -> &Path {
        &self.inner.path
    }

    /// The hosts it says it fetches from, the only ones it can.
    pub fn hosts(&self) -> &[String] {
        self.inner.hosts
    }
}

/// How long a compiled component is kept without being used.
const KEEP_COMPILED: std::time::Duration = std::time::Duration::from_secs(30 * 24 * 60 * 60);

/// Compiles `bytes` for `engine`, or gets what an earlier call kept in
/// `compiled`.
fn compile(engine: &Engine, bytes: &[u8], compiled: Option<&Path>) -> wasmtime::Result<Component> {
    let Some(dir) = compiled else {
        return Component::new(engine, bytes);
    };
    let kept = dir.join(format!("{}.cwasm", compiled_name(engine, bytes)));
    // read rather than mapped, so a file changed under a running patchwork
    // can't take it down
    if let Ok(kept_bytes) = std::fs::read(&kept) {
        // SAFETY: `deserialize` trusts the bytes to be what wasmtime
        // wrote. They're in patchwork's own cache, written below, and
        // checked by wasmtime to be for this engine's version and
        // settings; anyone who can change them there can change patchwork
        // itself.
        if let Ok(component) = unsafe { Component::deserialize(engine, &kept_bytes) } {
            // marks it used, for pruning
            let _ = File::options()
                .write(true)
                .open(&kept)
                .and_then(|f| f.set_modified(std::time::SystemTime::now()));
            return Ok(component);
        }
    }
    let component = Component::new(engine, bytes)?;
    if let Ok(serialized) = component.serialize() {
        let _ = std::fs::create_dir_all(dir);
        let _ = patchwork_core::fsutil::atomic_write(&kept, &serialized);
        prune_compiled(dir);
    }
    Ok(component)
}

/// The name a compiled `bytes` is kept by: the component's hash and what
/// compiled it, since a new build of patchwork can't use an old one's.
fn compiled_name(engine: &Engine, bytes: &[u8]) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    engine.precompile_compatibility_hash().hash(&mut hasher);
    format!("{}-{:016x}", ContentHash::of(bytes), hasher.finish())
}

/// Removes compiled components in `dir` that haven't been used for
/// [`KEEP_COMPILED`].
fn prune_compiled(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > KEEP_COMPILED);
        if old && path.extension().is_some_and(|e| e == "cwasm") {
            let _ = std::fs::remove_file(path);
        }
    }
}

impl Extension for WasmExtension {
    fn id(&self) -> &'static str {
        self.id
    }

    fn state_version(&self) -> u32 {
        self.state_version
    }

    fn register(&self, ext: &mut Registrar<'_>) {
        for kind in &self.hooks.deployers {
            ext.deployer(WasmDeployer {
                inner: self.inner.clone(),
                kind: kind.clone(),
            });
        }
        for name in &self.hooks.checks {
            let name: &'static str = Box::leak(name.clone().into_boxed_str());
            ext.check(
                name,
                WasmCheck {
                    inner: self.inner.clone(),
                    name,
                },
            );
        }
        for name in &self.hooks.transforms {
            let name: &'static str = Box::leak(name.clone().into_boxed_str());
            ext.mod_transform(
                name,
                WasmTransform {
                    inner: self.inner.clone(),
                    name,
                },
            );
        }
        for info in &self.hooks.game_setups {
            let setup = WasmGameSetup::new(self.inner.clone(), info.clone(), self.fetcher.clone());
            ext.game_setup(setup.name, setup);
        }
        for info in &self.hooks.sources {
            ext.source(WasmSource::new(
                self.inner.clone(),
                info.clone(),
                self.fetcher.clone(),
            ));
        }
    }
}

/// What host functions can see during one call: borrowed from the hook's
/// arguments, for as long as the call lasts.
#[derive(Default, Clone, Copy)]
struct Env<'a> {
    game: Option<&'a GameFiles<'a>>,
    mods: &'a [InstalledMod],
    peek: Option<&'a ModPeek<'a>>,
    cancel: Option<&'a Cancel>,
    /// The game's folder, for a game setup's calls.
    game_dir: Option<&'a Path>,
    /// For a game setup's `plan` and `versions`, and a source's calls.
    fetch: Option<&'a Fetcher>,
    /// A build's progress goes here.
    reporter: Option<&'a dyn Reporter>,
    /// A build's `out` folder, for `set-executable`.
    out: Option<&'a Path>,
}

/// One call's store data.
struct Call {
    wasi: WasiCtx,
    table: ResourceTable,
    limits: StoreLimits,
    /// The call's [`Env`], with its lifetime erased: see [`Inner::call`].
    env: Env<'static>,
    messages: Catalog,
    /// The game's files `read-game-file` was asked for, and what they were
    /// like, so a game setup's status can be kept until they change.
    reads: Vec<(PathBuf, Stamp)>,
    /// Files read a piece at a time (`read-*-file-at`), kept open for the
    /// next piece.
    open: HashMap<PathBuf, File>,
}

impl WasiView for Call {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

/// Folders a build can write to: `(out, cache)`. Only builds have them,
/// so they're also what exempts a call from [`limits::BUSY_LIMIT`].
type BuildDirs<'a> = Option<(&'a Path, &'a Path)>;

impl Inner {
    /// Runs `f` on a fresh instance that can see `env` and, for a build,
    /// its folders.
    ///
    /// It runs on a thread of its own: WASI's blocking calls (writing a
    /// file, say) start a Tokio runtime of their own, which panics on a
    /// thread that's already running one, as deploys are.
    fn call<R: Send>(
        &self,
        env: Env<'_>,
        dirs: BuildDirs<'_>,
        f: impl FnOnce(&mut Store<Call>, &Bindings) -> wasmtime::Result<R> + Send,
    ) -> std::result::Result<R, String> {
        std::thread::scope(|scope| {
            scope
                .spawn(|| self.call_here(env, dirs, f))
                .join()
                .unwrap_or_else(|_| Err("calling it panicked".to_owned()))
        })
    }

    fn call_here<R>(
        &self,
        env: Env<'_>,
        dirs: BuildDirs<'_>,
        f: impl FnOnce(&mut Store<Call>, &Bindings) -> wasmtime::Result<R>,
    ) -> std::result::Result<R, String> {
        let mut wasi = WasiCtxBuilder::new();
        wasi.inherit_stderr();
        if let Some((out, cache)) = dirs {
            for (dir, at) in [(out, "/out"), (cache, "/cache")] {
                std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
                wasi.preopened_dir(dir, at, FsPerms::ReadWrite)
                    .map_err(|e| format!("{}: {e}", dir.display()))?;
            }
        }
        // SAFETY: `env` only borrows for `'_`, but the store wants
        // `'static` data. The store is made here and dropped before this
        // returns, and nothing it holds outlives it: host functions only
        // read `env` while `f` runs, and components can't keep references
        // to host data. So `env` is never used after its borrows end.
        let env: Env<'static> = unsafe { std::mem::transmute::<Env<'_>, Env<'static>>(env) };
        let mut store = Store::new(
            &self.engine,
            Call {
                wasi: wasi.build(),
                table: ResourceTable::new(),
                limits: StoreLimitsBuilder::new().memory_size(MEMORY_LIMIT).build(),
                env,
                messages: self.messages,
                reads: Vec::new(),
                open: HashMap::new(),
            },
        );
        store.limiter(|call| &mut call.limits);
        let limit = dirs.is_none().then_some(self.busy_ticks);
        let mut busy = 0;
        store.epoch_deadline_callback(move |store| {
            if store.data().env.cancel.is_some_and(Cancel::is_cancelled) {
                wasmtime::bail!("cancelled");
            }
            busy += 1;
            if limit.is_some_and(|limit| busy > limit) {
                wasmtime::bail!(
                    "it was stopped after keeping busy for {:?}",
                    limits::TICK * busy.saturating_sub(1) as u32
                );
            }
            Ok(UpdateDeadline::Continue(1))
        });
        store.set_epoch_deadline(1);
        let _running = limits::Running::start();
        let result = self
            .pre
            .instantiate(&mut store)
            .and_then(|ext| f(&mut store, &ext))
            .map_err(|e| format!("{e:#}"));
        drop(store);
        result
    }

    fn error(&self, message: String) -> Error {
        Error::Extension {
            id: self.id.to_owned(),
            message,
        }
    }
}

impl host::Host for Call {
    fn game_files(
        &mut self,
        root: String,
        dir: Option<String>,
    ) -> std::result::Result<Vec<String>, String> {
        let game = self
            .env
            .game
            .ok_or("the game's files can only be listed while deploying or checking")?;
        let root = RootId::new(&root)?;
        let dir = dir.as_deref().map(RelPath::new).transpose()?;
        let files = game
            .list_at(&root, dir.as_ref())
            .map_err(|e| e.to_string())?;
        Ok(files.into_iter().map(|p| p.as_str().to_owned()).collect())
    }

    fn game_file_info(
        &mut self,
        path: String,
    ) -> std::result::Result<Option<wit::FileInfo>, String> {
        let Some(full) = self.original(&path)? else {
            return Ok(None);
        };
        let meta = std::fs::metadata(&full).map_err(|e| format!("{path}: {e}"))?;
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX));
        Ok(Some(wit::FileInfo {
            size: meta.len(),
            modified,
        }))
    }

    fn read_game_file_at(
        &mut self,
        path: String,
        offset: u64,
        len: u32,
    ) -> std::result::Result<Vec<u8>, String> {
        let full = self
            .original(&path)?
            .ok_or_else(|| format!("the game has no {path}"))?;
        self.read_at(&full, offset, len)
            .map_err(|e| format!("{path}: {e}"))
    }

    fn read_mod_file(&mut self, hash: String, rel: String) -> std::result::Result<Vec<u8>, String> {
        let src = self.mod_file(&hash, &rel)?;
        std::fs::read(src).map_err(|e| format!("{rel}: {e}"))
    }

    fn mod_file_size(&mut self, hash: String, rel: String) -> std::result::Result<u64, String> {
        let src = self.mod_file(&hash, &rel)?;
        std::fs::metadata(src)
            .map(|m| m.len())
            .map_err(|e| format!("{rel}: {e}"))
    }

    fn read_mod_file_at(
        &mut self,
        hash: String,
        rel: String,
        offset: u64,
        len: u32,
    ) -> std::result::Result<Vec<u8>, String> {
        let src = self.mod_file(&hash, &rel)?.to_owned();
        self.read_at(&src, offset, len)
            .map_err(|e| format!("{rel}: {e}"))
    }

    fn building(&mut self, step: String) {
        if let Some(reporter) = self.env.reporter {
            reporter.report(Event::Building { step });
        }
    }

    fn set_executable(&mut self, path: String) -> std::result::Result<(), String> {
        let out = self
            .env
            .out
            .ok_or("only a build's own files can be made executable")?;
        let full = rel(&path)?.under(out);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&full)
                .map_err(|e| format!("{path}: {e}"))?
                .permissions()
                .mode();
            std::fs::set_permissions(&full, std::fs::Permissions::from_mode(mode | 0o111))
                .map_err(|e| format!("{path}: {e}"))?;
        }
        #[cfg(not(unix))]
        if !full.is_file() {
            return Err(format!("{path} isn't a file the build wrote"));
        }
        Ok(())
    }

    fn peek_read(&mut self, path: String) -> Option<Vec<u8>> {
        self.env.peek?.read_near_top(&path)
    }

    fn peek_has(&mut self, path: String) -> bool {
        self.env.peek.is_some_and(|p| p.has_near_top(&path))
    }

    fn tr(&mut self, id: String, args: Vec<(String, wit::Arg)>) -> String {
        let mut fluent = FluentArgs::new();
        for (name, arg) in args {
            match arg {
                wit::Arg::Number(n) => fluent.set(name, n),
                wit::Arg::Text(text) => fluent.set(name, text),
            }
        }
        i18n::tr_in(self.messages, &id, Some(&fluent))
    }

    fn and_list(&mut self, items: Vec<String>, named: u32) -> String {
        i18n::and_list_more(&items, named as usize)
    }

    fn or_list(&mut self, items: Vec<String>) -> String {
        i18n::or_list(&items)
    }

    fn cancelled(&mut self) -> bool {
        self.env.cancel.is_some_and(Cancel::is_cancelled)
    }

    fn read_game_file(&mut self, path: String) -> std::result::Result<Option<Vec<u8>>, String> {
        let (full, was) = self.game_path(&path)?;
        if !matches!(was, Some((false, _, _))) {
            return Ok(None);
        }
        std::fs::read(&full)
            .map(Some)
            .map_err(|e| format!("{path}: {e}"))
    }

    fn game_path_exists(&mut self, path: String) -> std::result::Result<bool, String> {
        Ok(self.game_path(&path)?.1.is_some())
    }

    fn fetch(&mut self, url: String) -> std::result::Result<Vec<u8>, String> {
        self.fetcher()?.fetch(url, None)
    }

    fn fetch_cached(&mut self, url: String, max_age: u32) -> std::result::Result<Vec<u8>, String> {
        let max_age = std::time::Duration::from_secs(max_age.into());
        self.fetcher()?.fetch(url, Some(max_age))
    }
}

impl Call {
    /// Where the game's own copy of `path` is (see `game-file-info`).
    fn original(&self, path: &str) -> std::result::Result<Option<PathBuf>, String> {
        let game = self
            .env
            .game
            .ok_or("the game's files can only be read while deploying or building")?;
        Ok(game.original(&rel(path)?))
    }

    /// Where `rel`, a file of one of the call's mods, is.
    fn mod_file(&self, hash: &str, rel: &str) -> std::result::Result<&Path, String> {
        self.env
            .mods
            .iter()
            .filter(|m| m.hash.to_string() == hash)
            .flat_map(|m| &m.files)
            .find(|f| f.rel.as_str() == rel)
            .map(|f| f.src.as_path())
            .ok_or_else(|| format!("{rel} isn't a file of any mod it was given"))
    }

    /// Up to `len` bytes of the file at `path` from `offset`, keeping it
    /// open for the next piece.
    fn read_at(&mut self, path: &Path, offset: u64, len: u32) -> std::io::Result<Vec<u8>> {
        /// Pieces bigger than this are cut short, so a component can't
        /// have the host allocate whatever it likes.
        const MAX_PIECE: u32 = 16 << 20;
        let file = match self.open.entry(path.to_owned()) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => e.insert(File::open(path)?),
        };
        file.seek(SeekFrom::Start(offset))?;
        let mut buf = Vec::with_capacity(len.min(MAX_PIECE) as usize);
        file.take(u64::from(len.min(MAX_PIECE)))
            .read_to_end(&mut buf)?;
        Ok(buf)
    }

    fn fetcher(&self) -> std::result::Result<&Fetcher, String> {
        self.env
            .fetch
            .ok_or_else(|| "it can only fetch in a game setup's plan and versions, and in a source's calls that say they may".to_owned())
    }

    /// `path` in the game's folder, and what's there, noted for
    /// [`Call::reads`].
    fn game_path(&mut self, path: &str) -> std::result::Result<(PathBuf, Stamp), String> {
        let dir = self
            .env
            .game_dir
            .ok_or("the game's folder can only be looked at by a game setup")?;
        let full = rel(path)?.under(dir);
        let was = setup::stamp(&full);
        self.reads.push((full.clone(), was));
        Ok((full, was))
    }
}

impl wit::Host for Call {}

fn context(game: &str, config: &toml::Table) -> wit::Context {
    wit::Context {
        game: game.to_owned(),
        config: config.to_string(),
    }
}

/// `m` for the component, with extension `ext`'s state for it, or `state`
/// if given.
fn installed(ext: &str, m: &InstalledMod, state: Option<&toml::Table>) -> wit::InstalledMod {
    let state = state.or_else(|| m.ext.get(ext)).filter(|s| !s.is_empty());
    wit::InstalledMod {
        name: m.name.clone(),
        source: m.source.clone(),
        id: m.id.clone(),
        version: m.version.clone(),
        hash: m.hash.to_string(),
        files: m
            .files
            .iter()
            .map(|f| wit::ModFile {
                rel: f.rel.as_str().to_owned(),
            })
            .collect(),
        kind: m.kind.clone(),
        state: state.map(toml::Table::to_string),
    }
}

fn rel(path: &str) -> std::result::Result<RelPath, String> {
    RelPath::new(path)
}

/// The component's plan, checked: paths that aren't relative, unknown
/// roots and hashes that aren't hashes are errors. (Core checks that
/// sources are files of mods being deployed, or ones the build made.)
fn desired(d: wit::DesiredState) -> std::result::Result<DesiredState, String> {
    let placements = d
        .placements
        .into_iter()
        .map(|p| {
            let src = match p.src {
                wit::Src::FromMod(m) => Src::Mod {
                    hash: m.hash.parse::<ContentHash>().map_err(|e| e.to_string())?,
                    rel: rel(&m.rel)?,
                },
                wit::Src::Built(path) => Src::Built(rel(&path)?),
            };
            Ok(Placement {
                dst: Dest::new(RootId::new(&p.dst.root)?, rel(&p.dst.path)?),
                src,
                mod_name: p.mod_name,
            })
        })
        .collect::<std::result::Result<_, String>>()?;
    Ok(DesiredState {
        placements,
        warnings: d.warnings,
    })
}

struct WasmDeployer {
    inner: Arc<Inner>,
    kind: String,
}

impl WasmDeployer {
    fn error(&self, message: String) -> Error {
        Error::Deployer {
            kind: self.kind.clone(),
            message,
        }
    }

    fn mods(&self, mods: &[InstalledMod]) -> Vec<wit::InstalledMod> {
        mods.iter()
            .map(|m| installed(self.inner.id, m, None))
            .collect()
    }
}

impl Deployer for WasmDeployer {
    fn kind(&self) -> &str {
        &self.kind
    }

    fn plan(&self, ctx: &DeployContext<'_>, mods: &[InstalledMod]) -> Result<DesiredState> {
        let env = Env {
            mods,
            ..Env::default()
        };
        self.inner
            .call(env, None, |store, ext| {
                ext.patchwork_extension_deployer().call_plan(
                    store,
                    &self.kind,
                    &context(&ctx.game.id, ctx.config),
                    &self.mods(mods),
                )
            })
            .and_then(|r| r)
            .and_then(desired)
            .map_err(|e| self.error(e))
    }

    fn builds(&self, ctx: &DeployContext<'_>) -> bool {
        self.inner
            .call(Env::default(), None, |store, ext| {
                ext.patchwork_extension_deployer().call_builds(
                    store,
                    &self.kind,
                    &context(&ctx.game.id, ctx.config),
                )
            })
            // So `build` runs, and says what's wrong.
            .unwrap_or(true)
    }

    fn build(
        &self,
        ctx: &DeployContext<'_>,
        build: &BuildContext<'_>,
        mods: &[InstalledMod],
    ) -> Result<DesiredState> {
        let env = Env {
            game: Some(&build.game),
            mods,
            cancel: Some(build.cancel),
            reporter: Some(build.reporter),
            out: Some(build.out),
            ..Env::default()
        };
        let built = self
            .inner
            .call(env, Some((build.out, build.cache)), |store, ext| {
                ext.patchwork_extension_deployer().call_build(
                    store,
                    &self.kind,
                    &context(&ctx.game.id, ctx.config),
                    &self.mods(mods),
                )
            })
            .and_then(|r| r)
            .and_then(desired);
        // stopped for being cancelled, or finished anyway
        build.cancel.check()?;
        built.map_err(|e| self.error(e))
    }

    fn fingerprint(
        &self,
        ctx: &DeployContext<'_>,
        game: &GameFiles<'_>,
    ) -> Result<Option<ContentHash>> {
        let env = Env {
            game: Some(game),
            ..Env::default()
        };
        let bytes = self
            .inner
            .call(env, None, |store, ext| {
                ext.patchwork_extension_deployer().call_fingerprint(
                    store,
                    &self.kind,
                    &context(&ctx.game.id, ctx.config),
                )
            })
            .and_then(|r| r)
            .map_err(|e| self.error(e))?;
        Ok(bytes.map(|b| ContentHash::of(&b)))
    }
}

struct WasmCheck {
    inner: Arc<Inner>,
    name: &'static str,
}

impl Check for WasmCheck {
    fn check(&self, ctx: &CheckContext<'_>, mods: &[InstalledMod]) -> Vec<Problem> {
        let env = Env {
            game: Some(ctx.files()),
            mods,
            ..Env::default()
        };
        let ms: Vec<_> = mods
            .iter()
            .map(|m| installed(self.inner.id, m, None))
            .collect();
        let found = self.inner.call(env, None, |store, ext| {
            ext.patchwork_extension_check().call_check(
                store,
                self.name,
                &context(&ctx.game().id, ctx.config()),
                &ms,
            )
        });
        match found {
            Ok(problems) => problems.into_iter().map(problem).collect(),
            // A check that can't run shouldn't stop deploying.
            Err(e) => vec![Problem::warning(self.inner.error(e).to_string())],
        }
    }
}

fn problem(p: wit::Problem) -> Problem {
    let mut problem = Problem::warning(p.message);
    problem.severity = match p.severity {
        wit::Severity::Notice => Severity::Notice,
        wit::Severity::Warning => Severity::Warning,
        wit::Severity::Error => Severity::Error,
    };
    for name in p.mods {
        problem = problem.about_mod(name);
    }
    problem.list = p.list;
    problem
}

struct WasmTransform {
    inner: Arc<Inner>,
    name: &'static str,
}

impl ModTransform for WasmTransform {
    fn applies(&self, ctx: &ModContext<'_>, m: &ModPeek<'_>) -> bool {
        let env = Env {
            peek: Some(m),
            ..Env::default()
        };
        let peek = wit::ModPeek {
            name: m.name().to_owned(),
            kind: m.kind().map(str::to_owned),
        };
        let wctx = context(&ctx.game().id, ctx.config());
        self.inner
            .call(env, None, |store, ext| {
                ext.patchwork_extension_mod_transform()
                    .call_applies(store, self.name, &wctx, &peek)
            })
            .unwrap_or(false)
    }

    fn transform(&self, ctx: &ModContext<'_>, m: &InstalledMod) -> Result<Transformed> {
        let state: toml::Table = ctx.state()?;
        let env = Env {
            mods: std::slice::from_ref(m),
            ..Env::default()
        };
        let wctx = context(&ctx.game().id, ctx.config());
        let wm = installed(self.inner.id, m, Some(&state));
        let done = self
            .inner
            .call(env, None, |store, ext| {
                ext.patchwork_extension_mod_transform()
                    .call_transform(store, self.name, &wctx, &wm)
            })
            .and_then(|r| r)
            .map_err(|e| self.inner.error(e))?;
        let files = done
            .files
            .into_iter()
            .map(|(to, from)| Ok((rel(&to)?, rel(&from)?)))
            .collect::<std::result::Result<_, String>>()
            .map_err(|e| self.inner.error(e))?;
        Ok(Transformed {
            files,
            warnings: done.warnings,
        })
    }
}

#[cfg(test)]
mod celeste_tests;
#[cfg(test)]
mod ftl_tests;
#[cfg(test)]
mod limits_tests;
#[cfg(test)]
mod modlinks_tests;
#[cfg(test)]
mod tests;
