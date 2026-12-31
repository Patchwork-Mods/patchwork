//! Writing patchwork extensions that compile to WebAssembly.
//!
//! An extension built with this is a WebAssembly component
//! (`wasm32-wasip2`) that patchwork loads at runtime, in place of one built
//! into it. The hooks mirror patchwork-core's (`Deployer`, `Check`,
//! `ModTransform`, `GameSetup`, `Source`), with the same names and nearly the same
//! signatures, so an extension moves between the two with few changes:
//!
//! - Mods' files are read with [`InstalledMod::read`] (or a piece at a
//!   time, with [`InstalledMod::open`]) rather than from the store: an
//!   extension can only see the files of the mods it's asked about. The
//!   game's own files are read the same way, with [`GameFiles::open`].
//! - [`BuildContext::out`] and [`BuildContext::cache`] are the only folders
//!   it can write to (`/out` and `/cache`), and the game's files are listed
//!   with [`GameFiles`], as in core.
//! - Messages are Fluent text it gives in [`Extension::messages`], worded by
//!   patchwork with [`tr!`].
//! - A [`GameSetup`] reads the game's folder with
//!   [`GameSetupContext::read`], and its `plan` and `versions` aren't
//!   async: [`fetch`] blocks, and only fetches from the hosts
//!   [`Registrar::fetches_from`] names.
//! - A [`Source`]'s calls aren't async either, and return a
//!   [`SourceError`]. Nothing lasts from one call to the next, so
//!   something fetched often (a whole catalog, say) is kept by patchwork,
//!   with [`fetch_cached`].
//!
//! ```ignore
//! struct MyGame;
//!
//! impl Extension for MyGame {
//!     fn id(&self) -> &'static str { "my-game" }
//!     fn register(&self, ext: &mut Registrar) {
//!         ext.check("thing", Thing);
//!     }
//! }
//!
//! patchwork_ext::export!(MyGame);
//! ```
//!
//! The interface is `crates/patchwork-wasm/wit/extension.wit` in
//! patchwork's repository.

use std::cell::OnceCell;
use std::fmt;
use std::path::Path;

use serde::de::DeserializeOwned;

#[doc(hidden)]
pub mod bindings {
    wit_bindgen::generate!({
        path: "../../crates/patchwork-wasm/wit",
        world: "extension",
        pub_export_macro: true,
        export_macro_name: "export_bindings",
        default_bindings_module: "patchwork_ext::bindings",
    });
}

#[doc(hidden)]
pub mod exports;
mod source;

pub use source::{
    ArtifactFormat, ArtifactLocation, Category, Channel, Dependency, Download, ExpectedFile,
    FileChoice, GameEnv, ModSpec, ModSummary, Need, ResolvedMod, SearchPage, SearchQuery,
    SearchSort, SoftDependency, SortBy, SortField, Source, SourceContext, SourceError,
    SourceResult, VersionInfo, VersionReq, Versions, is_archive_name,
};

use bindings::patchwork::extension::host;

/// What can go wrong in a hook: a whole sentence, shown to the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl From<String> for Error {
    fn from(message: String) -> Self {
        Self(message)
    }
}

impl From<&str> for Error {
    fn from(message: &str) -> Self {
        Self(message.to_owned())
    }
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// A relative, `/`-separated path, as core's `RelPath`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RelPath(String);

impl RelPath {
    /// `path`, if it's relative, not empty and doesn't go up (`..`).
    pub fn new(path: &str) -> Result<Self, String> {
        let path = path.replace('\\', "/");
        let path = path.trim_end_matches('/');
        let bad = path.is_empty()
            || path.starts_with('/')
            || path
                .split('/')
                .any(|part| part.is_empty() || part == "." || part == "..");
        if bad {
            return Err(format!("`{path}` isn't a relative path"));
        }
        Ok(Self(path.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The last part.
    pub fn file_name(&self) -> &str {
        self.0.rsplit('/').next().unwrap_or(&self.0)
    }

    /// The folder it's in, if it isn't at the top.
    pub fn parent(&self) -> Option<RelPath> {
        let (parent, _) = self.0.rsplit_once('/')?;
        Some(Self(parent.to_owned()))
    }

    /// `self` under `dir`, as a path in the extension's filesystem.
    pub fn under(&self, dir: &Path) -> std::path::PathBuf {
        dir.join(&self.0)
    }
}

impl fmt::Display for RelPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What a [`Deployer::fingerprint`] says the game's files are: patchwork
/// hashes these bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentHash(Vec<u8>);

impl ContentHash {
    pub fn of(bytes: &[u8]) -> Self {
        Self(bytes.to_vec())
    }
}

/// A file of a mod.
#[derive(Debug, Clone)]
pub struct ModFile {
    /// The path inside the mod.
    pub rel: RelPath,
}

/// A mod that's ready to deploy.
#[derive(Debug, Clone)]
pub struct InstalledMod {
    pub name: String,
    pub source: String,
    pub id: String,
    pub version: Option<String>,
    /// Its content hash, as [`Src::Mod`] names it.
    pub hash: String,
    pub files: Vec<ModFile>,
    pub kind: Option<String>,
    /// What the extension keeps for the mod, if anything's saved.
    pub state: Option<toml::Table>,
}

impl InstalledMod {
    /// Where to place `file`, one of this mod's files, from.
    pub fn src(&self, file: &ModFile) -> Src {
        Src::Mod {
            hash: self.hash.clone(),
            rel: file.rel.clone(),
        }
    }

    /// The contents of `file`, one of this mod's files.
    pub fn read(&self, file: &ModFile) -> Result<Vec<u8>> {
        host::read_mod_file(&self.hash, file.rel.as_str()).map_err(Error)
    }

    /// `file`, one of this mod's files, to read a piece at a time, for
    /// files too big to [`InstalledMod::read`] whole (or to open as zips).
    pub fn open(&self, file: &ModFile) -> Result<HostFile> {
        HostFile::of_mod(&self.hash, &file.rel)
    }
}

/// A file patchwork reads for the extension a piece at a time: one of a
/// mod's ([`InstalledMod::open`]) or one of the game's
/// ([`GameFiles::open`]). Wrap it in a `BufReader` to read it in small
/// bits.
#[derive(Debug)]
pub struct HostFile {
    which: Which,
    size: u64,
    pos: u64,
}

#[derive(Debug)]
enum Which {
    Game(String),
    Mod(String, String),
}

impl HostFile {
    /// File `rel` of the mod with content hash `hash`, which has to be one
    /// of the mods the call is about; see [`InstalledMod::open`].
    pub fn of_mod(hash: &str, rel: &RelPath) -> Result<Self> {
        let size = host::mod_file_size(hash, rel.as_str()).map_err(Error)?;
        Ok(Self {
            which: Which::Mod(hash.to_owned(), rel.0.clone()),
            size,
            pos: 0,
        })
    }

    /// Its size, in bytes.
    pub fn size(&self) -> u64 {
        self.size
    }
}

impl std::io::Read for HostFile {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if buf.is_empty() || self.pos >= self.size {
            return Ok(0);
        }
        let len = u32::try_from(buf.len()).unwrap_or(u32::MAX);
        let piece = match &self.which {
            Which::Game(path) => host::read_game_file_at(path, self.pos, len),
            Which::Mod(hash, rel) => host::read_mod_file_at(hash, rel, self.pos, len),
        }
        .map_err(std::io::Error::other)?;
        let n = piece.len().min(buf.len());
        buf[..n].copy_from_slice(&piece[..n]);
        self.pos += n as u64;
        Ok(n)
    }
}

impl std::io::Seek for HostFile {
    fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
        let pos = match to {
            std::io::SeekFrom::Start(n) => Some(n),
            std::io::SeekFrom::End(n) => self.size.checked_add_signed(n),
            std::io::SeekFrom::Current(n) => self.pos.checked_add_signed(n),
        };
        self.pos = pos.ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "seeking before the start of a file",
            )
        })?;
        Ok(self.pos)
    }
}

/// A file in one of the target's roots.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dest {
    pub root: String,
    pub path: RelPath,
}

impl Dest {
    pub const GAME: &str = "game";

    pub fn new(root: impl Into<String>, path: RelPath) -> Self {
        Self {
            root: root.into(),
            path,
        }
    }

    /// `path` in the game's own folder.
    pub fn game(path: RelPath) -> Self {
        Self::new(Self::GAME, path)
    }
}

/// Where a placed file comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Src {
    /// A file in one of the mods being deployed, by the mod's hash.
    Mod { hash: String, rel: RelPath },
    /// A file [`Deployer::build`] wrote, relative to [`BuildContext::out`].
    Built(RelPath),
}

#[derive(Debug, Clone)]
pub struct Placement {
    pub dst: Dest,
    pub src: Src,
    pub mod_name: String,
}

#[derive(Debug, Clone, Default)]
pub struct DesiredState {
    pub placements: Vec<Placement>,
    pub warnings: Vec<String>,
}

/// The game's own files, as they are without anything patchwork deployed.
pub struct GameFiles(());

/// A file's size and when it was last changed, as
/// [`GameFiles::info`] gives them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileInfo {
    pub size: u64,
    /// Nanoseconds since 1970, or 0 if that can't be told.
    pub modified: u64,
}

impl GameFiles {
    /// The size and modification time of the game's own copy of `rel` in
    /// its folder (a file a deploy replaced is found in its backup), or
    /// `None` if the game has none, as core's `GameFiles::original`.
    pub fn info(&self, rel: &RelPath) -> Result<Option<FileInfo>> {
        Ok(host::game_file_info(rel.as_str())
            .map_err(Error)?
            .map(|i| FileInfo {
                size: i.size,
                modified: i.modified,
            }))
    }

    /// The game's own copy of `rel`, to read, or `None` if it has none.
    pub fn open(&self, rel: &RelPath) -> Result<Option<HostFile>> {
        Ok(self.info(rel)?.map(|info| HostFile {
            which: Which::Game(rel.0.clone()),
            size: info.size,
            pos: 0,
        }))
    }

    /// The game's own files directly inside `dir` (the game's folder itself
    /// if `None`), sorted.
    pub fn list(&self, dir: Option<&RelPath>) -> Result<Vec<RelPath>> {
        self.list_at(Dest::GAME, dir)
    }

    /// Like [`GameFiles::list`], in any of the target's roots.
    pub fn list_at(&self, root: &str, dir: Option<&RelPath>) -> Result<Vec<RelPath>> {
        host::game_files(root, dir.map(RelPath::as_str))
            .map_err(Error)?
            .iter()
            .map(|p| RelPath::new(p).map_err(Error))
            .collect()
    }
}

/// What every deployer hook gets.
pub struct DeployContext {
    /// The game's id.
    pub game: String,
    /// The game's `[deployer]` table, with the user's settings on top.
    pub config: toml::Table,
}

/// What [`Deployer::build`] gets, besides a [`DeployContext`].
pub struct BuildContext {
    pub game: GameFiles,
    /// An empty folder for the build's output.
    pub out: &'static Path,
    /// Somewhere to keep things between builds, which can be deleted at
    /// any time.
    pub cache: &'static Path,
}

impl BuildContext {
    /// Whether the user has called the deploy off. A build that takes a
    /// while should check between steps, and stop if so.
    pub fn cancelled(&self) -> bool {
        host::cancelled()
    }

    /// Says what the build is doing now, to show while it runs.
    pub fn building(&self, step: impl Into<String>) {
        host::building(&step.into());
    }

    /// Makes `rel`, a file the build wrote in [`BuildContext::out`],
    /// executable (WASI can't).
    pub fn set_executable(&self, rel: &RelPath) -> Result<()> {
        host::set_executable(rel.as_str()).map_err(Error)
    }
}

/// Knows how a particular game or mod loader expects mods to be laid out,
/// as core's `Deployer`.
pub trait Deployer: Send + Sync {
    fn kind(&self) -> &str;

    /// `mods` are in load order, with dependencies first.
    fn plan(&self, ctx: &DeployContext, mods: &[InstalledMod]) -> Result<DesiredState>;

    /// Whether [`Deployer::build`] has anything to do for this game.
    fn builds(&self, _ctx: &DeployContext) -> bool {
        false
    }

    /// Makes files that can't simply be copied out of mods, writing them
    /// only into [`BuildContext::out`].
    fn build(
        &self,
        _ctx: &DeployContext,
        _build: &BuildContext,
        _mods: &[InstalledMod],
    ) -> Result<DesiredState> {
        Ok(DesiredState::default())
    }

    /// Something that changes when the game files `build` reads do.
    fn fingerprint(&self, _ctx: &DeployContext, _game: &GameFiles) -> Result<Option<ContentHash>> {
        Ok(None)
    }
}

/// How bad a [`Problem`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Notice,
    Warning,
    Error,
}

/// Something a [`Check`] found.
#[derive(Debug, Clone)]
pub struct Problem {
    pub severity: Severity,
    /// The profile's mods it's about, by name.
    pub mods: Vec<String>,
    /// The name of the extension's list it's about, if any.
    pub list: Option<String>,
    /// A whole sentence.
    pub message: String,
}

impl Problem {
    /// Something that might not work, though deploying does.
    pub fn warning(message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Warning,
            mods: Vec::new(),
            list: None,
            message: message.into(),
        }
    }

    /// Something that stops deploying.
    pub fn error(message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Error,
            ..Self::warning(message)
        }
    }

    /// Says it's about mod `name`.
    pub fn about_mod(mut self, name: impl Into<String>) -> Self {
        let name = name.into();
        if !name.is_empty() && !self.mods.contains(&name) {
            self.mods.push(name);
        }
        self
    }
}

/// What a [`Check`] gets.
pub struct CheckContext {
    pub game: String,
    /// The check's `[ext.<extension>.<name>]` table.
    pub config: toml::Table,
    files: GameFiles,
}

impl CheckContext {
    pub fn files(&self) -> &GameFiles {
        &self.files
    }
}

/// Looks for problems with a profile, as core's `Check`.
pub trait Check: Send + Sync {
    /// What's wrong with installing `mods`. Called whenever a profile is
    /// shown, so it shouldn't do much more than look at file names.
    fn check(&self, ctx: &CheckContext, mods: &[InstalledMod]) -> Vec<Problem>;
}

/// What a [`ModTransform`] gets.
pub struct ModContext {
    pub game: String,
    /// The hook's `[ext.<extension>.<name>]` table.
    pub config: toml::Table,
    state: toml::Table,
}

impl ModContext {
    /// What the extension has saved for the mod, or the default if
    /// nothing.
    pub fn state<T: DeserializeOwned + Default>(&self) -> Result<T> {
        toml::Value::Table(self.state.clone())
            .try_into()
            .map_err(|e| Error(format!("the mod's saved state can't be read: {e}")))
    }

    /// Whether anything's been saved for the mod.
    pub fn saved(&self) -> bool {
        !self.state.is_empty()
    }
}

/// A quick look at a mod, for [`ModTransform::applies`].
pub struct ModPeek {
    pub name: String,
    pub kind: Option<String>,
}

impl ModPeek {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn kind(&self) -> Option<&str> {
        self.kind.as_deref()
    }

    /// Whether it has `path`, in any case, at its top or in a folder at its
    /// top.
    pub fn has_near_top(&self, path: &str) -> bool {
        host::peek_has(path)
    }

    /// The contents of `path`, found as [`ModPeek::has_near_top`] finds it.
    pub fn read_near_top(&self, path: &str) -> Option<Vec<u8>> {
        host::peek_read(path)
    }
}

/// What a [`ModTransform`] makes of a mod.
#[derive(Debug, Clone, Default)]
pub struct Transformed {
    /// What to install where, as `(destination, file in the mod)`.
    pub files: Vec<(RelPath, RelPath)>,
    /// Whole sentences, naming the mod.
    pub warnings: Vec<String>,
}

/// Changes which of a mod's files it installs, as core's `ModTransform`.
pub trait ModTransform: Send + Sync {
    /// Whether it has anything to do for `m`. Called for every mod in
    /// every deploy, so it should only look for a file or two.
    fn applies(&self, ctx: &ModContext, m: &ModPeek) -> bool;

    /// The files `m` should install instead of the ones it's packed with.
    fn transform(&self, ctx: &ModContext, m: &InstalledMod) -> Result<Transformed>;
}

pub use bindings::patchwork::extension::types::Os;

/// What a [`GameSetup`] gets.
pub struct GameSetupContext {
    pub game: String,
    /// The hook's `[ext.<extension>.<name>]` table.
    pub config: toml::Table,
    /// The game's folder, to name in messages. Read what's in it with
    /// [`GameSetupContext::read`].
    pub folder: String,
    /// What patchwork, and what it runs, runs on.
    pub os: Os,
    /// Whether the game is the Windows build, run with Wine or Proton on
    /// another system, so a program for `os` may not suit it.
    pub wine: bool,
}

impl GameSetupContext {
    /// The contents of `path` in the game's folder, or `None` if it isn't
    /// a file there. Patchwork keeps what [`GameSetup::status`] found
    /// until one of the files it read, or looked for, changes.
    pub fn read(&self, path: &str) -> Result<Option<Vec<u8>>> {
        host::read_game_file(path).map_err(Error)
    }

    /// Whether `path` is a file or folder in the game's folder.
    pub fn exists(&self, path: &str) -> Result<bool> {
        host::game_path_exists(path).map_err(Error)
    }
}

/// What [`GameSetup::status`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Installed {
    Missing,
    /// It's there, at `version` if that could be told.
    Present {
        version: Option<String>,
    },
}

/// How to install a [`GameSetup`]: `remove`, then the download is unpacked
/// over the game's folder, then `run`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Install {
    /// What's being installed, for progress and to say what was.
    pub version: String,
    /// A zip to download.
    pub url: String,
    /// How big it is, if it's known, to check the download.
    pub size: Option<u64>,
    /// Only the zip's files under this folder (`main/`, say) are unpacked,
    /// without it. Empty for all of them.
    pub prefix: String,
    /// Files or folders in the game's folder to take out first.
    pub remove: Vec<RelPath>,
    /// A program to run once it's unpacked.
    pub run: Option<Run>,
}

/// A program [`Install::run`] runs, in the game's folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub program: RelPath,
    pub args: Vec<String>,
    /// A file in the game's folder it logs to, which a failure points to.
    pub log: Option<RelPath>,
}

/// A version a profile can pick, as core's `EnvValue`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvValue {
    pub value: String,
    /// A word on it, like `latest` or `beta`.
    pub note: Option<String>,
}

impl EnvValue {
    pub fn new(value: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            note: None,
        }
    }

    pub fn note(mut self, note: impl Into<String>) -> Self {
        self.note = Some(note.into());
        self
    }
}

/// Something a game needs installed into its folder, as core's
/// `GameSetup`. Register one with [`Registrar::game_setup`].
pub trait GameSetup: Send + Sync {
    /// What it installs, like "Everest": a name, so not translated.
    fn name(&self) -> String;

    /// Whether it's installed now. Only looks, and is called before every
    /// deploy, though patchwork keeps the answer until the files it read
    /// change.
    fn status(&self, ctx: &GameSetupContext) -> Result<Installed>;

    /// How to install `version`, or its newest if `None`. It may
    /// [`fetch`], but changes nothing itself.
    fn plan(&self, ctx: &GameSetupContext, version: Option<&str>) -> Result<Install>;

    /// The game's `[env]` axis that picks which version a profile uses.
    fn version_axis(&self) -> Option<&'static str> {
        None
    }

    /// The versions it can install, newest first. It may [`fetch`].
    fn versions(&self, _ctx: &GameSetupContext) -> Result<Vec<EnvValue>> {
        Ok(Vec::new())
    }

    /// Whether `installed` (from [`GameSetup::status`]) is the version a
    /// profile picked as `picked`, which may be spelled another way.
    fn is_version(&self, installed: &str, picked: &str) -> bool {
        installed == picked
    }

    /// Its website, where the user can get it themselves.
    fn page(&self) -> Option<String> {
        None
    }
}

/// What's at `url`, fetched by patchwork, which only fetches from the hosts
/// the extension names with [`Registrar::fetches_from`], and only in a
/// [`GameSetup`]'s `plan` and `versions` and a [`Source`]'s calls (not
/// `search_sorts`, `mod_url` or `parse_url`). It blocks until it's done.
pub fn fetch(url: &str) -> Result<Vec<u8>> {
    host::fetch(url).map_err(Error)
}

/// [`fetch`], or what it gave for `url` less than `max_age` ago (an hour
/// at most), which patchwork keeps, since nothing in an extension lasts
/// past the call it's in.
pub fn fetch_cached(url: &str, max_age: std::time::Duration) -> Result<Vec<u8>> {
    let secs = u32::try_from(max_age.as_secs()).unwrap_or(u32::MAX);
    host::fetch_cached(url, secs).map_err(Error)
}

/// A bundle of hooks, as core's `Extension`. Export one with [`export!`].
pub trait Extension: Send + Sync {
    /// Unique and stable: it names the extension's tables in game
    /// definitions and profiles. Lowercase letters, digits and `-`.
    fn id(&self) -> &'static str;

    /// Bumped when the shape of its saved state changes.
    fn state_version(&self) -> u32 {
        1
    }

    /// Its messages, as `(language, Fluent text)`, `en-US` first.
    fn messages(&self) -> &'static [(&'static str, &'static str)] {
        &[]
    }

    fn register(&self, ext: &mut Registrar);
}

/// What an [`Extension`] registers through.
#[derive(Default)]
pub struct Registrar {
    deployers: Vec<Box<dyn Deployer>>,
    checks: Vec<(&'static str, Box<dyn Check>)>,
    transforms: Vec<(&'static str, Box<dyn ModTransform>)>,
    game_setups: Vec<(&'static str, Box<dyn GameSetup>)>,
    sources: Vec<Box<dyn Source>>,
    hosts: Vec<String>,
}

impl Registrar {
    pub fn deployer(&mut self, deployer: impl Deployer + 'static) -> &mut Self {
        self.deployers.push(Box::new(deployer));
        self
    }

    /// Adds a check, as `<extension>.<name>`.
    pub fn check(&mut self, name: &'static str, check: impl Check + 'static) -> &mut Self {
        self.checks.push((name, Box::new(check)));
        self
    }

    /// Adds a transform, as `<extension>.<name>`.
    pub fn mod_transform(
        &mut self,
        name: &'static str,
        transform: impl ModTransform + 'static,
    ) -> &mut Self {
        self.transforms.push((name, Box::new(transform)));
        self
    }

    /// Adds a game setup, as `<extension>.<name>`.
    pub fn game_setup(&mut self, name: &'static str, setup: impl GameSetup + 'static) -> &mut Self {
        self.game_setups.push((name, Box::new(setup)));
        self
    }

    /// Adds a source, by its own id ([`Source::id`]).
    pub fn source(&mut self, source: impl Source + 'static) -> &mut Self {
        self.sources.push(Box::new(source));
        self
    }

    /// Lets [`fetch`] fetch from `host` (`example.com` takes in its
    /// subdomains too).
    pub fn fetches_from(&mut self, host: &str) -> &mut Self {
        self.hosts.push(host.to_owned());
        self
    }
}

/// An argument to a message, for [`tr!`].
pub use bindings::patchwork::extension::types::Arg;

/// Turns a value into an [`Arg`] for [`tr!`].
pub trait IntoArg {
    fn into_arg(self) -> Arg;
}

impl IntoArg for &str {
    fn into_arg(self) -> Arg {
        Arg::Text(self.to_owned())
    }
}

impl IntoArg for String {
    fn into_arg(self) -> Arg {
        Arg::Text(self)
    }
}

impl IntoArg for &String {
    fn into_arg(self) -> Arg {
        Arg::Text(self.clone())
    }
}

macro_rules! number_args {
    ($($t:ty),*) => {$(
        impl IntoArg for $t {
            fn into_arg(self) -> Arg {
                Arg::Number(self as i64)
            }
        }
    )*};
}

number_args!(i32, i64, u32, u64, usize);

/// Message `id` of the extension's own messages, worded by patchwork in the
/// user's language. Use [`tr!`].
pub fn tr(id: &str, args: &[(&str, Arg)]) -> String {
    let args: Vec<(String, Arg)> = args
        .iter()
        .map(|(name, arg)| ((*name).to_owned(), arg.clone()))
        .collect();
    host::tr(id, &args)
}

/// `items` as a list in the user's language ("a, b and c"), naming the
/// first `named` and counting the rest if there are more.
pub fn and_list_more<S: AsRef<str>>(items: &[S], named: usize) -> String {
    let items: Vec<String> = items.iter().map(|s| s.as_ref().to_owned()).collect();
    host::and_list(&items, u32::try_from(named).unwrap_or(u32::MAX))
}

/// `items` as alternatives in the user's language ("a, b or c").
pub fn or_list<S: AsRef<str>>(items: &[S]) -> String {
    let items: Vec<String> = items.iter().map(|s| s.as_ref().to_owned()).collect();
    host::or_list(&items)
}

/// Formats one of the extension's messages, as core's `tr!`:
/// `tr!("my-message", name = m.name.as_str())`.
#[macro_export]
macro_rules! tr {
    ($id:expr) => {
        $crate::tr($id, &[])
    };
    ($id:expr, $($name:ident = $value:expr),+ $(,)?) => {
        $crate::tr($id, &[$((stringify!($name), $crate::IntoArg::into_arg($value))),+])
    };
}

/// Makes `$ext`, an [`Extension`], the one this component exports.
#[macro_export]
macro_rules! export {
    ($ext:expr) => {
        #[unsafe(no_mangle)]
        fn __patchwork_extension() -> ::std::boxed::Box<dyn $crate::Extension> {
            ::std::boxed::Box::new($ext)
        }
        use $crate::exports::Exports as __PatchworkExports;
        $crate::bindings::export_bindings!(__PatchworkExports with_types_in $crate::bindings);
    };
}

/// The extension and what it registered, made on first use. Components are
/// instantiated for each call, so this is once a call at most.
struct Loaded {
    ext: Box<dyn Extension>,
    registered: Registrar,
}

thread_local! {
    static LOADED: OnceCell<&'static Loaded> = const { OnceCell::new() };
}

fn loaded() -> &'static Loaded {
    unsafe extern "Rust" {
        // Defined by `export!`.
        safe fn __patchwork_extension() -> Box<dyn Extension>;
    }
    LOADED.with(|cell| {
        *cell.get_or_init(|| {
            let ext = __patchwork_extension();
            let mut registered = Registrar::default();
            ext.register(&mut registered);
            Box::leak(Box::new(Loaded { ext, registered }))
        })
    })
}
