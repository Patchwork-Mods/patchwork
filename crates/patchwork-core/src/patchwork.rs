use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

use futures_util::{StreamExt, stream};
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

use crate::cancel::Cancel;
use crate::changelog::{self, ChangelogEntry};
use crate::compat::{self, GameVersions};
use crate::conflicts::{self, Conflicts};
use crate::deploy::{
    self, BuildContext, Check, DeployContext, DeployOp, DeployPlan, DeployState, DeployTarget,
    Deployer, DesiredState, Folders, GameFiles, InstalledMod, Os, PlayDeploy, Resolved,
    ResolvedRoots, RootId, RootSetup, Roots, Src,
};
use crate::downloads::{self, DownloadFor, DownloadRecord};
use crate::edits::game::{UserGameFile, game_field};
use crate::edits::{FieldInfo, FieldValue};
use crate::environment::GameEnv;
use crate::error::{ArtifactChanged, IoContext};
use crate::event::{Event, Meter, Reporter, Silent, Stage};
use crate::ext::{Extension, Hook, Registered};
use crate::fix::{Fix, LeftOut};
use crate::fsutil::{self, StateLock};
use crate::game::{EnvDefs, GAME_SCHEMA, GameDef, LinkMethod, validate_game_id};
use crate::hash::ContentHash;
use crate::i18n::{and_list, or_list};
use crate::issue::{Issue, IssueKind, Severity};
use crate::launch::{self, Launch, LaunchOption};
use crate::list::{List, OrderedList};
use crate::locate::{self, Found, Locator};
use crate::lock::{
    LOCK_SCHEMA, LockedGame, LockedMod, Lockfile, SoftDependencyInfo, UnmetRequirement, mod_key,
    replace_dependencies,
};
use crate::matching::{self, ModText};
use crate::options::{ModOptions, ModTransform};
use crate::order::{self, ModFacts, Position, SortField, SortKey};
use crate::paths::Paths;
use crate::profile::{
    Folder, Profile, ProfileMod, ProfileRef, no_such_mod, profile_name, profile_name_from,
};
use crate::provided::Provided;
use crate::registry::Registry;
use crate::search::{Category, ModSummary, SearchPage, SearchQuery, SearchSort};
use crate::settings::{Origin, SettingSpec, SettingState, Settings};
use crate::share::{Bundled, FormatContext, Placed, ProfileFormat, STARTING_FILES, SharedProfile};
use crate::source::{
    ArtifactFormat, ArtifactLocation, Download, FileChoice, LinkedFile, ModSpec, Need, Pack,
    PendingDownload, ResolvedMod, SoftDependency, Source, SourceContext, SourceFile, VersionReq,
    is_archive_name,
};
use crate::store::Store;
use crate::sync::dedupe_names;
use crate::versions::{Channel, Versions};
use crate::{Error, Result, tr};
use local::LOCAL;

/// A game's settings on this machine, as opposed to its [`GameDef`], which is
/// the same everywhere. Saved to `<data>/games/<id>.toml`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameInstall {
    /// Where the game is installed.
    pub path: PathBuf,
    /// Overrides the definition's [`GameDef::link`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<LinkMethod>,
    /// The user's [`Deployer::settings`] for this game, on top of the
    /// definition's `[deployer]`.
    #[serde(default, skip_serializing_if = "toml::Table::is_empty")]
    pub deployer: toml::Table,
    /// Where the game's other roots are, for any that patchwork gets wrong
    /// or can't find.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub roots: BTreeMap<RootId, PathBuf>,
    /// The Wine prefix a Windows game runs in on other systems, when it
    /// isn't the one Steam made for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefix: Option<PathBuf>,
    /// The launch option to use when none is asked for, instead of the
    /// definition's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch: Option<String>,
    /// The program the game's usual way of starting runs, instead of the
    /// one its definition names: relative to `path` if it's in the game's
    /// folder, absolute otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exe: Option<PathBuf>,
    /// The runner to start it with, instead of the first of its launch's
    /// `runners` that can.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runner: Option<String>,
    /// The user's settings for runners, by runner id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub runners: BTreeMap<String, toml::Table>,
    /// Wine DLL overrides of the user's own, as `WINEDLLOVERRIDES` takes
    /// them (`dxgi=n,b;mscoree=`), on top of patchwork's (see
    /// [`launch::dll`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dll_overrides: Option<String>,
    /// Mods only while the game's played from patchwork: Play deploys the
    /// profile and takes it back out once the game's exited (see
    /// [`Patchwork::after_play`]), so starting the game any other way
    /// starts it vanilla.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub play_only: bool,
}

impl GameInstall {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            link: None,
            deployer: toml::Table::new(),
            roots: BTreeMap::new(),
            prefix: None,
            launch: None,
            exe: None,
            runner: None,
            runners: BTreeMap::new(),
            dll_overrides: None,
            play_only: false,
        }
    }

    /// Where [`GameInstall::exe`] is, if it's set.
    pub fn exe_path(&self) -> Option<PathBuf> {
        self.exe.as_ref().map(|exe| self.path.join(exe))
    }
}

/// A mod's versions as of when they were last fetched.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KnownVersions {
    pub id: String,
    pub fetched: Timestamp,
    pub versions: Versions,
}

impl KnownVersions {
    /// How long fetched versions are trusted before they're worth fetching
    /// again.
    pub const TTL: SignedDuration = SignedDuration::from_hours(1);

    pub fn is_stale(&self) -> bool {
        Timestamp::now().duration_since(self.fetched) > Self::TTL
    }
}

/// How many mods locking resolves or downloads at once.
const LOCK_CONCURRENCY: usize = 6;

/// How many profile changes a slow [`Patchwork::watch_profiles`] listener can
/// fall behind by before it misses some (and is told it has).
const CHANGES_BUFFERED: usize = 64;

/// What a mod's versions and changelog are looked up for: a game, and what
/// a profile picks for its `[env]` (see [`crate::game::EnvDefs::picks`]),
/// since a source can have different versions of a mod for each (one for
/// each mod loader, say).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Lookup {
    pub game: String,
    pub env: BTreeMap<String, String>,
}

impl Lookup {
    /// For `game` as a whole, whatever profiles pick.
    pub fn game(game: &str) -> Self {
        Self {
            game: game.to_owned(),
            env: BTreeMap::new(),
        }
    }

    /// Names what's cached for it, as one path segment: the game's id,
    /// followed by a hash of the picks if there are any.
    fn cache_key(&self) -> String {
        if self.env.is_empty() {
            return self.game.clone();
        }
        let picks = serde_json::to_vec(&self.env).expect("strings serialize");
        format!("{}@{}", self.game, ContentHash::of(&picks).short())
    }

    /// What sources are told the mod's for.
    fn source_env(&self) -> Option<GameEnv> {
        (!self.env.is_empty()).then(|| GameEnv::from_picks(&self.env))
    }
}

/// Where a cache under `dir` keeps what it knows about a mod. Ids can be
/// paths or have characters that don't belong in file names, so the file is
/// named by a hash of the id.
fn cache_file(dir: &Path, game: &str, source: &str, id: &str) -> PathBuf {
    dir.join(game)
        .join(source)
        .join(format!("{}.json", ContentHash::of(id.as_bytes())))
}

/// Held while something is fetched, so others after the same thing wait.
type FetchLock = Arc<tokio::sync::Mutex<()>>;

/// The mods [`Patchwork::resolve_mods`] kept at the version they were
/// locked to while their new one waits on the user to download it, by key,
/// with the downloads they wait on.
type Held = BTreeMap<String, Vec<PendingDownload>>;

/// What [`Patchwork::update_mods`] did.
#[derive(Debug)]
pub struct Updated {
    pub lock: Lockfile,
    /// What the updates still queued (see [`Patchwork::waiting_updates`])
    /// wait on the user to download from the browser.
    pub waiting: Vec<PendingDownload>,
}

/// What [`Patchwork::lock_mod`] made of a mod.
enum Locking {
    /// Locked, along with its key if it had to be resolved.
    Locked(Box<LockedMod>, Option<String>),
    /// Resolved, or kept as it was, but its file isn't here yet:
    /// [`Patchwork::fetch_locking`] downloads it. Locking downloads them
    /// all once it knows every mod it needs, so it can tell how much
    /// there is. Its dependencies are known, and walked, already.
    Fetch(Box<ToFetch>),
}

/// What [`Patchwork::fetch_locking`] made of a mod once it tried to
/// download its file.
enum Fetched {
    Locked(Box<LockedMod>),
    /// Waiting on the user to download it.
    Pending(Vec<PendingDownload>),
    /// Its file changed since it was locked.
    Changed(Box<ArtifactChanged>),
}

/// A mod [`Patchwork::lock_mod`] has worked out, waiting on its file.
struct ToFetch {
    /// As it'll be locked once its file's here. Its `hash` is only right
    /// for one `kept`, and its `game_versions` are left to
    /// [`Patchwork::finish_resolved`].
    locked: LockedMod,
    /// Its key, if it had to be resolved.
    resolved: Option<String>,
    /// Whether it's as the old lockfile has it, so a file that's different
    /// is a change to it.
    kept: bool,
    /// Whether it's one of the profile's own mods.
    in_profile: bool,
    /// Where its file comes from. A local mod's is where it was added
    /// from, which `locked` doesn't keep.
    artifact: ArtifactLocation,
    /// Which versions of the game its source says it's for.
    game_versions: Option<GameVersions>,
    /// How big its file is, if its source said.
    size: Option<u64>,
}

/// Where a mod whose file [`Patchwork::resolve_mods`] has yet to download
/// goes, in the order its mods come out.
struct Place {
    /// Its index in the mods locked.
    at: usize,
    /// Its key, as it's locked.
    key: String,
    /// Its key, as it was asked for.
    asked: String,
    /// Its name, if it's one of the profile's own.
    name: Option<String>,
    /// What brought it in, if it isn't.
    by: Option<Brought>,
}

/// Passes on what downloading the files of a lock reports, counting what's
/// downloaded into the stage's [`Meter`].
struct Tally<'a> {
    reporter: &'a dyn Reporter,
    meter: &'a Meter<'a>,
    /// How much of each download has been counted, by the name it's
    /// reported under.
    counted: Mutex<HashMap<String, u64>>,
}

impl<'a> Tally<'a> {
    fn new(reporter: &'a dyn Reporter, meter: &'a Meter<'a>) -> Self {
        Self {
            reporter,
            meter,
            counted: Mutex::default(),
        }
    }

    /// Counts the mod named `name`, whose file is `size` bytes if that's
    /// known, as done, however it was `fetched`. One the store had all
    /// along is counted as downloaded; one that won't be downloaded (the
    /// user has to, or it failed) comes off the total.
    fn finished(&self, name: &str, size: Option<u64>, fetched: &Result<Fetched>) {
        let counted = self.counted.lock().unwrap().remove(name).unwrap_or(0);
        let left = size.map_or(0, |size| size.saturating_sub(counted));
        self.meter.update(false, |p| {
            p.done += 1;
            match fetched {
                Ok(Fetched::Locked(..) | Fetched::Changed(..)) => p.bytes += left,
                Ok(Fetched::Pending(..)) | Err(_) => {
                    p.total_bytes = p.total_bytes.map(|total| total.saturating_sub(left));
                    match fetched {
                        Ok(_) => p.waiting += 1,
                        Err(_) => p.failed += 1,
                    }
                }
            }
        });
    }
}

impl Reporter for Tally<'_> {
    fn report(&self, event: Event) {
        if let Event::Downloading {
            name, downloaded, ..
        } = &event
        {
            let before = self
                .counted
                .lock()
                .unwrap()
                .insert(name.clone(), *downloaded)
                .unwrap_or(0);
            if *downloaded > before {
                self.meter.add_bytes(downloaded - before);
            }
        }
        self.reporter.report(event);
    }
}

/// Adds the `dependencies` (as `source:id`) of the mod `parent` (asked for
/// as `asked_key`, by the name `name` if it's one of `loaded`'s own, and
/// brought in `by` another if not) to the next `level` of
/// [`Patchwork::resolve_mods`]'s walk.
fn walk_dependencies(
    loaded: &Profile,
    level: &mut Vec<(ModSpec, Option<String>, Option<Brought>)>,
    name: &Option<String>,
    by: Option<&Brought>,
    parent: String,
    asked_key: &str,
    dependencies: Vec<String>,
) {
    let root = match (name, by) {
        (Some(name), _) => name.clone(),
        (None, Some(by)) => by.root.clone(),
        (None, None) => parent.clone(),
    };
    for dep in dependencies {
        if let Some((source, id)) = dep.split_once(':') {
            let spec = ModSpec {
                source: source.to_owned(),
                id: id.to_owned(),
                version: loaded.dependency_version(&dep).map(str::to_owned),
            };
            let by = Brought {
                parent: parent.clone(),
                parent_key: asked_key.to_owned(),
                root: root.clone(),
            };
            level.push((spec, None, Some(by)));
        }
    }
}

/// Which mods brought a dependency into [`Patchwork::resolve_mods`]'s walk.
#[derive(Clone)]
struct Brought {
    /// The one that needs it.
    parent: String,
    /// Its `source:id`.
    parent_key: String,
    /// The profile's own mod `parent` is, or came from.
    root: String,
}

/// A mod [`Patchwork::resolve_mods`] found nothing to suit the profile of
/// (an [`Error::NoFit`]).
struct NoFit {
    /// Its name, if it's one of the profile's own.
    in_profile: Option<String>,
    /// The source's [`Error::NoFit`] message.
    message: String,
    /// The mod that needs it, if it's a dependency.
    needed_by: Option<String>,
    /// If it's a dependency, its `source:id` and the `source:id` of the mod
    /// that needs it, as that names it.
    keys: Option<(String, String)>,
    /// The profile's own mod it's a dependency of.
    root: Option<String>,
}

/// One [`Error::Blocked`] for every mod in `unfit`: removing them (or the
/// profile's mods that need them) clears it, and so might picking another
/// game version or loader, if the game has those to pick (`env`).
/// Picks `value` for `axis` in a profile's `picks` (`None`: the game's
/// default), checked against `defs`. If that changes what the profile runs
/// on, the axes that depend on it go back to their defaults.
fn set_pick(
    defs: &crate::game::EnvDefs,
    picks: &mut BTreeMap<String, String>,
    axis: &str,
    value: Option<&str>,
) -> Result<()> {
    let before = defs.picks(picks).get(axis).cloned();
    match value {
        Some(value) => {
            let value = defs.check(axis, value)?;
            picks.insert(axis.to_owned(), value);
        }
        None => {
            picks.remove(axis);
        }
    }
    if defs.picks(picks).get(axis) != before.as_ref() {
        for dependent in defs.dependents(axis) {
            picks.remove(dependent);
        }
    }
    Ok(())
}

fn no_fit_blocked(unfit: &[NoFit], env: bool) -> Error {
    let lines: Vec<String> = unfit
        .iter()
        .map(|u| match &u.needed_by {
            Some(by) => tr!(
                "no-fit-needed-by",
                message = u.message.as_str(),
                by = by.as_str()
            ),
            None => u.message.clone(),
        })
        .collect();
    let mut names: Vec<String> = Vec::new();
    for u in unfit {
        let name = u.in_profile.as_ref().or(u.root.as_ref());
        if let Some(name) = name
            && !names.contains(name)
        {
            names.push(name.clone());
        }
    }
    let title = match unfit {
        [one] => match &one.in_profile {
            Some(name) => tr!("no-fit-title-mod", name = name.as_str()),
            None => tr!("no-fit-title-dependency"),
        },
        _ => tr!("no-fit-title-many", count = unfit.len()),
    };
    // the mods to remove: those with no version, or the profile's own
    // that need them
    let own = unfit.iter().all(|u| u.needed_by.is_none());
    let name = match names.as_slice() {
        [one] => one.as_str(),
        _ => "",
    };
    let advice = match (env, own) {
        (true, true) => tr!("no-fit-advice-env", count = names.len()),
        (true, false) => tr!(
            "no-fit-advice-env-needing",
            count = names.len(),
            name = name
        ),
        (false, true) => tr!("no-fit-advice", count = names.len()),
        (false, false) => tr!("no-fit-advice-needing", count = names.len(), name = name),
    };
    // the dependencies that can't be got, if that's all they are, which
    // could just be listed by mistake
    let left_out: Option<Vec<LeftOut>> = unfit
        .iter()
        .map(|u| {
            let (key, dependency_key) = u.keys.clone()?;
            Some(LeftOut {
                key,
                dependency_key,
            })
        })
        .collect();
    let advice = match &left_out {
        Some(left_out) => format!(
            "{advice} {}",
            tr!("no-fit-advice-go-without", count = left_out.len())
        ),
        None => advice,
    };
    let detail = format!(
        "{}\n\n{advice}",
        lines
            .iter()
            .map(|l| format!("• {l}"))
            .collect::<Vec<_>>()
            .join("\n")
    );
    let mut fixes = Vec::new();
    if env {
        fixes.push(Fix::ProfileSettings);
    }
    if let Some(left_out) = left_out {
        let mut mods: Vec<String> = Vec::new();
        for by in unfit.iter().filter_map(|u| u.needed_by.as_ref()) {
            if !mods.contains(by) {
                mods.push(by.clone());
            }
        }
        fixes.push(Fix::GoWithout { left_out, mods });
    }
    if !names.is_empty() {
        fixes.push(Fix::RemoveMods { names });
    }
    Error::blocked_by(
        lines.join("; "),
        crate::fix::Blocker::with_fixes(title, detail, fixes),
    )
}

/// Which store entry a [`SourceFile`] is, saved under
/// [`Paths::source_files`].
#[derive(Debug, Serialize, Deserialize)]
struct KnownSourceFile {
    file: SourceFile,
    hash: ContentHash,
}

/// Which store entry a mod's download link is, saved under
/// [`Paths::downloaded_urls`]. The link itself isn't kept, as links can
/// carry keys: the file is named by it.
#[derive(Debug, Serialize, Deserialize)]
struct KnownUrl {
    hash: ContentHash,
}

/// The updates [`Patchwork::update_mods`] is waiting on downloads for,
/// in the profile's state as `waiting-updates.json`.
#[derive(Debug, Serialize, Deserialize)]
struct WaitingUpdates {
    /// As `<source>:<id>`.
    keys: Vec<String>,
}

/// A mod's summary as of when it was last fetched.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KnownSummary {
    pub id: String,
    pub fetched: Timestamp,
    /// `None` if the source has nothing to show for the mod.
    pub summary: Option<ModSummary>,
}

impl KnownSummary {
    /// The same as [`KnownVersions::TTL`], for summaries, which matter less
    /// and change less.
    pub const TTL: SignedDuration = SignedDuration::from_hours(24);

    /// Whether it's old enough to fetch again, or is behind `versions` (see
    /// [`KnownSummary::is_behind`]).
    pub fn is_stale(&self, versions: Option<&KnownVersions>) -> bool {
        Timestamp::now().duration_since(self.fetched) > Self::TTL
            || versions.is_some_and(|v| self.is_behind(v))
    }

    /// Whether versions fetched after it have a newer version than the one
    /// it knew about, so its details (when the mod was updated, say) are out
    /// of date. Sources whose summaries name versions differently from
    /// their version lists just get their summary fetched again each time
    /// the versions are.
    pub fn is_behind(&self, versions: &KnownVersions) -> bool {
        let latest = self
            .summary
            .as_ref()
            .and_then(|s| s.latest_version.as_ref());
        match (latest, versions.versions.newest()) {
            (Some(latest), Some(newest)) => versions.fetched > self.fetched && latest != newest,
            _ => false,
        }
    }
}

/// How to import a profile; see [`Patchwork::import_profile`].
#[derive(Debug, Clone, Default)]
pub struct ImportOptions<'a> {
    /// Worked out from the input if not given.
    pub format: Option<&'a str>,
    /// Needed for formats that don't record the game, unless only one game
    /// supports the format.
    pub game: Option<&'a str>,
    /// Defaults to the name the profile was shared with.
    pub name: Option<&'a str>,
    /// Overwrite the mods of a profile that's already here: the same profile
    /// imported before (matched by id), or else one with the same name. The
    /// existing profile keeps its name.
    pub replace: bool,
    /// Which version to import, when the input is a link to a pack (see
    /// [`Patchwork::find_pack`]): its version number. The version the link
    /// pins if not given, or else the pack's default.
    pub pack_version: Option<&'a str>,
    /// What to pick for the game's `[env]` axes (as a new profile's are:
    /// Minecraft's version and mod loader, say), for imports that don't say
    /// themselves, like a list of mod links. Their mods are looked up for
    /// it. Left out for imports that say, like a modpack.
    pub env: Option<&'a BTreeMap<String, String>>,
}

/// A pack that a link is to; see [`Patchwork::find_pack`].
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FoundPack {
    pub source: String,
    pub id: String,
    /// The version number the link pins, if it does.
    pub pinned: Option<String>,
    #[serde(flatten)]
    pub pack: Pack,
}

impl FoundPack {
    /// The version to import: `wanted`, or else the one the link pins, or
    /// else the pack's default (or newest).
    fn pick(&self, wanted: Option<&str>) -> Result<&crate::source::PackVersion> {
        let versions = &self.pack.versions;
        let find = |number: &str| versions.iter().find(|v| v.number == number);
        if let Some(wanted) = wanted {
            return find(wanted).ok_or_else(|| {
                Error::invalid(tr!(
                    "pack-no-version",
                    name = self.pack.name.as_str(),
                    version = wanted.to_string()
                ))
            });
        }
        self.pinned
            .as_deref()
            .and_then(find)
            .or_else(|| self.pack.default.as_deref().and_then(find))
            .or_else(|| versions.first())
            .ok_or_else(|| Error::invalid(tr!("pack-no-versions", name = self.pack.name.as_str())))
    }
}

#[derive(Debug, Clone)]
pub struct Imported {
    pub profile: ProfileRef,
    pub label: String,
    pub format: String,
    pub mods: usize,
    pub replaced: bool,
}

pub struct Builder {
    paths: Paths,
    registered: Registered,
    reporter: Arc<dyn Reporter>,
    /// Reported once it opens, when there's a reporter to report them to.
    warnings: Vec<String>,
}

impl Builder {
    /// Where it opens patchwork, for extensions that are loaded from there.
    pub fn paths(&self) -> &Paths {
        &self.paths
    }

    /// A problem to report when it opens, such as an installed extension
    /// that couldn't be loaded.
    pub fn warn(mut self, warning: impl Into<String>) -> Self {
        self.warnings.push(warning.into());
        self
    }

    /// Adds everything `extension` registers. Two things of the same kind
    /// with the same id, from any two extensions, stop [`Builder::open`].
    pub fn extension(mut self, extension: impl Extension + 'static) -> Self {
        self.registered.extension(extension);
        self
    }

    /// Adds a source outside of any extension, as tests do.
    pub fn source(mut self, source: impl Source + 'static) -> Self {
        self.registered.source(None, source);
        self
    }

    /// Adds a deployer outside of any extension, as tests do.
    pub fn deployer(mut self, deployer: impl Deployer + 'static) -> Self {
        self.registered.deployer(None, deployer);
        self
    }

    /// Adds a profile format outside of any extension, as tests do.
    pub fn format(mut self, format: impl ProfileFormat + 'static) -> Self {
        self.registered.format(None, format);
        self
    }

    /// Adds a runner outside of any extension, as tests do.
    pub fn runner(mut self, runner: impl launch::Runner + 'static) -> Self {
        self.registered.runner(None, runner);
        self
    }

    pub fn reporter(mut self, reporter: impl Reporter + 'static) -> Self {
        self.reporter = Arc::new(reporter);
        self
    }

    /// Takes the state lock and loads the registry.
    pub fn open(self) -> Result<Patchwork> {
        let mut registered = self.registered;
        registered.check_uses();
        if !registered.problems.is_empty() {
            return Err(Error::invalid(format!(
                "patchwork was built with conflicting extensions: {}",
                registered.problems.join("; ")
            )));
        }
        let lock = StateLock::acquire(&self.paths.lock_file())?;
        relocate::remove_leftover(&self.paths, self.reporter.as_ref());
        let registry = load_registry(&self.paths, &registered.deployers)?;
        let settings = Settings::load(&self.paths, &source_specs(&registered.sources))?;
        for problem in self.warnings.iter().chain(&settings.problems) {
            self.reporter.report(Event::Warning(problem.clone()));
        }
        let patchwork = Patchwork {
            store: Store::new(self.paths.store()),
            registry: RwLock::new(Arc::new(registry)),
            settings: RwLock::new(Arc::new(settings)),
            paths: self.paths,
            sources: registered.sources,
            deployers: registered.deployers,
            formats: registered.formats,
            runners: registered.runners,
            extensions: registered.extensions,
            lists: registered.lists,
            transforms: registered.transforms,
            options: registered.options,
            checks: registered.checks,
            actions: registered.actions,
            migration_notes: registered.migration_notes,
            config_formats: registered.config_formats,
            account_kinds: registered.account_kinds,
            provisioners: registered.provisioners,
            game_setups: registered.game_setups,
            accounts_lock: Mutex::default(),
            account_refresh: tokio::sync::Mutex::default(),
            uses: registered.uses,
            reporter: self.reporter,
            categories: Mutex::default(),
            fetching_versions: Mutex::default(),
            local_origins: Mutex::default(),
            deploy_states: Mutex::default(),
            changed: broadcast::channel(CHANGES_BUFFERED).0,
            removing: Mutex::default(),
            _lock: lock,
        };
        patchwork.migrate_profiles()?;
        patchwork.migrate_profile_state()?;
        Ok(patchwork)
    }
}

/// What [`Patchwork::detect_games`] did, by game id.
#[derive(Debug, Default, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Detected {
    /// Games that weren't set up and now are.
    pub added: Vec<String>,
    /// Games whose folder had gone, moved to where they were found now.
    pub moved: Vec<String>,
    /// Games whose folder has gone and that couldn't be found again. Their
    /// settings are kept, in case it's on a drive that isn't plugged in.
    pub missing: Vec<String>,
    /// Games that aren't set up and were found in more than one place, so
    /// the user has to pick.
    pub ambiguous: Vec<String>,
    /// Games that were found but couldn't be set up, with why.
    pub failed: Vec<(String, String)>,
}

/// Everything a frontend needs. The CLI is a thin layer over this, and a GUI
/// should be able to be one too.
pub struct Patchwork {
    paths: Paths,
    /// Swapped out whole when game definitions change, so anything already
    /// working from the old one carries on undisturbed.
    registry: RwLock<Arc<Registry>>,
    /// Swapped out whole when they change, like the registry.
    settings: RwLock<Arc<Settings>>,
    store: Store,
    sources: BTreeMap<String, Arc<dyn Source>>,
    deployers: BTreeMap<String, Arc<dyn Deployer>>,
    formats: BTreeMap<String, Arc<dyn ProfileFormat>>,
    runners: BTreeMap<String, Arc<dyn launch::Runner>>,
    extensions: BTreeMap<String, Arc<dyn Extension>>,
    /// By hook id; see [`crate::list`].
    lists: BTreeMap<String, Hook<dyn OrderedList>>,
    /// In the order they run; see [`crate::options`].
    transforms: Vec<Hook<dyn ModTransform>>,
    /// By hook id.
    options: BTreeMap<String, Hook<dyn ModOptions>>,
    /// By hook id, which is the order they run in; see [`crate::check`].
    checks: BTreeMap<String, Hook<dyn crate::check::Check>>,
    /// By hook id; see [`crate::action`].
    actions: BTreeMap<String, Hook<dyn crate::action::Action>>,
    /// By hook id; see [`crate::migration_note`].
    migration_notes: BTreeMap<String, Hook<dyn crate::migration_note::MigrationNotes>>,
    /// By hook id; see [`crate::config`].
    config_formats: BTreeMap<String, Hook<dyn crate::config::ConfigFormat>>,
    /// By hook id; see [`crate::account`].
    account_kinds: BTreeMap<String, Hook<dyn crate::account::AccountKind>>,
    /// By hook id; see [`crate::provision`].
    provisioners: BTreeMap<String, Hook<dyn crate::provision::Provisioner>>,
    /// By hook id; see [`crate::game_setup`].
    game_setups: BTreeMap<String, Hook<dyn crate::game_setup::GameSetup>>,
    /// Held while an extension's accounts file is read and written again.
    accounts_lock: Mutex<()>,
    /// Held while an account's tokens are refreshed for a launch.
    account_refresh: tokio::sync::Mutex<()>,
    /// The other extensions' hooks each extension uses, by extension.
    uses: BTreeMap<&'static str, Vec<&'static str>>,
    reporter: Arc<dyn Reporter>,
    /// Each source's search categories for each game, by `(source, game)`.
    /// They hardly ever change, and a search by category needs them, so
    /// they're only fetched once.
    categories: Mutex<HashMap<(String, String), Vec<Category>>>,
    /// A lock for each mod whose versions are being fetched, by `(game,
    /// source, id)`, so a fetch already underway is waited on rather than
    /// repeated.
    fetching_versions: Mutex<HashMap<(String, String, String), FetchLock>>,
    /// See [`local::OriginsCache`].
    local_origins: Mutex<local::OriginsCache>,
    /// The deploy states read so far, by file; see
    /// [`Patchwork::deploy_state`].
    deploy_states: Mutex<HashMap<PathBuf, (fsutil::FileStamp, Arc<DeployState>)>>,
    /// Told about every change to a profile or its lockfile; see
    /// [`Patchwork::watch_profiles`].
    changed: broadcast::Sender<ProfileChange>,
    /// Held while a profile's removed or saved from a sync, so a sync
    /// underway can't bring back a profile removed meanwhile.
    removing: Mutex<()>,
    _lock: StateLock,
}

impl Patchwork {
    pub fn builder(paths: Paths) -> Builder {
        Builder {
            paths,
            registered: Registered::default(),
            reporter: Arc::new(Silent),
            warnings: Vec::new(),
        }
    }

    pub fn paths(&self) -> &Paths {
        &self.paths
    }

    /// The registry as it is now. Hold on to it for as long as you need a
    /// consistent view; [`Patchwork::reload_registry`] won't change it.
    pub fn registry(&self) -> Arc<Registry> {
        self.registry.read().unwrap().clone()
    }

    /// Loads the registry again, picking up definitions added or changed on
    /// disk since patchwork was opened.
    pub fn reload_registry(&self) -> Result<()> {
        let registry = load_registry(&self.paths, &self.deployers)?;
        *self.registry.write().unwrap() = Arc::new(registry);
        // a game's sources may be set up differently now
        self.categories.lock().unwrap().clear();
        Ok(())
    }

    pub fn has_source(&self, id: &str) -> bool {
        self.sources.contains_key(id)
    }

    // Settings

    /// The user's settings for sources as they are now.
    fn settings(&self) -> Arc<Settings> {
        self.settings.read().unwrap().clone()
    }

    /// Sources that take settings, as `(id, name)`.
    pub fn configurable_sources(&self) -> Vec<(&str, String)> {
        self.sources
            .iter()
            .filter(|(_, s)| !s.settings().is_empty())
            .map(|(id, s)| (id.as_str(), s.name()))
            .collect()
    }

    /// The sources a game added by hand can get its mods from, with what
    /// each needs to know about the game (see [`Source::game_settings`]).
    pub fn game_sources(&self) -> Vec<(&str, String, Vec<SettingSpec>)> {
        let mut sources: Vec<_> = self
            .sources
            .iter()
            .filter_map(|(id, s)| Some((id.as_str(), s.name(), s.game_settings()?)))
            .collect();
        sources.sort_by_key(|(_, name, _)| name.to_lowercase());
        sources
    }

    /// The `[sources.<id>]` table for a game added by hand, from the text
    /// the user typed for each of `source`'s [`Source::game_settings`].
    pub fn game_source_config(
        &self,
        source: &str,
        values: &BTreeMap<String, String>,
    ) -> Result<toml::Table> {
        let Some(specs) = self.source(source)?.game_settings() else {
            return Err(Error::invalid(format!(
                "source `{source}` can't be set up for a game by hand"
            )));
        };
        let mut table = toml::Table::new();
        for spec in &specs {
            let text = values.get(spec.key).map_or("", |v| v.as_str());
            table.insert(spec.key.to_owned(), spec.parse(text)?);
        }
        Ok(table)
    }

    pub fn source_settings(&self, source: &str) -> Result<Vec<SettingState>> {
        let specs = self.source(source)?.settings();
        Ok(self.settings().states(source, &specs))
    }

    /// Sets one of a source's settings, or clears it if `value` is `None`.
    /// Returns where it was saved: secrets go in the system keychain if
    /// there is one. An environment variable for it still takes its place.
    pub fn set_source_setting(
        &self,
        source: &str,
        key: &str,
        value: Option<toml::Value>,
    ) -> Result<Option<Origin>> {
        let found = self.source(source)?;
        let specs = found.settings();
        let spec = SettingSpec::find(&specs, &found.name(), key)?;
        let origin = Settings::save(&self.paths, source, spec, value)?;
        let settings = Settings::load(&self.paths, &source_specs(&self.sources))?;
        *self.settings.write().unwrap() = Arc::new(settings);
        // what a source can see may depend on who it's signed in as
        self.categories.lock().unwrap().clear();
        Ok(origin)
    }

    /// Asks a source whether its settings work, and what they amount to
    /// (the account an API key is for, say).
    pub async fn check_source_settings(&self, source: &str) -> Result<Option<String>> {
        let settings = self.settings();
        self.source(source)?
            .check_settings(settings.source(source))
            .await
    }

    // Games

    pub fn game_install(&self, game: &str) -> Result<Option<GameInstall>> {
        fsutil::read_toml(&self.install_file(game))
    }

    /// Sets where a game is installed, keeping the rest of its settings.
    pub fn set_game_path(&self, game: &str, path: &Path) -> Result<GameInstall> {
        let install = match self.game_install(game)? {
            Some(install) => GameInstall {
                path: path.to_owned(),
                ..install
            },
            None => GameInstall::new(path.to_owned()),
        };
        self.set_game_install(game, install)
    }

    /// Where [`Patchwork::make_prefix`] makes `game`'s Wine prefix when it
    /// isn't told where.
    pub fn own_prefix(&self, game: &str) -> PathBuf {
        self.paths.data.join("prefixes").join(game)
    }

    /// Makes a Wine prefix for `game` at `path`, or in patchwork's own
    /// folder for it ([`Patchwork::own_prefix`]), and has the game run in
    /// it from now on. One that's there already is used as it is. Runs Wine
    /// (`wineboot`), which can take a while, and may show a window of its
    /// own.
    pub fn make_prefix(&self, game: &str, path: Option<&Path>) -> Result<GameInstall> {
        let registry = self.registry();
        let def = &registry.game(game)?.value;
        let Some(install) = self.game_install(game)? else {
            return Err(not_installed(def));
        };
        let path = match path {
            Some(path) => std::path::absolute(path).at(path)?,
            None => self.own_prefix(game),
        };
        if !path.join("drive_c").is_dir() {
            launch::runner::make_prefix(&install.runners, &path)?;
        }
        self.set_game_install(
            game,
            GameInstall {
                prefix: Some(path),
                ..install
            },
        )
    }

    /// Replaces a game's settings, after checking them. Returns them as
    /// saved, with the path made absolute.
    ///
    /// Setting up a game that wasn't counts as a change to each of its
    /// profiles (see [`Patchwork::watch_profiles`]), so sync downloads the
    /// mods it skipped while the game wasn't here.
    pub fn set_game_install(&self, game: &str, install: GameInstall) -> Result<GameInstall> {
        let registry = self.registry();
        let def = &registry.game(game)?.value;
        let GameInstall {
            path,
            link,
            deployer,
            roots,
            prefix,
            launch,
            exe,
            runner,
            runners,
            dll_overrides,
            play_only,
        } = install;
        let path = existing_dir(&path)?;
        let saved = self.game_install(game)?;
        // kept relative to the game's folder when it's in it, so it
        // follows the game if that moves
        let exe = exe
            .map(|exe| {
                let file = path.join(&exe);
                let file = file.canonicalize().at(&file)?;
                if !file.is_file() {
                    return Err(Error::invalid(tr!(
                        "not-a-file",
                        path = file.display().to_string()
                    )));
                }
                Ok(match file.strip_prefix(&path) {
                    Ok(rel) => rel.to_owned(),
                    Err(_) => file,
                })
            })
            .transpose()?;
        let roots = roots
            .into_iter()
            .map(|(id, dir)| {
                if def.roots.get(&id).is_none() {
                    let has: Vec<_> = def.roots.iter().map(|(id, _)| id.as_str()).collect();
                    return Err(Error::invalid(tr!(
                        "game-no-folder",
                        game = def.name.as_str(),
                        id = id.to_string(),
                        count = has.len(),
                        has = and_list(&has)
                    )));
                }
                Ok((id, existing_dir(&dir)?))
            })
            .collect::<Result<_>>()?;
        // Wine makes a prefix where it's told, but only with the right
        // settings (a 64-bit one, say), so patchwork offers to.
        if let Some(p) = &prefix
            && !p.exists()
        {
            let shown = p.display().to_string();
            return Err(Error::blocked(
                tr!("prefix-missing", path = shown.as_str()),
                tr!("prefix-missing-title"),
                tr!(
                    "prefix-missing-detail",
                    path = shown,
                    game = def.name.as_str()
                ),
                Fix::MakePrefix {
                    game: game.to_owned(),
                    name: def.name.clone(),
                    path: Some(std::path::absolute(p).at(p)?),
                },
            ));
        }
        // Steam's compatdata folders have the prefix in `pfx`.
        let prefix = prefix
            .map(|p| existing_dir(&p))
            .transpose()?
            .map(|p| match p.join("pfx") {
                pfx if !p.join("drive_c").is_dir() && pfx.join("drive_c").is_dir() => pfx,
                _ => p,
            });
        let specs = self.deployer(&def.deployer.kind)?.settings();
        for (key, value) in &deployer {
            SettingSpec::find(&specs, &format!("{}'s deployer", def.name), key)?.check(value)?;
        }
        // What's already saved isn't checked: a definition changing shouldn't
        // stop anything else being changed, and it's ignored or explained
        // when it comes to launching.
        let known = launch::Runners::new(&self.runners, &registry);
        if let Some(id) = &runner
            && saved.as_ref().and_then(|s| s.runner.as_ref()) != Some(id)
        {
            known.get(id)?;
        }
        if let Some(id) = &launch
            && saved.as_ref().and_then(|s| s.launch.as_ref()) != Some(id)
        {
            let options = launch::options(def, &path, None, None);
            if !options.iter().any(|o| o.id == *id) {
                let ids: Vec<_> = options.iter().map(|o| o.id.as_str()).collect();
                return Err(Error::invalid(tr!(
                    "game-no-launch",
                    game = def.name.as_str(),
                    id = id.to_string(),
                    ids = or_list(&ids)
                )));
            }
        }
        for (id, set) in &runners {
            let Ok(found) = known.get(id) else { continue };
            let specs: Vec<_> = found.settings().into_iter().map(|s| s.spec).collect();
            for (key, value) in set {
                SettingSpec::find(&specs, &format!("the runner `{id}`"), key)?.check(value)?;
            }
        }
        // saved the way Wine writes them, so `DXGI.dll = N,B` reads the same
        let dll_overrides = dll_overrides
            .map(|text| launch::dll::parse_overrides(&text))
            .transpose()?
            .map(|o| launch::dll::format_overrides(&o))
            .filter(|text| !text.is_empty());
        let install = GameInstall {
            path,
            link,
            deployer,
            roots,
            prefix,
            launch,
            exe,
            runner,
            runners,
            dll_overrides,
            play_only,
        };
        // Instances use the install's link method and other roots too.
        let was = saved.as_ref().and_then(|i| i.link);
        for target in self.targets_of(game)? {
            let state = self.deploy_state(&target)?;
            let path = match &target {
                DeployTarget::Game(_) => install.path.clone(),
                DeployTarget::Instance { profile, .. } => self.instance_dir(profile),
            };
            let roots = GameInstall {
                path,
                ..install.clone()
            };
            if let Some((_, was)) = state.moved_root(&resolve_roots(def, &roots).roots()) {
                return Err(self.redeploy_after(
                    &target,
                    state.profile.as_deref(),
                    tr!("folder-change-deployed", path = was.display().to_string()),
                    &tr!(
                        "folder-change-deployed-why",
                        path = was.display().to_string(),
                        game = def.name.as_str()
                    ),
                )?);
            }
            // files already placed stay the way they were placed, so the
            // method can only change while there aren't any
            if was.unwrap_or(def.link) != install.link.unwrap_or(def.link)
                && !state.files.is_empty()
            {
                return Err(self.redeploy_after(
                    &target,
                    state.profile.as_deref(),
                    tr!(
                        "link-change-deployed",
                        path = state.root.display().to_string()
                    ),
                    &tr!("link-change-deployed-why"),
                )?);
            }
        }
        fsutil::write_toml(&self.install_file(game), &install)?;
        if saved.is_none() {
            // its profiles' mods weren't downloaded while it wasn't set up
            // (see `download_locked`); this has sync catch up
            // the settings are saved, so a profile that won't load doesn't
            // fail this
            for (profile, loaded) in self.profiles().unwrap_or_default() {
                if loaded.game == game {
                    self.profile_changed(&profile, false);
                }
            }
        }
        Ok(install)
    }

    /// The settings `game`'s deployer takes, with what's set for this game
    /// and what the game's definition says otherwise.
    pub fn deployer_settings(&self, game: &str) -> Result<Vec<SettingState>> {
        let registry = self.registry();
        let def = &registry.game(game)?.value;
        let set = self
            .game_install(game)?
            .map(|i| i.deployer)
            .unwrap_or_default();
        Ok(self
            .deployer(&def.deployer.kind)?
            .settings()
            .into_iter()
            .map(|spec| SettingState {
                value: set.get(spec.key).cloned(),
                default: def.deployer.config.get(spec.key).cloned(),
                origin: set.get(spec.key).map(|_| Origin::File),
                suggestions: Vec::new(),
                automatic: None,
                spec,
            })
            .collect())
    }

    /// The deployer config and link method to deploy `game` with: the
    /// definition's, with the user's settings on top. Also returns the
    /// user's deployer settings on their own.
    fn deploy_config(&self, game: &GameDef) -> Result<(toml::Table, LinkMethod, toml::Table)> {
        let install = self.game_install(&game.id)?;
        let mut config = game.deployer.config.clone();
        let (link, overrides) = match install {
            Some(i) => (i.link.unwrap_or(game.link), i.deployer),
            None => (game.link, toml::Table::new()),
        };
        // only settings the deployer still takes, in case it's changed since
        let specs = self.deployer(&game.deployer.kind)?.settings();
        let overrides: toml::Table = overrides
            .into_iter()
            .filter(|(k, v)| specs.iter().any(|s| s.key == k && s.check(v).is_ok()))
            .collect();
        config.extend(overrides.clone());
        Ok((config, link, overrides))
    }

    /// Where `game` looks to be installed on this machine, so it can be set
    /// up without the user having to find it.
    pub fn find_installs(&self, game: &str) -> Result<Vec<Found>> {
        let registry = self.registry();
        Ok(Locator::scan().find(&registry.game(game)?.value))
    }

    /// Brings every game's install folder up to date with what `locator`
    /// finds: games that aren't set up are set up where they're found, and
    /// games whose folder has gone are moved to where they're found now. A
    /// game that's set up and whose folder is still there is never moved,
    /// and nothing is set up for a game found in more than one place.
    pub fn detect_games(&self, locator: &Locator) -> Detected {
        let registry = self.registry();
        let mut detected = Detected::default();
        for entry in registry.games().filter(|e| !e.value.hidden) {
            let game = &entry.value;
            let current = match self.game_install(&game.id) {
                Ok(current) => current.map(|i| i.path),
                Err(e) => {
                    detected.failed.push((game.id.clone(), e.to_string()));
                    continue;
                }
            };
            if current.as_ref().is_some_and(|p| p.is_dir()) {
                continue;
            }
            let found = locator.find(game);
            let [found] = found.as_slice() else {
                if found.len() > 1 && current.is_none() {
                    detected.ambiguous.push(game.id.clone());
                } else if current.is_some() {
                    detected.missing.push(game.id.clone());
                }
                continue;
            };
            match self.set_game_path(&game.id, &found.path) {
                Ok(_) if current.is_some() => detected.moved.push(game.id.clone()),
                Ok(_) => detected.added.push(game.id.clone()),
                Err(e) => detected.failed.push((game.id.clone(), e.to_string())),
            }
        }
        detected
    }

    /// The ways `game` can be started, the default one marked. `None` if
    /// it hasn't been set up.
    pub fn launch_options(&self, game: &str) -> Result<Option<Vec<LaunchOption>>> {
        let Some(install) = self.game_install(game)? else {
            return Ok(None);
        };
        let registry = self.registry();
        Ok(Some(launch::options(
            &registry.game(game)?.value,
            &install.path,
            install.launch.as_deref(),
            install.exe_path().as_deref(),
        )))
    }

    /// The runners that can be picked for `game`, and how each would do with
    /// its default launch option. `None` if it hasn't been set up.
    pub fn runner_choices(&self, game: &str) -> Result<Option<launch::RunnerChoices>> {
        let Some(install) = self.game_install(game)? else {
            return Ok(None);
        };
        let registry = self.registry();
        let def = &registry.game(game)?.value;
        let state = self.deploy_state(&DeployTarget::Game(game.to_owned()))?;
        // Java only starts games patchwork set up itself
        let also: &[&str] = match self.can_provision(def) {
            true => &[launch::java::ID],
            false => &[],
        };
        Ok(Some(launch::runner_choices(
            def,
            &launch::Setup::find(def, &install, &state),
            &launch::Runners::new(&self.runners, &registry),
            also,
        )))
    }

    /// How to start `game` the way `option` says (by id), or the default
    /// way, with whatever's deployed to it now. Deploying a profile first
    /// is up to the caller. `runner` is a runner to use this once, instead
    /// of the one picked for the game or the launch's own list.
    pub fn plan_launch(
        &self,
        game: &str,
        option: Option<&str>,
        runner: Option<&str>,
    ) -> Result<Launch> {
        let registry = self.registry();
        let def = &registry.game(game)?.value;
        let install = self.game_install(game)?.ok_or_else(|| not_installed(def))?;
        let state = self.deploy_state(&DeployTarget::Game(game.to_owned()))?;
        let runners = launch::Runners::new(&self.runners, &registry);
        let mut setup = launch::Setup::find(def, &install, &state);
        if let Some(runner) = runner {
            setup.runner = Some(runner.to_owned());
        }
        launch::plan(def, option, &setup, &runners)
    }

    fn install_file(&self, game: &str) -> PathBuf {
        self.paths.game_installs().join(format!("{game}.toml"))
    }

    /// What can be found out about the game `target` deploys to, such as
    /// its version. `None` if it hasn't been set up.
    pub fn game_env(&self, target: &DeployTarget) -> Result<Option<GameEnv>> {
        let Some(root) = self.target_root(target)? else {
            return Ok(None);
        };
        let registry = self.registry();
        let game = &registry.game(target.game())?.value;
        Ok(Some(GameEnv::detect(game, &root)))
    }

    /// What `profile` runs on: what [`Patchwork::game_env`] finds, with
    /// what the profile picks for the game's `[env]` on top. `None` if
    /// there's nothing to go on.
    pub fn profile_env(&self, profile: &ProfileRef) -> Result<Option<GameEnv>> {
        self.env_of(&self.load_profile(profile)?)
    }

    /// What `loaded`'s mods' versions and changelogs are looked up for.
    pub fn lookup(&self, loaded: &Profile) -> Result<Lookup> {
        let registry = self.registry();
        let game = &registry.game(&loaded.game)?.value;
        let mut env = game.env.picks(&loaded.env);
        // Which version is installed, unless the profile picks one, so
        // sources list versions for it as they resolve them, and an update
        // to the game fetches them again. A game that can't be found just
        // goes without.
        if !env.contains_key(EnvDefs::VERSION)
            && let Some(version) = self.env_of(loaded).ok().flatten().and_then(|e| e.version)
        {
            env.insert(EnvDefs::VERSION.to_owned(), version);
        }
        Ok(Lookup {
            game: loaded.game.clone(),
            env,
        })
    }

    fn env_of(&self, loaded: &Profile) -> Result<Option<GameEnv>> {
        let root = self.target_root(&self.deploy_target(loaded)?)?;
        let registry = self.registry();
        let game = &registry.game(&loaded.game)?.value;
        Ok(GameEnv::for_profile(game, root.as_deref(), loaded))
    }

    /// Saves a new game definition to the user's registry (`<config>/games/`)
    /// and reloads the registry so it can be used straight away. Refuses ids
    /// that are already defined anywhere, so this never shadows a builtin or
    /// registry game by accident.
    pub fn add_game(&self, mut def: GameDef) -> Result<()> {
        validate_game_id(&def.id)?;
        if def.name.trim().is_empty() {
            return Err(Error::invalid(tr!("game-needs-name")));
        }
        if self.registry().game(&def.id).is_ok() {
            return Err(Error::invalid(tr!("game-id-taken", id = def.id.as_str())));
        }
        if !self.deployers.contains_key(&def.deployer.kind) {
            return Err(Error::UnknownDeployer(def.deployer.kind.clone()));
        }
        if let Some(source) = def.sources.keys().find(|s| !self.has_source(s)) {
            return Err(Error::UnknownSource(source.clone()));
        }
        def.schema = GAME_SCHEMA;
        let path = self
            .paths
            .user_registry()
            .join("games")
            .join(format!("{}.toml", def.id));
        fsutil::write_toml(&path, &def)?;
        self.reload_registry()
    }

    /// Each of game `game`'s [`crate::edits::game::GAME_FIELDS`], with
    /// what its definition says and what the user's own file for it
    /// changes that to. Fields of a game only the user's file defines (one
    /// they added) have nothing from a definition.
    pub fn game_fields(&self, game: &str) -> Result<Vec<FieldInfo>> {
        let registry = self.registry();
        registry.game(game)?;
        let file = UserGameFile::load(&self.paths, game)?;
        Ok(file.fields(registry.game_before_user(game)))
    }

    /// Changes fields of game `game` by id, in the user's own file for it
    /// (`<config>/games/<id>.toml`), and reloads the registry; a field
    /// given `None` goes back to what its definition says. Fields not
    /// given, and anything else in the file, are left as they are. Nothing
    /// is saved if any of them can't be changed like that.
    pub fn set_game_edits(
        &self,
        game: &str,
        changes: BTreeMap<String, Option<FieldValue>>,
    ) -> Result<()> {
        let registry = self.registry();
        registry.game(game)?;
        let defined = registry.game_before_user(game).is_some();
        let mut file = UserGameFile::load(&self.paths, game)?;
        for (id, value) in changes {
            let field = game_field(&id)
                .ok_or_else(|| Error::invalid(format!("games have no field `{id}` to change")))?;
            let value = value
                .map(|v| field.kind.check(field.id, v))
                .transpose()?
                .flatten();
            if value.is_none() && !defined && field.key == "name" {
                return Err(Error::invalid(tr!("game-needs-name")));
            }
            file.set(field, value);
        }
        registry.check_user_game(game, file.table()?, file.path())?;
        drop(registry);
        file.save()?;
        self.reload_registry()
    }

    // Mods

    /// Turns what the user typed into a mod spec: `source:id`, or a bare path
    /// for the `local` source.
    pub fn parse_spec(&self, spec: &str, version: Option<String>) -> Result<ModSpec> {
        if let Some((source, id)) = spec.split_once(':')
            && self.sources.contains_key(source)
        {
            return Ok(ModSpec {
                source: source.to_owned(),
                id: id.to_owned(),
                version,
            });
        }
        if self.sources.contains_key(LOCAL) && Path::new(spec).exists() {
            return Ok(ModSpec {
                source: LOCAL.to_owned(),
                id: spec.to_owned(),
                version,
            });
        }
        match spec.split_once(':') {
            Some((source, _)) => Err(Error::UnknownSource(source.to_owned())),
            None => Err(Error::invalid(tr!(
                "not-a-mod-spec",
                spec = spec.to_string()
            ))),
        }
    }

    /// Turns a link to a mod's page (or a download) into a mod spec for
    /// `game`, asking each source whether it's one of theirs and falling
    /// back to the `url` source for any other http(s) link.
    pub fn parse_link(&self, game: &str, link: &str) -> Result<ModSpec> {
        const FALLBACK: &str = "url";
        let link = link.trim();
        if let Some(spec) = self.source_link(game, link)? {
            return Ok(spec);
        }
        let is_http = link.starts_with("https://") || link.starts_with("http://");
        if is_http && self.sources.contains_key(FALLBACK) {
            return Ok(ModSpec {
                source: FALLBACK.to_owned(),
                id: link.to_owned(),
                version: None,
            });
        }
        Err(Error::invalid(tr!("unknown-link", link = link.to_string())))
    }

    /// The mod that `link` is a page of, asking each source but the `url`
    /// one (which takes any link) whether it's one of theirs.
    fn source_link(&self, game: &str, link: &str) -> Result<Option<ModSpec>> {
        let registry = self.registry();
        let def = &registry.game(game)?.value;
        let settings = self.settings();
        for (id, source) in self.sources.iter().filter(|(id, _)| *id != "url") {
            let ctx = SourceContext {
                game: def,
                config: def.sources.get(id),
                settings: settings.source(id),
                env: None,
                links: registry.links(),
            };
            if let Some(spec) = source.parse_url(&ctx, link)? {
                return Ok(Some(spec));
            }
        }
        Ok(None)
    }

    /// Gives soft dependencies that only have a page a key, when the page
    /// is one of a source's mods, so they can be added and found in the
    /// profile. Nexus lists a Thunderstore page this way, for one. Pages
    /// that are a source's but for another game stay as they are.
    fn key_soft_links<'a>(
        &self,
        game: &str,
        soft: impl IntoIterator<Item = &'a mut SoftDependency>,
    ) {
        for dep in soft.into_iter().filter(|d| d.key.is_none()) {
            let Some(url) = &dep.url else { continue };
            if let Ok(Some(spec)) = self.source_link(game, url) {
                dep.key = Some(mod_key(&spec.source, &spec.id));
            }
        }
    }

    /// The files a mod could be added to `profile` as, when its spec doesn't
    /// say which; see [`Source::choices`]. Empty means it can be added as
    /// it is.
    pub async fn file_choices(
        &self,
        profile: &ProfileRef,
        spec: &ModSpec,
    ) -> Result<Vec<FileChoice>> {
        let loaded = self.load_profile(profile)?;
        let source = self.source(&spec.source)?;
        let env = self.env_of(&loaded)?;
        let registry = self.registry();
        let game = &registry.game(&loaded.game)?.value;
        let settings = self.settings();
        let ctx = SourceContext {
            game,
            config: game.sources.get(&spec.source),
            settings: settings.source(&spec.source),
            env: env.as_ref(),
            links: registry.links(),
        };
        source.choices(&ctx, &spec.id).await
    }

    /// Adds a mod to a profile. It's resolved straight away so mistakes show
    /// up now rather than at deploy time.
    pub async fn add_mod(
        &self,
        profile: &ProfileRef,
        spec: ModSpec,
        name: Option<String>,
        enabled: bool,
    ) -> Result<ProfileMod> {
        // Everything that waits (looking the mod up) comes before the
        // profile is read to change: another change made meanwhile (adding
        // another mod, say) would otherwise be saved over.
        let loaded = self.load_profile(profile)?;
        let mut resolved = self.resolve(&loaded, &spec).await?;
        let mut spec = spec;
        if spec.source == LOCAL
            && let Some((found, from_source)) = self.identify_local(&loaded, &resolved).await
        {
            spec = found;
            resolved = from_source;
        }
        let id = if spec.source == LOCAL {
            self.add_local(&resolved)?
        } else {
            resolved.id.clone()
        };
        let version = match spec.version {
            Some(version) => Some(
                self.version_number(&loaded.game, &spec.source, &id, &version)
                    .await
                    .unwrap_or(version),
            ),
            None => None,
        };
        let mut loaded = self.load_profile(profile)?;
        if loaded
            .mods
            .iter()
            .any(|m| m.source == spec.source && m.id == id)
        {
            return Err(Error::invalid(tr!(
                "mod-already-there",
                profile = loaded.label()
            )));
        }
        let taken = |name: &str| loaded.mods.iter().any(|m| m.name == name);
        let name = match name {
            Some(name) => name,
            // another of the same mod's files, say, which goes by the file
            None if taken(&resolved.name) => match file_named(&resolved) {
                Some(other) if !taken(&other) => other,
                _ => resolved.name,
            },
            None => resolved.name,
        };
        if taken(&name) {
            return Err(Error::invalid(tr!(
                "mod-name-taken",
                profile = loaded.label(),
                name = name.to_string()
            )));
        }
        let added = ProfileMod {
            name,
            source: spec.source,
            id,
            version,
            enabled,
            priority: 0,
            game_versions: None,
            kind: None,
            ext: Default::default(),
            replaces: Vec::new(),
            seen: None,
            ignore_updates: false,
            channel: None,
            ignores: Vec::new(),
            edits: Default::default(),
            folder: None,
        };
        loaded.mods.push(added.clone());
        self.save_profile(profile, &loaded)?;
        Ok(added)
    }

    /// The mod one of the game's sources has as the very file a local mod,
    /// `resolved`, is (see [`Source::identify`]), with what resolving it
    /// gives. Anything going wrong (being offline, say) leaves it a local
    /// mod, as does the source resolving it to some other file.
    async fn identify_local(
        &self,
        loaded: &Profile,
        resolved: &crate::source::ResolvedMod,
    ) -> Option<(ModSpec, crate::source::ResolvedMod)> {
        let ArtifactLocation::Path { path } = &resolved.artifact else {
            return None;
        };
        if !path.is_file() {
            return None;
        }
        let ids: Vec<String> = {
            let registry = self.registry();
            let game = &registry.game(&loaded.game).ok()?.value;
            game.sources
                .keys()
                .filter(|id| *id != LOCAL && *id != "url" && self.sources.contains_key(*id))
                .cloned()
                .collect()
        };
        for id in ids {
            let found = {
                let registry = self.registry();
                let game = &registry.game(&loaded.game).ok()?.value;
                let settings = self.settings();
                let ctx = SourceContext {
                    game,
                    config: game.sources.get(&id),
                    settings: settings.source(&id),
                    env: None,
                    links: registry.links(),
                };
                self.sources[&id].identify(&ctx, path).await
            };
            let Ok(Some(found)) = found else {
                continue;
            };
            if let Ok(from_source) = self.resolve(loaded, &found.spec).await
                && from_source.artifact == found.artifact
            {
                return Some((found.spec, from_source));
            }
        }
        None
    }

    /// The number `version` of a mod goes by, if the source says it's
    /// spelled another way (see [`Source::version_number`]). A source that
    /// can't be asked leaves it as it is.
    async fn version_number(
        &self,
        game: &str,
        source: &str,
        id: &str,
        version: &str,
    ) -> Option<String> {
        let registry = self.registry();
        let def = &registry.game(game).ok()?.value;
        let settings = self.settings();
        let ctx = SourceContext {
            game: def,
            config: def.sources.get(source),
            settings: settings.source(source),
            env: None,
            links: registry.links(),
        };
        self.source(source)
            .ok()?
            .version_number(&ctx, id, version)
            .await
            .ok()
            .flatten()
    }

    pub fn remove_mod(&self, profile: &ProfileRef, name: &str) -> Result<()> {
        self.remove_mods(profile, &[name.to_owned()])
    }

    /// Takes all of `names` out of the profile in one change, or none of
    /// them if one isn't in it.
    pub fn remove_mods(&self, profile: &ProfileRef, names: &[String]) -> Result<()> {
        let mut loaded = self.load_profile(profile)?;
        if let Some(missing) = names.iter().find(|n| loaded.find(n).is_none()) {
            return Err(no_such_mod(&loaded.label(), missing));
        }
        loaded.mods.retain(|m| !names.contains(&m.name));
        self.save_profile(profile, &loaded)
    }

    pub fn set_enabled(&self, profile: &ProfileRef, name: &str, enabled: bool) -> Result<()> {
        self.set_mods_enabled(profile, &[name.to_owned()], enabled)
    }

    /// Turns all of `names` on or off in one change, or none of them if
    /// one isn't in the profile.
    pub fn set_mods_enabled(
        &self,
        profile: &ProfileRef,
        names: &[String],
        enabled: bool,
    ) -> Result<()> {
        let mut loaded = self.load_profile(profile)?;
        let label = loaded.label();
        for name in names {
            loaded
                .find_mut(name)
                .ok_or_else(|| no_such_mod(&label, name))?
                .enabled = enabled;
        }
        self.save_profile(profile, &loaded)
    }

    /// Sets whether mod `name` ignores its soft dependency `ident` (see
    /// [`ProfileMod::ignores`]), so it isn't pointed out as missing.
    pub fn set_ignored(
        &self,
        profile: &ProfileRef,
        name: &str,
        ident: &str,
        ignored: bool,
    ) -> Result<()> {
        let mut loaded = self.load_profile(profile)?;
        let label = loaded.label();
        let m = loaded
            .find_mut(name)
            .ok_or_else(|| no_such_mod(&label, name))?;
        m.ignores.retain(|i| i != ident);
        if ignored {
            m.ignores.push(ident.to_owned());
        }
        self.save_profile(profile, &loaded)
    }

    /// Sets which dependencies mod `name` stands in for (see
    /// [`ProfileMod::replaces`]), each as `source:id` or the name of a
    /// locked dependency. Lock afterwards for it to take effect.
    pub fn set_replaces(
        &self,
        profile: &ProfileRef,
        name: &str,
        replaces: &[String],
    ) -> Result<()> {
        let mut loaded = self.load_profile(profile)?;
        let label = loaded.label();
        let lock = self.load_lock(profile)?;
        let index = loaded
            .mods
            .iter()
            .position(|m| m.name == name)
            .ok_or_else(|| no_such_mod(&label, name))?;
        let own = mod_key(&loaded.mods[index].source, &loaded.mods[index].id);
        let mut keys: Vec<String> = Vec::new();
        for wanted in replaces {
            let locked = lock
                .iter()
                .flat_map(|l| &l.mods)
                .find(|m| m.name == *wanted || m.has_key(wanted));
            let key = match locked {
                Some(m) => m.key(),
                None if wanted.contains(':') => wanted.clone(),
                None => {
                    return Err(Error::invalid(tr!(
                        "replace-no-dependency",
                        name = wanted.to_string()
                    )));
                }
            };
            if key == own {
                return Err(Error::invalid(tr!(
                    "replace-itself",
                    name = name.to_string()
                )));
            }
            if let Some(m) = loaded
                .mods
                .iter()
                .find(|m| mod_key(&m.source, &m.id) == key)
            {
                return Err(Error::invalid(tr!(
                    "replace-in-profile",
                    name = m.name.as_str(),
                    profile = label.to_string()
                )));
            }
            if let Some(m) = loaded
                .mods
                .iter()
                .find(|m| m.name != name && m.replaces.contains(&key))
            {
                return Err(Error::invalid(tr!(
                    "replace-already",
                    name = m.name.as_str(),
                    key = key.to_string()
                )));
            }
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
        loaded.mods[index].replaces = keys;
        self.save_profile(profile, &loaded)
    }

    /// Sets which tags hide a mod from the main list; see
    /// [`Profile::hidden_tags`]. Blank and repeated tags are dropped.
    pub fn set_hidden_tags(&self, profile: &ProfileRef, tags: &[String]) -> Result<()> {
        let mut loaded = self.load_profile(profile)?;
        loaded.hidden_tags = tidy_tags(tags, &[]);
        self.save_profile(profile, &loaded)
    }

    /// Sets which tags keep a mod in the main list and which hide it; see
    /// [`Profile::shown_tags`] and [`Profile::hidden_tags`]. Blank and
    /// repeated tags are dropped, and a tag in both is only hidden.
    pub fn set_tag_filter(
        &self,
        profile: &ProfileRef,
        shown: &[String],
        hidden: &[String],
    ) -> Result<()> {
        let mut loaded = self.load_profile(profile)?;
        loaded.hidden_tags = tidy_tags(hidden, &[]);
        loaded.shown_tags = tidy_tags(shown, &loaded.hidden_tags);
        self.save_profile(profile, &loaded)
    }

    /// Pins a mod to `version`, or with `None` lets it follow the newest
    /// version again. Takes effect the next time the profile's locked.
    ///
    /// Whoever pins a mod can see which versions are out, so the newest
    /// one known counts as [`ProfileMod::seen`]: only a version newer than
    /// it is pointed out as an update.
    pub fn set_version(
        &self,
        profile: &ProfileRef,
        name: &str,
        version: Option<String>,
    ) -> Result<()> {
        let mut loaded = self.load_profile(profile)?;
        let label = loaded.label();
        // a game the registry no longer has just has no versions known
        let lookup = self.lookup(&loaded).ok();
        let channel = loaded
            .find(name)
            .map_or(loaded.channel, |m| loaded.channel_of(m));
        let m = loaded
            .find_mut(name)
            .ok_or_else(|| no_such_mod(&label, name))?;
        if version.is_some() && !self.source(&m.source)?.lists_versions() {
            return Err(Error::invalid(tr!(
                "no-versions-to-pick",
                name = name.to_string(),
                source = m.source.to_string()
            )));
        }
        m.seen = version.as_ref().and_then(|version| {
            let known = self.known_versions(lookup.as_ref()?, &m.source, &m.id)?;
            known
                .versions
                .pick(channel)
                .filter(|latest| latest != version)
                .map(str::to_owned)
        });
        if version.is_none() {
            m.ignore_updates = false;
        }
        m.version = version;
        self.save_profile(profile, &loaded)
    }

    /// Stops pointing out `version` as an update to mod `name` (see
    /// [`ProfileMod::seen`]); a version newer than it still is.
    pub fn dismiss_update(&self, profile: &ProfileRef, name: &str, version: &str) -> Result<()> {
        let mut loaded = self.load_profile(profile)?;
        let label = loaded.label();
        let m = loaded
            .find_mut(name)
            .ok_or_else(|| no_such_mod(&label, name))?;
        m.seen = Some(version.to_owned());
        self.save_profile(profile, &loaded)
    }

    /// Sets whether pinned mod `name` has its updates pointed out at all
    /// (see [`ProfileMod::ignore_updates`]). Its versions can still be
    /// picked from as ever.
    pub fn set_ignore_updates(&self, profile: &ProfileRef, name: &str, ignore: bool) -> Result<()> {
        let mut loaded = self.load_profile(profile)?;
        let label = loaded.label();
        let m = loaded
            .find_mut(name)
            .ok_or_else(|| no_such_mod(&label, name))?;
        if ignore && m.version.is_none() {
            return Err(Error::invalid(tr!("not-pinned", name = name.to_string())));
        }
        m.ignore_updates = ignore;
        self.save_profile(profile, &loaded)
    }

    /// Sets the least stable versions the profile's mods move to on their
    /// own (see [`crate::versions`]). Mods already locked stay where they
    /// are; the channel decides what counts as an update to them, and what
    /// they get the next time they're updated or added.
    pub fn set_profile_channel(&self, profile: &ProfileRef, channel: Channel) -> Result<()> {
        let mut loaded = self.load_profile(profile)?;
        loaded.channel = channel;
        self.save_profile(profile, &loaded)
    }

    /// Like [`Patchwork::set_profile_channel`], for mod `name` alone; with
    /// `None` it goes back to following the profile's.
    pub fn set_mod_channel(
        &self,
        profile: &ProfileRef,
        name: &str,
        channel: Option<Channel>,
    ) -> Result<()> {
        let mut loaded = self.load_profile(profile)?;
        let label = loaded.label();
        let m = loaded
            .find_mut(name)
            .ok_or_else(|| no_such_mod(&label, name))?;
        m.channel = channel;
        self.save_profile(profile, &loaded)
    }

    /// Says which versions of the game a mod works with, overriding what its
    /// source says, or with `None` goes back to what the source says.
    pub fn set_game_versions(
        &self,
        profile: &ProfileRef,
        name: &str,
        versions: Option<GameVersions>,
    ) -> Result<()> {
        let mut loaded = self.load_profile(profile)?;
        let label = loaded.label();
        let m = loaded
            .find_mut(name)
            .ok_or_else(|| no_such_mod(&label, name))?;
        m.game_versions = versions;
        self.save_profile(profile, &loaded)
    }

    /// Says what sort of thing mod `name` is (one of the game's
    /// [`GameDef::kinds`]), in place of what its source says, or with `None`
    /// goes back to what the source says. Its files go where the game's
    /// deployer puts that kind the next time the profile's deployed.
    pub fn set_mod_kind(
        &self,
        profile: &ProfileRef,
        name: &str,
        kind: Option<String>,
    ) -> Result<()> {
        let mut loaded = self.load_profile(profile)?;
        let label = loaded.label();
        if let Some(kind) = &kind {
            let registry = self.registry();
            let game = &registry.game(&loaded.game)?.value;
            if !game.kinds.contains_key(kind) {
                let known: Vec<&str> = game.kinds.keys().map(String::as_str).collect();
                return Err(Error::invalid(tr!(
                    "game-no-kind",
                    game = game.name.as_str(),
                    kind = kind.to_string(),
                    count = known.len(),
                    has = and_list(&known)
                )));
            }
        }
        let m = loaded
            .find_mut(name)
            .ok_or_else(|| no_such_mod(&label, name))?;
        m.kind = kind;
        self.save_profile(profile, &loaded)
    }

    /// Picks `value` for one of the game's `[env]` axes, or with `None`
    /// goes back to the game's default. Every mod is resolved again the
    /// next time the profile's locked, to suit it.
    ///
    /// Picks that depend on `axis` (see [`crate::game::EnvAxis::depends`])
    /// go back to their defaults if this changes what it's picked as.
    pub fn set_env(&self, profile: &ProfileRef, axis: &str, value: Option<&str>) -> Result<()> {
        let mut loaded = self.load_profile(profile)?;
        let registry = self.registry();
        let defs = &registry.game(&loaded.game)?.value.env;
        set_pick(defs, &mut loaded.env, axis, value)?;
        self.save_profile(profile, &loaded)
    }

    /// Moves a mod within the profile's load order, returning its new
    /// (zero-based) position.
    pub fn move_mod(&self, profile: &ProfileRef, name: &str, to: &Position) -> Result<usize> {
        let mut loaded = self.load_profile(profile)?;
        let label = loaded.label();
        let index = order::move_mod(&mut loaded.mods, &label, name, to)?;
        self.save_profile(profile, &loaded)?;
        Ok(index)
    }

    /// Gives a mod a new priority (see [`ProfileMod::priority`]). It stays
    /// where it is in the profile; only the load order changes.
    pub fn set_priority(&self, profile: &ProfileRef, name: &str, priority: i32) -> Result<()> {
        let mut loaded = self.load_profile(profile)?;
        let label = loaded.label();
        loaded
            .find_mut(name)
            .ok_or_else(|| no_such_mod(&label, name))?
            .priority = priority;
        self.save_profile(profile, &loaded)
    }

    /// Puts the profile's mods in the order of `names`, which has to name
    /// each of them exactly once. This is how a frontend saves a list the
    /// user has rearranged by hand.
    pub fn reorder_mods(&self, profile: &ProfileRef, names: &[String]) -> Result<()> {
        let mut loaded = self.load_profile(profile)?;
        let mut by_name: HashMap<String, ProfileMod> =
            loaded.mods.drain(..).map(|m| (m.name.clone(), m)).collect();
        for name in names {
            let m = by_name.remove(name).ok_or_else(|| {
                Error::invalid(tr!(
                    "order-unknown",
                    name = name.to_string(),
                    profile = loaded.label()
                ))
            })?;
            loaded.mods.push(m);
        }
        if let Some(name) = by_name.keys().next() {
            return Err(Error::invalid(tr!(
                "order-leaves-out",
                name = name.to_string(),
                profile = loaded.label()
            )));
        }
        self.save_profile(profile, &loaded)
    }

    /// The profile's mods sorted by `keys` (see [`order::sort_mods`]),
    /// without saving anything; pass the result's names to
    /// [`Patchwork::reorder_mods`] to keep it.
    ///
    /// Sorting by tags uses each mod's [`Patchwork::known_summary`], fetching
    /// the ones that haven't been; a mod whose summary can't be fetched is
    /// warned about and treated as untagged. Sorting by dependencies locks
    /// the profile first.
    pub async fn sorted_mods(
        &self,
        profile: &ProfileRef,
        keys: &[SortKey],
        tag_order: &[String],
    ) -> Result<Vec<ProfileMod>> {
        let mut loaded = self.load_profile(profile)?;
        let mut facts: HashMap<String, ModFacts> = if SortKey::needs_dependencies(keys) {
            order::dependency_facts(&self.lock(profile, false).await?)
        } else {
            HashMap::new()
        };
        if SortKey::needs_summaries(keys) {
            for m in &loaded.mods {
                let summary = match self.known_summary(&loaded.game, &m.source, &m.id) {
                    Some(known) => known.summary,
                    None => match self.summary(&loaded.game, &m.source, &m.id).await {
                        Ok(summary) => summary,
                        Err(e) => {
                            self.reporter.report(Event::Warning(format!(
                                "couldn't get `{}`'s details: {e}",
                                m.name
                            )));
                            None
                        }
                    },
                };
                let summary = m.edits.apply(m, summary);
                let facts = facts.entry(mod_key(&m.source, &m.id)).or_default();
                if let Some(summary) = summary {
                    facts.tags = summary.categories.into_iter().map(|c| c.name).collect();
                    facts.updated = summary.updated;
                }
            }
        }
        order::sort_mods(&mut loaded.mods, keys, tag_order, &facts);
        // as saving would leave them: each folder where its first mod sorts
        loaded.group_folders();
        Ok(loaded.mods)
    }

    /// The fields the profile's mods can usefully be sorted by, in
    /// [`SortField::ALL`]'s order: name always, source if they come from more
    /// than one, and the rest if any mod's source gives them (see
    /// [`Source::list_sorts`]), or for tags, if the user gave any mod some.
    /// Nothing is fetched.
    pub fn list_sorts(&self, profile: &ProfileRef) -> Result<Vec<SortField>> {
        let loaded = self.load_profile(profile)?;
        let mut offered: HashSet<SortField> = HashSet::from([SortField::Name]);
        let sources: HashSet<&str> = loaded.mods.iter().map(|m| &*m.source).collect();
        if sources.len() > 1 {
            offered.insert(SortField::Source);
        }
        for source in sources {
            // a source this patchwork doesn't have gives nothing to sort by
            if let Ok(source) = self.source(source) {
                offered.extend(source.list_sorts());
            }
        }
        let tags = crate::edits::mod_field("tags").expect("mods have tags");
        if loaded.mods.iter().any(|m| m.edits.get(tags).is_some()) {
            offered.insert(SortField::Tags);
        }
        Ok(SortField::ALL
            .into_iter()
            .filter(|f| offered.contains(f))
            .collect())
    }

    /// The profile's mods matching `query` (see [`matching::rank`]), best
    /// first, each with its place in the load order. Nothing is fetched:
    /// mods are found by their [`Patchwork::mod_summary`] if they have
    /// one, and otherwise just by name.
    pub fn find_mods(&self, profile: &ProfileRef, query: &str) -> Result<Vec<(usize, ProfileMod)>> {
        let loaded = self.load_profile(profile)?;
        let summaries: Vec<Option<ModSummary>> = loaded
            .mods
            .iter()
            .map(|m| self.mod_summary(&loaded.game, m))
            .collect();
        let texts: Vec<ModText> = loaded
            .mods
            .iter()
            .zip(&summaries)
            .map(|(m, s)| ModText::of(m, s.as_ref()))
            .collect();
        let found = matching::rank(&texts, query);
        let mut mods: Vec<Option<ProfileMod>> = loaded.mods.into_iter().map(Some).collect();
        Ok(found
            .into_iter()
            .map(|i| (i, mods[i].take().expect("rank gives each mod once")))
            .collect())
    }

    /// Whether `source`'s mods have versions that can be listed and picked.
    pub fn lists_versions(&self, source: &str) -> Result<bool> {
        Ok(self.source(source)?.lists_versions())
    }

    /// Every version of a mod that can be pinned, fetched from its source.
    /// The list is remembered for [`Patchwork::known_versions`].
    pub async fn versions(&self, lookup: &Lookup, source: &str, id: &str) -> Result<Versions> {
        self.versions_since(lookup, source, id, Timestamp::now())
            .await
    }

    /// Like [`Patchwork::versions`], but versions fetched at or after
    /// `since` are used as they are. A fetch for the same mod that's already
    /// underway is waited on instead of being made again.
    pub async fn versions_since(
        &self,
        lookup: &Lookup,
        source: &str,
        id: &str,
        since: Timestamp,
    ) -> Result<Versions> {
        let key = (lookup.cache_key(), source.to_owned(), id.to_owned());
        let lock = self
            .fetching_versions
            .lock()
            .unwrap()
            .entry(key.clone())
            .or_default()
            .clone();
        let result = {
            let _fetching = lock.lock().await;
            match self.known_versions(lookup, source, id) {
                Some(known) if known.fetched >= since => Ok(known.versions),
                _ => self.fetch_versions(lookup, source, id).await,
            }
        };
        // the last one done with the lock takes it out of the map
        let mut fetching = self.fetching_versions.lock().unwrap();
        if Arc::strong_count(&lock) == 2 {
            fetching.remove(&key);
        }
        result
    }

    async fn fetch_versions(&self, lookup: &Lookup, source: &str, id: &str) -> Result<Versions> {
        let registry = self.registry();
        let def = &registry.game(&lookup.game)?.value;
        let settings = self.settings();
        let env = lookup.source_env();
        let ctx = SourceContext {
            game: def,
            config: def.sources.get(source),
            settings: settings.source(source),
            env: env.as_ref(),
            links: registry.links(),
        };
        let versions = self.source(source)?.versions(&ctx, id).await?;
        let known = KnownVersions {
            id: id.to_owned(),
            fetched: Timestamp::now(),
            versions,
        };
        fsutil::write_json(&self.known_versions_file(lookup, source, id), &known)?;
        Ok(known.versions)
    }

    /// The versions [`Patchwork::versions`] last fetched for a mod, without
    /// going to the network. `None` if they never have been (or the cache
    /// was cleared).
    pub fn known_versions(&self, lookup: &Lookup, source: &str, id: &str) -> Option<KnownVersions> {
        // it's only a cache, so a file that can't be read is as good as none
        fsutil::read_json::<KnownVersions>(&self.known_versions_file(lookup, source, id))
            .ok()
            .flatten()
            .filter(|k| k.id == id)
    }

    /// The version profile mod `m` could move to on `channel` (its
    /// [`Profile::channel_of`]; see [`Versions::newer`]), going by its
    /// versions as last fetched, from the one it's pinned to or else the
    /// one `lock` has it at. `None` if it's at the latest, has never been locked, or its
    /// versions have never been fetched, or if the latest is the one the
    /// user has already seen or ignored (see [`ProfileMod::seen`]), or it's
    /// pinned and they've asked not to hear about its updates at all
    /// ([`ProfileMod::ignore_updates`]).
    ///
    /// Every check for updates goes by this or [`Versions::newer`] (the
    /// GUI's update notes, its Update button and update preview, the
    /// daemon), and locking by [`Versions::pick`], so they can't disagree.
    pub fn known_update(
        &self,
        lookup: &Lookup,
        channel: Channel,
        m: &ProfileMod,
        lock: Option<&Lockfile>,
    ) -> Option<String> {
        let current = m.version.as_deref().or_else(|| {
            let key = mod_key(&m.source, &m.id);
            lock?
                .mods
                .iter()
                .find(|l| l.has_key(&key))?
                .version
                .as_deref()
        });
        if m.version.is_some() && m.ignore_updates {
            return None;
        }
        let known = self.known_versions(lookup, &m.source, &m.id)?;
        known
            .versions
            .newer(channel, current)
            .filter(|newest| m.seen.as_deref() != Some(newest))
            .map(str::to_owned)
    }

    fn known_versions_file(&self, lookup: &Lookup, source: &str, id: &str) -> PathBuf {
        cache_file(
            &self.paths.known_versions(),
            &lookup.cache_key(),
            source,
            id,
        )
    }

    /// What a search would show for a mod, fetched from its source. It's
    /// remembered for [`Patchwork::known_summary`].
    pub async fn summary(&self, game: &str, source: &str, id: &str) -> Result<Option<ModSummary>> {
        let registry = self.registry();
        let def = &registry.game(game)?.value;
        let settings = self.settings();
        let ctx = SourceContext {
            game: def,
            config: def.sources.get(source),
            settings: settings.source(source),
            env: None,
            links: registry.links(),
        };
        let summary = self.source(source)?.summary(&ctx, id).await?;
        let known = KnownSummary {
            id: id.to_owned(),
            fetched: Timestamp::now(),
            summary,
        };
        fsutil::write_json(&self.known_summary_file(game, source, id), &known)?;
        Ok(known.summary)
    }

    /// The summary [`Patchwork::summary`] last fetched for a mod, without
    /// going to the network. `None` if it never has been (or the cache was
    /// cleared).
    pub fn known_summary(&self, game: &str, source: &str, id: &str) -> Option<KnownSummary> {
        fsutil::read_json::<KnownSummary>(&self.known_summary_file(game, source, id))
            .ok()
            .flatten()
            .filter(|k| k.id == id)
    }

    /// What to show for one of a profile's mods: its
    /// [`Patchwork::known_summary`] with the user's [`ProfileMod::edits`]
    /// on top. `None` if there's nothing to show beyond its name.
    pub fn mod_summary(&self, game: &str, m: &ProfileMod) -> Option<ModSummary> {
        let known = self
            .known_summary(game, &m.source, &m.id)
            .and_then(|k| k.summary);
        m.edits.apply(m, known)
    }

    /// Each of [`crate::edits::MOD_FIELDS`] for mod `name`, with what its source
    /// says and what the user's changed it to, for an editor.
    pub fn mod_fields(&self, profile: &ProfileRef, name: &str) -> Result<Vec<FieldInfo>> {
        let loaded = self.load_profile(profile)?;
        let label = loaded.label();
        let m = loaded
            .mods
            .iter()
            .find(|m| m.name == name)
            .ok_or_else(|| no_such_mod(&label, name))?;
        let known = self
            .known_summary(&loaded.game, &m.source, &m.id)
            .and_then(|k| k.summary);
        Ok(m.edits.fields(m, known.as_ref()))
    }

    /// Changes fields of mod `name` (see [`crate::edits::MOD_FIELDS`]) by id; a
    /// field given `None` goes back to what the mod's source says. Fields
    /// not given are left as they are. Nothing is saved if any of them
    /// can't be changed like that.
    pub fn set_mod_edits(
        &self,
        profile: &ProfileRef,
        name: &str,
        changes: BTreeMap<String, Option<FieldValue>>,
    ) -> Result<()> {
        let mut loaded = self.load_profile(profile)?;
        let label = loaded.label();
        let m = loaded
            .find_mut(name)
            .ok_or_else(|| no_such_mod(&label, name))?;
        for (id, value) in changes {
            m.edits.set(&id, value)?;
        }
        self.save_profile(profile, &loaded)
    }

    fn known_summary_file(&self, game: &str, source: &str, id: &str) -> PathBuf {
        cache_file(&self.paths.known_summaries(), game, source, id)
    }

    /// A mod's changelog as of `version` (the newest if `None`), newest entry
    /// first, fetched from its source. Empty if the source has none.
    pub async fn changelog(
        &self,
        lookup: &Lookup,
        source: &str,
        id: &str,
        version: Option<&str>,
    ) -> Result<Vec<ChangelogEntry>> {
        let registry = self.registry();
        let def = &registry.game(&lookup.game)?.value;
        let settings = self.settings();
        let env = lookup.source_env();
        let ctx = SourceContext {
            game: def,
            config: def.sources.get(source),
            settings: settings.source(source),
            env: env.as_ref(),
            links: registry.links(),
        };
        self.source(source)?.changelog(&ctx, id, version).await
    }

    /// What moving a mod from `from` to `to` brings in: its changelog as of
    /// `to`, cut down to the versions in between (see
    /// [`changelog::between`]).
    pub async fn changes(
        &self,
        lookup: &Lookup,
        source: &str,
        id: &str,
        from: Option<&str>,
        to: Option<&str>,
    ) -> Result<Vec<ChangelogEntry>> {
        let entries = self.changelog(lookup, source, id, to).await?;
        let compare = |a: &str, b: &str| self.source(source).ok()?.compare_versions(a, b);
        Ok(changelog::between(&entries, from, to, compare))
    }

    /// A link to a mod's page on its source, if it has one.
    pub fn mod_url(&self, game: &str, source: &str, id: &str) -> Option<String> {
        let registry = self.registry();
        let def = &registry.game(game).ok()?.value;
        let settings = self.settings();
        let ctx = SourceContext {
            game: def,
            config: def.sources.get(source),
            settings: settings.source(source),
            env: None,
            links: registry.links(),
        };
        self.source(source).ok()?.mod_url(&ctx, id, None)
    }

    fn deployer(&self, kind: &str) -> Result<&dyn Deployer> {
        self.deployers
            .get(kind)
            .map(|d| d.as_ref())
            .ok_or_else(|| Error::UnknownDeployer(kind.to_owned()))
    }

    fn source(&self, id: &str) -> Result<&dyn Source> {
        self.sources
            .get(id)
            .map(|s| s.as_ref())
            .ok_or_else(|| Error::UnknownSource(id.to_owned()))
    }

    /// Resolves a mod with its source. Local mods are resolved from where
    /// they were added from, but keep their own ids.
    async fn resolve(
        &self,
        loaded: &Profile,
        spec: &ModSpec,
    ) -> Result<crate::source::ResolvedMod> {
        let source = self.source(&spec.source)?;
        let origin = match spec.source == LOCAL && local::is_local_id(&spec.id) {
            true => Some(
                self.local_origin(&spec.id)?
                    .ok_or_else(|| local::not_here(&spec.id))?,
            ),
            false => None,
        };
        let env = self.env_of(loaded)?;
        let registry = self.registry();
        let game = &registry.game(&loaded.game)?.value;
        let settings = self.settings();
        let ctx = SourceContext {
            game,
            config: game.sources.get(&spec.source),
            settings: settings.source(&spec.source),
            env: env.as_ref(),
            links: registry.links(),
        };
        let mut resolved = match origin {
            Some(path) => {
                let path = path.to_string_lossy();
                let mut resolved = source.resolve(&ctx, &path, spec.version.as_deref()).await?;
                resolved.id = spec.id.clone();
                resolved
            }
            None => {
                source
                    .resolve(&ctx, &spec.id, spec.version.as_deref())
                    .await?
            }
        };
        self.key_soft_links(&loaded.game, &mut resolved.soft_dependencies);
        Provided::of(&registry, game)?
            .drop_provided(&mut resolved.dependencies, &mut resolved.soft_dependencies);
        Ok(resolved)
    }

    /// [`Lockfile::soft_dependencies`], with what the mod's source says
    /// about each ([`SoftDependency::note`]) worded in the language in use
    /// as its `notes`, unless its author's said something.
    pub fn soft_dependencies(
        &self,
        lock: &Lockfile,
        profile: &Profile,
        key: &str,
        provided: &Provided,
    ) -> Vec<SoftDependencyInfo> {
        let mut soft = lock.soft_dependencies(profile, key, provided);
        let catalog = lock
            .mods
            .iter()
            .find(|m| m.has_key(key))
            .and_then(|m| self.sources.get(&m.source))
            .and_then(|s| s.messages());
        for d in &mut soft {
            let dep = &mut d.dependency;
            if let (None, Some(note), Some(catalog)) = (&dep.notes, &dep.note, catalog) {
                dep.notes = Some(note.word(catalog));
            }
        }
        soft
    }

    /// What `game` doesn't need installed (see [`Provided`]).
    pub fn provided(&self, game: &str) -> Result<Provided> {
        let registry = self.registry();
        Provided::of(&registry, &registry.game(game)?.value)
    }

    // Searching

    /// The sources that can search for `game`'s mods: ones that support
    /// searching, that the game's definition sets up and that are
    /// [ready](Source::ready).
    pub fn search_sources(&self, game: &str) -> Result<Vec<&str>> {
        self.search_sources_ready(game, true)
    }

    /// The sources that could search for `game`'s mods but aren't
    /// [ready](Source::ready), as they need setting up first (an API key,
    /// say).
    pub fn unready_search_sources(&self, game: &str) -> Result<Vec<&str>> {
        self.search_sources_ready(game, false)
    }

    fn search_sources_ready(&self, game: &str, ready: bool) -> Result<Vec<&str>> {
        let registry = self.registry();
        let game = &registry.game(game)?.value;
        let settings = self.settings();
        Ok(self
            .sources
            .iter()
            .filter(|(id, source)| {
                !source.search_sorts().is_empty()
                    && game.sources.contains_key(id.as_str())
                    && source.ready(settings.source(id)) == ready
            })
            .map(|(id, _)| id.as_str())
            .collect())
    }

    /// Whether `source`'s mods' pictures are wide (see [`Source::wide_images`]).
    pub fn wide_images(&self, source: &str) -> Result<bool> {
        Ok(self.source(source)?.wide_images())
    }

    /// The orders `source` can sort search results in.
    pub fn search_sorts(&self, source: &str) -> Result<Vec<SearchSort>> {
        Ok(self.source(source)?.search_sorts())
    }

    pub async fn search_categories(&self, game: &str, source: &str) -> Result<Vec<Category>> {
        let key = (source.to_owned(), game.to_owned());
        if let Some(known) = self.categories.lock().unwrap().get(&key) {
            return Ok(known.clone());
        }
        let source = self.searchable(source)?;
        let registry = self.registry();
        let game = &registry.game(game)?.value;
        let settings = self.settings();
        let ctx = SourceContext {
            game,
            config: game.sources.get(source.id()),
            settings: settings.source(source.id()),
            env: None,
            links: registry.links(),
        };
        let known = source.search_categories(&ctx).await?;
        self.categories.lock().unwrap().insert(key, known.clone());
        Ok(known)
    }

    /// Searches `source` for `game`'s mods. Leave `query.text` empty for the
    /// source's home screen. Categories, included or excluded, can be given by
    /// id or by name, and the sort by its id or by what it orders by (see
    /// [`SearchSort::find`]).
    pub async fn search(
        &self,
        game: &str,
        source: &str,
        query: &SearchQuery,
    ) -> Result<SearchPage> {
        self.search_on(game, source, query, None).await
    }

    /// [`Patchwork::search`] for mods that run on `env`, for sources that
    /// can tell (Modrinth narrows it to the game version and mod loader).
    pub async fn search_on(
        &self,
        game: &str,
        source: &str,
        query: &SearchQuery,
        env: Option<&GameEnv>,
    ) -> Result<SearchPage> {
        let source = self.searchable(source)?;
        let sorts = source.search_sorts();
        let sort = match &query.sort {
            None => None,
            Some(wanted) => match SearchSort::find(&sorts, wanted) {
                Some(sort) => Some(sort.id.to_string()),
                None => {
                    let ids: Vec<_> = sorts.iter().map(|s| &*s.id).collect();
                    return Err(Error::invalid(tr!(
                        "source-no-sort",
                        source = source.id(),
                        sort = wanted.to_string(),
                        ids = or_list(&ids)
                    )));
                }
            },
        };
        let query = &SearchQuery {
            sort,
            ..query.clone()
        };
        let registry = self.registry();
        let game = &registry.game(game)?.value;
        let settings = self.settings();
        let ctx = SourceContext {
            game,
            config: game.sources.get(source.id()),
            settings: settings.source(source.id()),
            env,
            links: registry.links(),
        };
        if query.categories.is_empty() && query.excluded_categories.is_empty() {
            return source.search(&ctx, query).await;
        }
        let known = self.search_categories(&game.id, source.id()).await?;
        let resolve = |wanted: &Vec<String>| {
            wanted
                .iter()
                .map(|wanted| {
                    known
                        .iter()
                        .find(|c| c.id == *wanted)
                        .or_else(|| known.iter().find(|c| c.name.eq_ignore_ascii_case(wanted)))
                        .map(|c| c.id.clone())
                        .ok_or_else(|| {
                            Error::invalid(tr!(
                                "source-no-category",
                                source = source.id(),
                                category = wanted.to_string(),
                                game = game.id.as_str()
                            ))
                        })
                })
                .collect::<Result<Vec<_>>>()
        };
        let query = SearchQuery {
            categories: resolve(&query.categories)?,
            excluded_categories: resolve(&query.excluded_categories)?,
            ..query.clone()
        };
        source.search(&ctx, &query).await
    }

    /// [`Patchwork::search`] for mods to add to `profile`: only those that
    /// run on what it runs on (its picks, over what's installed), for
    /// sources that can tell. A game that can't be found goes by the
    /// profile's picks alone.
    pub async fn search_for(
        &self,
        profile: &ProfileRef,
        source: &str,
        query: &SearchQuery,
    ) -> Result<SearchPage> {
        let loaded = self.load_profile(profile)?;
        let env = match self.env_of(&loaded) {
            Ok(env) => env,
            Err(_) => {
                let registry = self.registry();
                GameEnv::for_profile(&registry.game(&loaded.game)?.value, None, &loaded)
            }
        };
        self.search_on(&loaded.game, source, query, env.as_ref())
            .await
    }

    fn searchable(&self, id: &str) -> Result<&dyn Source> {
        let source = self.source(id)?;
        if source.search_sorts().is_empty() {
            return Err(Error::Source {
                source_id: id.to_owned(),
                message: tr!("source-no-search"),
            });
        }
        Ok(source)
    }

    // Locking

    pub fn load_lock(&self, profile: &ProfileRef) -> Result<Option<Lockfile>> {
        // with what only its personal layer needs (see `crate::personal`)
        Ok(crate::personal::merge_lock(
            self.load_shared_lock(profile)?,
            self.load_personal_lock(profile)?,
        ))
    }

    /// The profile's lockfile without what only its personal layer needs
    /// (see [`crate::personal`]): what's synced with everyone.
    pub fn load_shared_lock(&self, profile: &ProfileRef) -> Result<Option<Lockfile>> {
        let path = self.lock_file(profile);
        let lock: Option<Lockfile> = fsutil::read_toml(&path)?;
        if let Some(lock) = &lock
            && lock.schema > LOCK_SCHEMA
        {
            return Err(Error::Schema {
                kind: "lockfile",
                path,
                found: lock.schema,
                supported: LOCK_SCHEMA,
            });
        }
        Ok(lock)
    }

    /// Resolves every mod in the profile (enabled or not) and its
    /// dependencies, and makes sure they're all in the store.
    ///
    /// Mods already in the lockfile are kept at their locked version unless
    /// `update` is set, like `cargo update`, or unless a mod now needs a newer
    /// version of them than is locked. Requirements that still aren't met,
    /// because of a pin or because nothing new enough exists, are warnings.
    pub async fn lock(&self, profile: &ProfileRef, update: bool) -> Result<Lockfile> {
        Ok(self.relock(profile, |_| update, false).await?.0)
    }

    /// Like [`Patchwork::lock`] with `update`, but only the mods in `keys`
    /// (as `<source>:<id>`) move to their newest versions; the rest stay
    /// where they're locked unless one of those now needs them newer.
    pub async fn lock_updating(&self, profile: &ProfileRef, keys: &[String]) -> Result<Lockfile> {
        Ok(self
            .relock(profile, |key| keys.iter().any(|k| k == key), false)
            .await?
            .0)
    }

    /// [`Patchwork::lock_updating`] for changes the user asked for: the
    /// mods in `keys` move to their newest versions, along with the ones
    /// still queued, but one whose new file the user has to download from
    /// the browser stays at the version it's locked to and is queued
    /// ([`Patchwork::waiting_updates`]) rather than holding the rest up.
    /// So is a mod pinned to a version that has to be downloaded, so this
    /// is also how to lock after changing what the user wants (and, with no
    /// `keys`, to finish what's queued once its files are here).
    /// [`Patchwork::finish_updates`] does them or fails with what's to
    /// download. Only a mod that isn't locked at all, or whose file isn't
    /// here, still fails with [`Error::NeedsDownload`].
    pub async fn update_mods(&self, profile: &ProfileRef, keys: &[String]) -> Result<Updated> {
        let mut all = self.waiting_updates(profile)?;
        for key in keys {
            if !all.contains(key) {
                all.push(key.clone());
            }
        }
        match self
            .relock(profile, |key| all.iter().any(|k| k == key), true)
            .await
        {
            Ok((lock, held)) => {
                self.set_waiting_updates(profile, held.keys().cloned().collect())?;
                Ok(Updated {
                    lock,
                    waiting: held.into_values().flatten().collect(),
                })
            }
            Err(e @ Error::NeedsDownload(_)) => {
                self.set_waiting_updates(profile, all)?;
                Err(e)
            }
            Err(e) => Err(e),
        }
    }

    /// Does the updates [`Patchwork::update_mods`] queued, failing with
    /// [`Error::NeedsDownload`] while their files aren't all here.
    pub async fn finish_updates(&self, profile: &ProfileRef) -> Result<Lockfile> {
        let waiting = self.waiting_updates(profile)?;
        let lock = self.lock_updating(profile, &waiting).await?;
        self.set_waiting_updates(profile, Vec::new())?;
        Ok(lock)
    }

    /// Stops waiting to update mod `key` (as `<source>:<id>`), which stays
    /// at the version it's locked to. A version it's pinned to is the
    /// caller's to take back.
    pub fn unqueue_update(&self, profile: &ProfileRef, key: &str) -> Result<()> {
        let mut waiting = self.waiting_updates(profile)?;
        waiting.retain(|k| k != key);
        self.set_waiting_updates(profile, waiting)
    }

    fn set_waiting_updates(&self, profile: &ProfileRef, keys: Vec<String>) -> Result<()> {
        let file = self.waiting_updates_file(profile);
        if !keys.is_empty() {
            fsutil::write_json(&file, &WaitingUpdates { keys })
        } else if file.exists() {
            fs::remove_file(&file).at(&file)
        } else {
            Ok(())
        }
    }

    /// The mods (as `<source>:<id>`) whose updates
    /// [`Patchwork::update_mods`] is waiting on downloads for.
    pub fn waiting_updates(&self, profile: &ProfileRef) -> Result<Vec<String>> {
        let waiting: Option<WaitingUpdates> =
            fsutil::read_json(&self.waiting_updates_file(profile))?;
        Ok(waiting.map(|w| w.keys).unwrap_or_default())
    }

    fn waiting_updates_file(&self, profile: &ProfileRef) -> PathBuf {
        self.profile_state_dir(profile).join("waiting-updates.json")
    }

    /// Takes the files the mods in `keys` (as `<source>:<id>`) are
    /// downloaded as now, for mods whose files changed since they were
    /// locked (see [`Error::ArtifactChanged`]). They stay at the same
    /// version; only the hash they're locked to moves. Returns the mods'
    /// names.
    pub async fn accept_changed(
        &self,
        profile: &ProfileRef,
        keys: &[String],
    ) -> Result<Vec<String>> {
        let loaded = self.load_profile(profile)?;
        let Some(mut lock) = self.load_lock(profile)? else {
            return Err(Error::invalid(tr!("not-locked", profile = loaded.label())));
        };
        let mut accepted = Vec::new();
        for key in keys {
            let m = lock
                .mods
                .iter_mut()
                .find(|m| &m.key() == key)
                .ok_or_else(|| {
                    Error::invalid(tr!(
                        "mod-not-locked",
                        key = key.to_string(),
                        profile = loaded.label()
                    ))
                })?;
            m.hash = self
                .fetch(
                    &loaded.game,
                    &m.source,
                    &m.id,
                    &m.name,
                    &m.artifact,
                    m.format,
                    Some(loaded.id),
                    &*self.reporter,
                )
                .await?;
            accepted.push(m.name.clone());
        }
        self.save_lock(profile, &lock)?;
        Ok(accepted)
    }

    /// [`Patchwork::lock`], resolving again the locked mods `update` says
    /// to. With `hold`, mods waiting on a download from the browser stay
    /// as they're locked meanwhile (see [`Patchwork::resolve_mods`]), and
    /// come back with what they wait on.
    async fn relock(
        &self,
        profile: &ProfileRef,
        update: impl Fn(&str) -> bool,
        hold: bool,
    ) -> Result<(Lockfile, Held)> {
        let loaded = self.load_profile(profile)?;
        // fails for a game that isn't defined
        let picks = self
            .registry()
            .game(&loaded.game)?
            .value
            .env
            .picks(&loaded.env);
        let old = self.load_lock(profile)?;
        // Mods were picked to suit what the profile picked, so if that's
        // changed they all have to be picked again.
        let same_env = old.as_ref().is_none_or(|lock| lock.game.env == picks);
        let known: HashMap<String, LockedMod> = old
            .map(|lock| lock.mods.into_iter().map(|m| (m.key(), m)).collect())
            .unwrap_or_default();
        let mut previous: HashMap<String, LockedMod> = known
            .iter()
            .filter(|(key, _)| same_env && !update(key))
            .map(|(key, m)| (key.clone(), m.clone()))
            .collect();

        // The shared mods first, then the personal layer's on top of them,
        // which can't change what the shared ones are locked to (see
        // `crate::personal`).
        let (shared, personal): (Vec<&ProfileMod>, Vec<&ProfileMod>) =
            loaded.mods.iter().partition(|m| !loaded.is_personal(m));
        let game = LockedGame {
            id: loaded.game.clone(),
            env: picks,
        };
        // what was locked for another env doesn't do meanwhile
        let hold = hold && same_env;
        let (mut lock, mut unmet, mut held) = self
            .lock_layer(&loaded, &shared, &[], &game, &mut previous, &known, hold)
            .await?;
        if !personal.is_empty() {
            let fixed = std::mem::take(&mut lock.mods);
            let personal_held;
            (lock, unmet, personal_held) = self
                .lock_layer(
                    &loaded,
                    &personal,
                    &fixed,
                    &game,
                    &mut previous,
                    &known,
                    hold,
                )
                .await?;
            held.extend(personal_held);
            let fixed: HashSet<String> = fixed.iter().map(LockedMod::key).collect();
            let mine: HashSet<&str> = lock
                .mods
                .iter()
                .filter(|m| !fixed.contains(&m.key()))
                .map(|m| m.name.as_str())
                .collect();
            let blocked: Vec<&UnmetRequirement> = unmet
                .iter()
                .filter(|u| mine.contains(u.name.as_str()) && fixed.contains(&u.dependency_key))
                .collect();
            if !blocked.is_empty() {
                return Err(personal_needs_newer(&loaded, &blocked));
            }
        }
        for u in unmet {
            self.reporter.report(Event::Warning(u.to_string()));
        }
        // and ones locked before links were looked at
        let soft = lock.mods.iter_mut().flat_map(|m| &mut m.soft_dependencies);
        self.key_soft_links(&loaded.game, soft);
        // Mods locked for the first time say what they might need, once.
        let provided = self.provided(&loaded.game)?;
        for m in lock.mods.iter().filter(|m| !known.contains_key(&m.key())) {
            let unsure: Vec<String> = lock
                .soft_dependencies(&loaded, &m.key(), &provided)
                .into_iter()
                .filter(|d| d.missing() && d.dependency.need == Need::Unknown)
                .map(|d| d.dependency.label().to_owned())
                .collect();
            if !unsure.is_empty() {
                self.reporter.report(Event::MaybeNeeded {
                    profile: profile.to_string(),
                    name: m.name.clone(),
                    missing: unsure,
                });
            }
        }
        self.save_lock(profile, &lock)?;
        Ok((lock, held))
    }

    /// Locks `roots` (some of `loaded`'s mods) and their dependencies on
    /// top of `fixed`, which stay as they're locked: their dependencies
    /// that `fixed` has aren't locked again. Returns the lockfile with
    /// `fixed` first, and the requirements it doesn't meet.
    #[allow(clippy::too_many_arguments)]
    async fn lock_layer(
        &self,
        loaded: &Profile,
        roots: &[&ProfileMod],
        fixed: &[LockedMod],
        game: &LockedGame,
        previous: &mut HashMap<String, LockedMod>,
        known: &HashMap<String, LockedMod>,
        hold: bool,
    ) -> Result<(Lockfile, Vec<UnmetRequirement>, Held)> {
        let fixed_keys: HashSet<String> = fixed.iter().map(LockedMod::key).collect();
        loop {
            let (mods, resolved, held) = self
                .resolve_mods(loaded, roots, &fixed_keys, previous, known, hold)
                .await?;
            let lock = Lockfile {
                schema: LOCK_SCHEMA,
                game: game.clone(),
                mods: fixed.iter().cloned().chain(mods).collect(),
            };
            let unmet = self.unmet_requirements(loaded, &lock);
            // Unpinned mods kept from the old lockfile might just be stale,
            // so resolve those again. Each pass drops at least one, so this
            // ends.
            let stale: Vec<String> = lock
                .mods
                .iter()
                .filter(|m| {
                    m.requested.is_none()
                        && !fixed_keys.contains(&m.key())
                        && !resolved.contains(&m.key())
                        // it's waiting on its download, not stale
                        && !held.contains_key(&m.key())
                        && unmet.iter().any(|u| u.dependency_key == m.key())
                })
                .map(|m| m.key())
                .collect();
            if stale.is_empty() {
                return Ok((lock, unmet, held));
            }
            for key in stale {
                previous.remove(&key);
            }
        }
    }

    /// Requirements in `lock` that the locked versions don't meet, but for
    /// the ones `profile` accepts (see [`Profile::accepts`]).
    pub fn unmet_requirements(&self, profile: &Profile, lock: &Lockfile) -> Vec<UnmetRequirement> {
        let mut unmet = lock
            .unmet_requirements(|source, a, b| self.source(source).ok()?.compare_versions(a, b));
        unmet.retain(|u| {
            profile
                .accepts
                .get(&u.key)
                .and_then(|a| a.get(&u.dependency_key))
                != Some(&u.req)
        });
        unmet
    }

    /// Accepts (or with `req` `None`, stops accepting) mod `key`'s
    /// requirement `req` of dependency `dependency` (both `source:id`),
    /// so it isn't pointed out while the locked version doesn't meet it.
    /// See [`Profile::accepts`].
    pub fn set_accepted(
        &self,
        profile: &ProfileRef,
        key: &str,
        dependency: &str,
        req: Option<VersionReq>,
    ) -> Result<()> {
        let mut loaded = self.load_profile(profile)?;
        match req {
            Some(req) => {
                loaded
                    .accepts
                    .entry(key.to_owned())
                    .or_default()
                    .insert(dependency.to_owned(), req);
            }
            None => {
                if let Some(accepted) = loaded.accepts.get_mut(key) {
                    accepted.remove(dependency);
                    if accepted.is_empty() {
                        loaded.accepts.remove(key);
                    }
                }
            }
        }
        self.save_profile(profile, &loaded)
    }

    /// Sets whether mod `key` goes without its dependency `dependency` (both
    /// `source:id`), though its source says it needs it. See
    /// [`Profile::without`].
    pub fn set_without(
        &self,
        profile: &ProfileRef,
        key: &str,
        dependency: &str,
        without: bool,
    ) -> Result<()> {
        let mut loaded = self.load_profile(profile)?;
        if without {
            loaded
                .without
                .entry(key.to_owned())
                .or_default()
                .insert(dependency.to_owned());
        } else if let Some(left_out) = loaded.without.get_mut(key) {
            left_out.remove(dependency);
            if left_out.is_empty() {
                loaded.without.remove(key);
            }
        }
        self.save_profile(profile, &loaded)
    }

    /// Adds dependency `dependency` to each mod of `keys` (all `source:id`),
    /// though their sources don't list it, or takes it off them. See
    /// [`Profile::with`].
    pub fn set_with(
        &self,
        profile: &ProfileRef,
        keys: &[String],
        dependency: &str,
        with: bool,
    ) -> Result<()> {
        let mut loaded = self.load_profile(profile)?;
        for key in keys {
            if with {
                loaded
                    .with
                    .entry(key.clone())
                    .or_default()
                    .insert(dependency.to_owned());
                // or it'd be left out all the same
                if let Some(left_out) = loaded.without.get_mut(key) {
                    left_out.remove(dependency);
                    if left_out.is_empty() {
                        loaded.without.remove(key);
                    }
                }
            } else if let Some(added) = loaded.with.get_mut(key) {
                added.remove(dependency);
                if added.is_empty() {
                    loaded.with.remove(key);
                }
            }
        }
        self.save_profile(profile, &loaded)
    }

    /// The locked dependency of `profile` that `name` names, by its locked
    /// name or `source:id`: one that's only there because its mods need
    /// it, not one of the profile's own. `None` if there isn't one.
    pub fn find_dependency(&self, profile: &ProfileRef, name: &str) -> Result<Option<LockedMod>> {
        let loaded = self.load_profile(profile)?;
        let Some(lock) = self.load_lock(profile)? else {
            return Ok(None);
        };
        let own = |m: &LockedMod| {
            loaded
                .mods
                .iter()
                .any(|p| m.has_key(&mod_key(&p.source, &p.id)))
        };
        Ok(lock
            .mods
            .into_iter()
            .filter(|m| !own(m))
            .find(|m| m.name == name || m.has_key(name)))
    }

    /// Turns dependency `key` (`source:id`) off or on. One that's off is
    /// still locked and downloaded, but it isn't deployed, nor is anything
    /// only it needs. See [`Profile::disabled_dependencies`].
    pub fn set_dependency_enabled(
        &self,
        profile: &ProfileRef,
        key: &str,
        enabled: bool,
    ) -> Result<()> {
        self.set_dependencies_enabled(profile, &[key.to_owned()], enabled)
    }

    /// Turns all of `keys` (`source:id`) on or off in one change, or none
    /// of them if one being turned off isn't a dependency of the profile.
    pub fn set_dependencies_enabled(
        &self,
        profile: &ProfileRef,
        keys: &[String],
        enabled: bool,
    ) -> Result<()> {
        let mut loaded = self.load_profile(profile)?;
        let mut changed = false;
        for key in keys {
            if enabled {
                changed |= loaded.disabled_dependencies.remove(key);
            } else {
                if self.find_dependency(profile, key)?.is_none() {
                    return Err(Error::invalid(tr!(
                        "no-such-dependency",
                        profile = loaded.label(),
                        name = key
                    )));
                }
                changed |= loaded.disabled_dependencies.insert(key.to_owned());
            }
        }
        if !changed {
            return Ok(());
        }
        self.save_profile(profile, &loaded)
    }

    /// Pins dependency `key` (`source:id`) to `version`, or with `None` lets
    /// it follow the version its source picks again. Every mod that needs
    /// it gets that version. Takes effect the next time the profile's
    /// locked. See [`Profile::dependency_versions`].
    pub fn set_dependency_version(
        &self,
        profile: &ProfileRef,
        key: &str,
        version: Option<String>,
    ) -> Result<()> {
        let mut loaded = self.load_profile(profile)?;
        match version {
            Some(version) => {
                let Some(dep) = self.find_dependency(profile, key)? else {
                    return Err(Error::invalid(tr!(
                        "no-such-dependency",
                        profile = loaded.label(),
                        name = key
                    )));
                };
                if !self.source(&dep.source)?.lists_versions() {
                    return Err(Error::invalid(tr!(
                        "no-versions-to-pick",
                        name = dep.name,
                        source = dep.source
                    )));
                }
                if loaded.dependency_versions.get(key) == Some(&version) {
                    return Ok(());
                }
                loaded.dependency_versions.insert(key.to_owned(), version);
            }
            None => {
                if loaded.dependency_versions.remove(key).is_none() {
                    return Ok(());
                }
            }
        }
        self.save_profile(profile, &loaded)
    }

    /// Takes dependency `key` (`source:id`) out of the profile: every mod
    /// that needs it goes without it (see [`Patchwork::set_without`]), so
    /// it's no longer locked, and it's listed with their soft dependencies
    /// to put back. Returns the names of those mods. It takes locking again.
    pub fn remove_dependency(&self, profile: &ProfileRef, key: &str) -> Result<Vec<String>> {
        let mut loaded = self.load_profile(profile)?;
        let lock = self.load_lock(profile)?;
        let needers: Vec<&LockedMod> = lock
            .iter()
            .flat_map(|l| &l.mods)
            .filter(|m| m.dependencies.iter().any(|d| d == key))
            .collect();
        if needers.is_empty() || self.find_dependency(profile, key)?.is_none() {
            return Err(Error::invalid(tr!(
                "no-such-dependency",
                profile = loaded.label(),
                name = key
            )));
        }
        for m in &needers {
            // what the profile added to it is just taken off again
            if let Some(with) = loaded.with.get_mut(&m.key()) {
                with.remove(key);
                if with.is_empty() {
                    loaded.with.remove(&m.key());
                }
            }
            if m.added.iter().any(|d| d == key) {
                continue;
            }
            loaded
                .without
                .entry(m.key())
                .or_default()
                .insert(key.to_owned());
        }
        loaded.disabled_dependencies.remove(key);
        loaded.dependency_versions.remove(key);
        self.save_profile(profile, &loaded)?;
        Ok(needers.into_iter().map(|m| m.name.clone()).collect())
    }

    /// Everything worth warning the user about in `profile`, from what's
    /// already known: it doesn't lock or go online.
    pub fn issues(&self, profile: &ProfileRef) -> Result<Vec<Issue>> {
        let loaded = self.load_profile(profile)?;
        let target = self.deploy_target(&loaded)?;
        let env = self.env_of(&loaded)?;
        let mut issues: Vec<Issue> = match self.load_lock(profile)? {
            Some(lock) => {
                let mut issues: Vec<Issue> = self
                    .unmet_requirements(&loaded, &lock)
                    .into_iter()
                    .map(Issue::from)
                    .collect();
                if let Some(env) = &env {
                    issues.extend(self.incompatible(&loaded, &lock, env)?);
                }
                issues.extend(self.incompatible_mods(&loaded, &lock));
                issues.extend(dependencies_off(&loaded, &lock));
                let found = self.known_found_issues(&loaded, &lock)?;
                // a clash a check found in the mods' own files (only those
                // come with fixes) is said once, as the check says it
                let clashes: Vec<std::collections::BTreeSet<&String>> = found
                    .iter()
                    .filter(|i| matches!(i.kind, IssueKind::Check { .. }) && i.fix.is_some())
                    .map(|i| i.mods.iter().collect())
                    .collect();
                issues.retain(|i| {
                    !matches!(i.kind, IssueKind::IncompatibleMod { .. })
                        || !clashes.contains(&i.mods.iter().collect())
                });
                issues.extend(found);
                self.with_needed_found(profile, env.as_ref(), &mut issues)?;
                // mods aren't downloaded for a game that isn't set up here
                // (see `download_locked`), so there's nothing to say about
                // them until it is
                if self.game_install(&loaded.game)?.is_some() {
                    issues.extend(self.download_issues(profile, &loaded, &lock)?);
                }
                issues
            }
            None => Vec::new(),
        };
        for include in loaded.includes.iter().filter(|i| i.linked.is_none()) {
            issues.push(Issue {
                severity: Severity::Warning,
                mods: Vec::new(),
                message: crate::tr!(
                    "issue-missing-set",
                    profile = loaded.label(),
                    set = include.set.to_string()
                ),
                kind: IssueKind::MissingSet {
                    set: include.set.to_string(),
                },
                other_fixes: Vec::new(),
                fix: Some(Fix::ForgetSet {
                    set: include.set.to_string(),
                }),
            });
        }
        if let Some(name) = loaded.naming.suggested() {
            issues.push(Issue {
                severity: Severity::Notice,
                mods: Vec::new(),
                message: crate::tr!(
                    "issue-name-suggested",
                    profile = loaded.name.as_str(),
                    name = name
                ),
                kind: IssueKind::NameSuggested {
                    name: name.to_owned(),
                },
                fix: Some(Fix::UseSharedName {
                    name: name.to_owned(),
                }),
                other_fixes: vec![Fix::KeepOwnName {
                    name: loaded.name.clone(),
                }],
            });
        }
        issues.extend(self.changed_folder_issues(profile, &loaded)?);
        issues.extend(self.keep_issues(profile)?);
        issues.extend(self.inbox_issues(profile)?);
        {
            let registry = self.registry();
            let def = &registry.game(&loaded.game)?.value;
            for id in self.missing_extensions(def) {
                issues.push(Issue::missing_extension(&def.name, id));
            }
            for (ext, name) in self.unknown_hooks(def) {
                issues.push(Issue::unknown_hook(&def.name, ext, name));
            }
        }
        let state = self.deploy_state(&target)?;
        if state.profile.as_deref() != Some(profile.to_string().as_str()) {
            return Ok(issues);
        }
        // until it's deployed here, deploying asks for it (see
        // `game_setup_issues`)
        if let DeployTarget::Game(_) = target {
            let registry = self.registry();
            let def = &registry.game(&loaded.game)?.value;
            issues.extend(self.game_setup_issues(def, &def.env.picks(&loaded.env))?);
        }
        let drifted = deploy::check_files(&state, Check::Quick)?;
        if let Some(deployed) = state.env.clone()
            && let Some(now) = env
            && deployed != now
        {
            let name = self.registry().game(&loaded.game)?.value.name.clone();
            let migrate = self.game_update_of(profile, &loaded)?.is_some();
            issues.push(Issue::game_changed(&name, deployed, now, migrate));
        }
        if !drifted.is_empty() {
            issues.push(Issue::files_changed(&drifted));
        }
        let strays = self.strays_in(&target, &state.roots(), state.files.keys())?;
        if !strays.is_empty() {
            let name = self.registry().game(&loaded.game)?.value.name.clone();
            issues.push(Issue::stray_mods(&name, &strays));
        }
        issues.extend(self.in_game_issue(profile)?);
        Ok(issues)
    }

    /// What's in the way of `profile`'s mods being here: files that changed
    /// since they were locked, downloads something blocked, and local mods
    /// still only on another PC.
    fn download_issues(
        &self,
        profile: &ProfileRef,
        loaded: &Profile,
        lock: &Lockfile,
    ) -> Result<Vec<Issue>> {
        let mut issues = Vec::new();
        for changed in self.changed_files(profile, loaded, lock)? {
            issues.push(Issue::artifact_changed(&changed));
        }
        for (blocker, names) in self.blocked_downloads(profile, lock)? {
            issues.push(Issue::download_blocked(&blocker, names));
        }
        let elsewhere: Vec<_> = self
            .missing_local_files(profile)?
            .into_iter()
            .map(|m| m.name)
            .collect();
        if !elsewhere.is_empty() {
            issues.push(Issue::on_another_pc(elsewhere));
        }
        Ok(issues)
    }

    /// The mods deploying `loaded` would place that say they don't work
    /// with the installed version of the game, or with what the profile
    /// picks for its `[env]`.
    fn incompatible(&self, loaded: &Profile, lock: &Lockfile, env: &GameEnv) -> Result<Vec<Issue>> {
        let overrides: HashMap<String, &GameVersions> = loaded
            .mods
            .iter()
            .filter_map(|m| Some((mod_key(&m.source, &m.id), m.game_versions.as_ref()?)))
            .collect();
        let registry = self.registry();
        let game = &registry.game(&loaded.game)?.value;
        let mut issues = Vec::new();
        for m in deploy_order(loaded, lock) {
            let supports = overrides
                .get(&m.key())
                .copied()
                .or(m.game_versions.as_ref());
            if let (Some(version), Some(supports)) = (&env.version, supports)
                && supports.matches(version) == Some(false)
            {
                issues.push(Issue::incompatible_game(
                    &m.name,
                    &game.name,
                    version,
                    supports.clone(),
                ));
            }
            for (axis, values) in m.env.unmet(env) {
                let name = game.env_name(axis).unwrap_or_else(|| axis.to_owned());
                // `unmet` only names axes `env` has
                let value = env.get(axis).unwrap_or_default();
                issues.push(Issue::incompatible_env(&m.name, axis, &name, value, values));
            }
        }
        Ok(issues)
    }

    /// Pairs of mods deploying `loaded` would place where one says it
    /// doesn't work with the other (see [`LockedMod::incompatible`]), each
    /// pair once. A version that can't be compared with the one named
    /// isn't taken for it.
    fn incompatible_mods(&self, loaded: &Profile, lock: &Lockfile) -> Vec<Issue> {
        let order = deploy_order(loaded, lock);
        let brought_in = brought_in_by(loaded, lock);
        let by_key: HashMap<String, &LockedMod> = order.iter().map(|m| (m.key(), *m)).collect();
        let mut seen = HashSet::new();
        let mut issues = Vec::new();
        for m in &order {
            for (key, req) in &m.incompatible {
                let Some(other) = by_key.get(key) else {
                    continue;
                };
                if other.has_key(&m.key()) {
                    continue;
                }
                let applies = match (req.is_any(), &other.version) {
                    (true, _) => true,
                    (false, Some(version)) => {
                        let source = self.source(&other.source).ok();
                        req.matches(version, |a, b| {
                            if a == b {
                                return Some(std::cmp::Ordering::Equal);
                            }
                            source.as_ref()?.compare_versions(a, b)
                        }) == Some(true)
                    }
                    (false, None) => false,
                };
                let pair = match m.key() < other.key() {
                    true => (m.key(), other.key()),
                    false => (other.key(), m.key()),
                };
                if !applies || !seen.insert(pair) {
                    continue;
                }
                let fixes = clash_fixes(loaded, &brought_in, &[*m, *other]);
                let by = |side: &LockedMod| match loaded
                    .mods
                    .iter()
                    .any(|p| side.has_key(&mod_key(&p.source, &p.id)))
                {
                    true => Vec::new(),
                    false => brought_in.get(&side.key()).cloned().unwrap_or_default(),
                };
                issues.push(Issue::incompatible_mod(
                    (&m.name, &by(m)),
                    (&other.name, &by(other)),
                    other.version.as_deref().filter(|_| !req.is_any()),
                    fixes,
                ));
            }
        }
        issues
    }

    /// One pass of [`Patchwork::lock`]: walks `roots` (some of the
    /// profile's mods) and their dependencies, reusing entries from
    /// `previous` where it can and leaving out those in `fixed`. Also
    /// returns the keys of the mods it had to resolve.
    ///
    /// `known` is the whole old lockfile, even when updating: a mod that
    /// resolves to the same download it was locked to isn't downloaded again.
    ///
    /// With `hold`, a mod whose new version the user has to download from
    /// the browser stays at the version in `known` while it waits, if that
    /// one's here, rather than holding everything up: those come back
    /// last, by key, with their downloads.
    ///
    /// The walk goes a level at a time, breadth first, locking each level's
    /// mods [`LOCK_CONCURRENCY`] at a time. Mods come out in the same order
    /// as if they'd been locked one by one.
    async fn resolve_mods(
        &self,
        loaded: &Profile,
        roots: &[&ProfileMod],
        fixed: &HashSet<String>,
        previous: &HashMap<String, LockedMod>,
        known: &HashMap<String, LockedMod>,
        hold: bool,
    ) -> Result<(Vec<LockedMod>, HashSet<String>, Held)> {
        // each with its name if it's one of the profile's own, and the
        // mods that brought it in: the one that needs it, and the profile's
        // own mod that one came from
        let mut level: Vec<(ModSpec, Option<String>, Option<Brought>)> = roots
            .iter()
            .map(|m| {
                let spec = ModSpec {
                    source: m.source.clone(),
                    id: m.id.clone(),
                    version: m.version.clone(),
                };
                (spec, Some(m.name.clone()), None)
            })
            .collect();
        let replacements = loaded.replacements();
        // what's already locked, and stays as it is
        let mut seen = fixed.clone();
        let mut resolved_keys = HashSet::new();
        // A source may lock a dependency under another key than the mod
        // that needs it names it by (GameBanana's line of files, say, when
        // its catalog and its site count them differently). Those keys are
        // pointed at what was locked once the walk's done, or the
        // dependency would be locked but never deployed or synced.
        let mut aliases: HashMap<String, String> = HashMap::new();
        let mut locked_keys = fixed.clone();
        let mut pending = Vec::new();
        let mut held = Held::new();
        let mut changed = Vec::new();
        let mut unfit = Vec::new();
        // disabled mods that have, or need, something that doesn't fit
        let mut put_aside: HashSet<String> = HashSet::new();

        // mods resolved whose files are still to download, each with its
        // place in `mods`
        let mut fetches: Vec<(Place, ToFetch)> = Vec::new();
        let mut mods: Vec<Option<LockedMod>> = Vec::new();
        let resolving = Meter::start(&*self.reporter, Stage::Resolving, 0, None);

        // Everything's resolved first, a level at a time, and only then is
        // what's missing downloaded, all together, so how much there is to
        // download is known before it starts. A mod held at its old version
        // while the user downloads its new one can need what the new one
        // doesn't, which takes another round.
        loop {
            while !level.is_empty() {
                let todo: Vec<_> = level
                    .into_iter()
                    .filter(|(spec, ..)| seen.insert(mod_key(&spec.source, &spec.id)))
                    .collect();
                resolving.update(true, |p| p.total += todo.len());
                let brought: Vec<(String, Option<String>, Option<Brought>)> = todo
                    .iter()
                    .map(|(spec, name, by)| {
                        (mod_key(&spec.source, &spec.id), name.clone(), by.clone())
                    })
                    .collect();
                let resolving = &resolving;
                let locked: Vec<Result<Locking>> = stream::iter(todo)
                    .map(|(spec, name, _)| async {
                        let locking = self
                            .lock_mod(loaded, spec, name, previous, known, &replacements)
                            .await;
                        resolving.done_one();
                        locking
                    })
                    .buffered(LOCK_CONCURRENCY)
                    .collect()
                    .await;
                level = Vec::new();
                for (locking, (asked, name, by)) in locked.into_iter().zip(brought) {
                    // what it goes without is looked up by this key
                    let asked_key = asked.clone();
                    let (parent, dependencies) = match locking {
                        Ok(locking) => {
                            let (key, resolved) = match &locking {
                                Locking::Locked(locked, resolved) => {
                                    (locked.key(), resolved.clone())
                                }
                                Locking::Fetch(to_fetch) => {
                                    (to_fetch.locked.key(), to_fetch.resolved.clone())
                                }
                            };
                            if key != asked {
                                if resolved.is_some() {
                                    resolved_keys.insert(key.clone());
                                }
                                aliases.insert(asked.clone(), key.clone());
                                seen.insert(key.clone());
                            }
                            resolved_keys.extend(resolved);
                            // asked for by both keys, it's only locked once
                            if !locked_keys.insert(key) {
                                continue;
                            }
                            match locking {
                                Locking::Locked(locked, _) => {
                                    let found = (locked.name.clone(), locked.dependencies.clone());
                                    mods.push(Some(*locked));
                                    found
                                }
                                Locking::Fetch(to_fetch) => {
                                    let found = (
                                        to_fetch.locked.name.clone(),
                                        to_fetch.locked.dependencies.clone(),
                                    );
                                    let place = Place {
                                        at: mods.len(),
                                        key: to_fetch.locked.key(),
                                        asked,
                                        name: name.clone(),
                                        by: by.clone(),
                                    };
                                    fetches.push((place, *to_fetch));
                                    mods.push(None);
                                    found
                                }
                            }
                        }
                        // Its dependencies can't be known, but the rest of
                        // the walk goes on, so every mod like it is found
                        // at once.
                        Err(Error::NoFit { message, .. }) => {
                            // A disabled mod with nothing that fits, or a
                            // dependency it brought in, is left unlocked
                            // until it's turned back on, like one that's
                            // been put aside when the profile moved to
                            // another version.
                            let root = name.as_ref().or(by.as_ref().map(|b| &b.root));
                            if let Some(root) = root
                                && loaded.find(root).is_some_and(|m| !m.enabled)
                            {
                                put_aside.insert(root.clone());
                                continue;
                            }
                            unfit.push(NoFit {
                                in_profile: name.clone(),
                                message,
                                needed_by: by.as_ref().map(|b| b.parent.clone()),
                                keys: by.as_ref().map(|b| (b.parent_key.clone(), asked_key)),
                                root: by.map(|b| b.root),
                            });
                            continue;
                        }
                        Err(e) => return Err(e),
                    };
                    walk_dependencies(
                        loaded,
                        &mut level,
                        &name,
                        by.as_ref(),
                        parent,
                        &asked_key,
                        dependencies,
                    );
                }
            }
            resolving.finish();
            // nothing can be locked until those are seen to, so there's no
            // downloading what might not be needed
            if fetches.is_empty() || !unfit.is_empty() {
                break;
            }

            let sizes: Option<u64> = fetches.iter().map(|f| f.1.size).sum();
            let downloading =
                Meter::start(&*self.reporter, Stage::Downloading, fetches.len(), sizes);
            let tally = &Tally::new(&*self.reporter, &downloading);
            let (places, round): (Vec<_>, Vec<_>) =
                std::mem::take(&mut fetches).into_iter().unzip();
            let fetched: Vec<Result<Fetched>> = stream::iter(round)
                .map(|to_fetch| async move {
                    let (name, size) = (to_fetch.locked.name.clone(), to_fetch.size);
                    let fetched = self.fetch_locking(loaded, to_fetch, tally).await;
                    tally.finished(&name, size, &fetched);
                    fetched
                })
                .buffered(LOCK_CONCURRENCY)
                .collect()
                .await;
            downloading.finish();
            for (fetched, place) in fetched.into_iter().zip(places) {
                let Place {
                    at,
                    key: place_key,
                    asked,
                    name,
                    by,
                } = place;
                match fetched? {
                    Fetched::Locked(locked) => mods[at] = Some(*locked),
                    Fetched::Changed(one) => changed.push(*one),
                    Fetched::Pending(waiting) => {
                        // the version it was locked to, if it's here to
                        // keep using meanwhile
                        let old = known
                            .get(&asked)
                            .filter(|old| hold && self.store.contains(&old.hash, old.format));
                        let Some(old) = old else {
                            pending.extend(waiting);
                            continue;
                        };
                        let mut old = old.clone();
                        if let Some(name) = &name {
                            old.name = name.clone();
                        }
                        // in the place the new version would have had,
                        // unless its key's locked already
                        let key = old.key();
                        if key != place_key && !locked_keys.insert(key.clone()) {
                            continue;
                        }
                        held.insert(key, waiting);
                        let parent = old.name.clone();
                        let dependencies = old.dependencies.clone();
                        mods[at] = Some(old);
                        walk_dependencies(
                            loaded,
                            &mut level,
                            &name,
                            by.as_ref(),
                            parent,
                            &asked,
                            dependencies,
                        );
                    }
                }
            }
            if level.is_empty() {
                break;
            }
        }
        let mut mods: Vec<LockedMod> = mods.into_iter().flatten().collect();
        // and those aren't locked at all, so they can't be deployed without
        // what they need once they're turned on
        mods.retain(|m| {
            !put_aside.contains(&m.name)
                || !roots
                    .iter()
                    .any(|r| r.name == m.name && m.has_key(&mod_key(&r.source, &r.id)))
        });
        // nothing can be locked until these are seen to, so they come
        // before what can wait
        if !unfit.is_empty() {
            let registry = self.registry();
            let def = &registry.game(&loaded.game)?.value;
            return Err(no_fit_blocked(&unfit, !def.env.is_empty()));
        }
        // everything else is fetched by now, so the user can see to all of
        // these at once
        if !changed.is_empty() {
            return Err(Error::ArtifactChanged(changed));
        }
        if !pending.is_empty() {
            return Err(Error::NeedsDownload(pending));
        }
        if !aliases.is_empty() {
            for m in &mut mods {
                m.rename_keys(&aliases);
            }
        }
        Ok((mods, resolved_keys, held))
    }

    /// The version to resolve the mod `key` at, when `spec` doesn't ask for
    /// one: `None` leaves it to the source's default, which is what a mod
    /// on the release channel gets (see [`Versions::pick`]). Versions are
    /// only fetched for a mod on another channel, since only then can the
    /// pick differ from the default.
    async fn channel_pick(
        &self,
        loaded: &Profile,
        spec: &ModSpec,
        key: &str,
    ) -> Result<Option<String>> {
        let channel = loaded.channel_for(key);
        if spec.version.is_some()
            || channel.is_release()
            || !self.source(&spec.source)?.lists_versions()
        {
            return Ok(None);
        }
        let versions = self
            .versions(&self.lookup(loaded)?, &spec.source, &spec.id)
            .await?;
        Ok(versions
            .pick(channel)
            .filter(|pick| versions.default.as_deref() != Some(*pick))
            .map(str::to_owned))
    }

    /// Locks one mod for [`Patchwork::resolve_mods`]: keeps its entry from
    /// `previous` if that still fits, or resolves it again.
    async fn lock_mod(
        &self,
        loaded: &Profile,
        spec: ModSpec,
        name: Option<String>,
        previous: &HashMap<String, LockedMod>,
        known: &HashMap<String, LockedMod>,
        replacements: &BTreeMap<String, String>,
    ) -> Result<Locking> {
        let key = mod_key(&spec.source, &spec.id);
        let in_profile = name.is_some();
        let unchanged = previous
            .get(&key)
            .filter(|old| old.requested == spec.version);
        let keep = match unchanged {
            Some(old)
                if old.fits_replacements(replacements)
                    && old.fits_without(loaded.without.get(&key)) =>
            {
                Some(old)
            }
            // There's nothing to resolve it from here, so it stays as it
            // was locked.
            _ if self.local_elsewhere(&spec.source, &spec.id)? => {
                let label = name.as_deref().unwrap_or(&key);
                Some(known.get(&key).ok_or_else(|| local::not_here(label))?)
            }
            _ => None,
        };
        if let Some(old) = keep {
            let mut old = old.clone();
            if let Some(name) = name {
                old.name = name;
            }
            old.set_added(loaded.with.get(&key));
            if !self.store.contains(&old.hash, old.format) {
                return Ok(Locking::Fetch(Box::new(ToFetch {
                    artifact: old.artifact.clone(),
                    locked: old,
                    resolved: None,
                    kept: true,
                    in_profile,
                    game_versions: None,
                    size: None,
                })));
            }
            return Ok(Locking::Locked(Box::new(old), None));
        }

        let label = name.clone().unwrap_or_else(|| key.clone());
        self.reporter.report(Event::Resolving { name: label });
        // Only what replaces its dependencies, or which it goes without,
        // changed, so it stays at the version it's locked to.
        let version = match unchanged.and_then(|old| old.version.clone()) {
            Some(version) => Some(version),
            None => self.channel_pick(loaded, &spec, &key).await?,
        };
        let mut resolved = match version {
            Some(version) => {
                let spec = ModSpec {
                    version: Some(version),
                    ..spec.clone()
                };
                self.resolve(loaded, &spec).await?
            }
            None => self.resolve(loaded, &spec).await?,
        };
        let without = loaded.without.get(&key);
        let (left_out, dependencies): (Vec<_>, Vec<_>) = std::mem::take(&mut resolved.dependencies)
            .into_iter()
            .partition(|d| without.is_some_and(|w| w.contains(&mod_key(&d.source, &d.id))));
        resolved.dependencies = dependencies;
        let without: Vec<String> = left_out.iter().map(|d| mod_key(&d.source, &d.id)).collect();
        let name = name.unwrap_or_else(|| resolved.name.clone());
        let (dependencies, replaced) = replace_dependencies(
            &mod_key(&spec.source, &resolved.id),
            resolved
                .dependencies
                .iter()
                .map(|d| mod_key(&d.source, &d.id))
                .collect(),
            replacements,
        );
        // where a local mod was added from only means something here
        let artifact = match &resolved.artifact {
            ArtifactLocation::Path { .. } if spec.source == LOCAL => ArtifactLocation::Local {
                name: resolved.artifact.file_name(),
            },
            artifact => artifact.clone(),
        };
        let mut locked = LockedMod {
            name,
            source: spec.source,
            id: resolved.id,
            requested: spec.version,
            version: resolved.version,
            // set once its file's here (see `finish_resolved`)
            hash: ContentHash::of(&[]),
            format: resolved.format,
            artifact,
            dependencies,
            replaced,
            without,
            added: Vec::new(),
            soft_dependencies: resolved.soft_dependencies,
            incompatible: resolved
                .incompatible
                .into_iter()
                .map(|d| (mod_key(&d.source, &d.id), d.req))
                .collect(),
            requires: resolved
                .dependencies
                .into_iter()
                .filter(|d| !d.req.is_any())
                .map(|d| (mod_key(&d.source, &d.id), d.req))
                .collect(),
            game_versions: None,
            env: resolved.env,
            kind: resolved.kind,
        };
        locked.set_added(loaded.with.get(&key));
        let to_fetch = ToFetch {
            locked,
            resolved: Some(key.clone()),
            kept: false,
            in_profile,
            artifact: resolved.artifact,
            game_versions: resolved.game_versions,
            size: resolved.size,
        };
        // a URL is taken to always serve the same file, which
        // holds for versioned download links, and so is a source's
        // own file id; paths can change under us, and are cheap to
        // ingest again anyway
        match known.get(&key) {
            Some(old)
                if !matches!(old.artifact, ArtifactLocation::Path { .. })
                    && old.artifact == to_fetch.artifact
                    && old.format == to_fetch.locked.format
                    && self.store.contains(&old.hash, old.format) =>
            {
                let locked = self.finish_resolved(loaded, to_fetch, old.hash)?;
                Ok(Locking::Locked(Box::new(locked), Some(key)))
            }
            _ => Ok(Locking::Fetch(Box::new(to_fetch))),
        }
    }

    /// Downloads the file of a mod [`Patchwork::lock_mod`] left to fetch,
    /// reporting to `reporter`, and locks it.
    async fn fetch_locking(
        &self,
        loaded: &Profile,
        to_fetch: ToFetch,
        reporter: &dyn Reporter,
    ) -> Result<Fetched> {
        let locked = &to_fetch.locked;
        let fetched = self
            .fetch(
                &loaded.game,
                &locked.source,
                &locked.id,
                &locked.name,
                &to_fetch.artifact,
                locked.format,
                Some(loaded.id),
                reporter,
            )
            .await;
        let hash = match fetched {
            Err(Error::NeedsDownload(waiting)) => return Ok(Fetched::Pending(waiting)),
            fetched => fetched?,
        };
        if to_fetch.kept {
            if hash != locked.hash {
                let changed = ArtifactChanged::new(locked, hash, to_fetch.in_profile);
                return Ok(Fetched::Changed(Box::new(changed)));
            }
            return Ok(Fetched::Locked(Box::new(to_fetch.locked)));
        }
        let locked = self.finish_resolved(loaded, to_fetch, hash)?;
        Ok(Fetched::Locked(Box::new(locked)))
    }

    /// Locks a mod that was resolved again to `hash`, its file, which is
    /// in the store.
    fn finish_resolved(
        &self,
        loaded: &Profile,
        to_fetch: ToFetch,
        hash: ContentHash,
    ) -> Result<LockedMod> {
        let ToFetch {
            mut locked,
            artifact,
            game_versions,
            ..
        } = to_fetch;
        locked.hash = hash;
        locked.game_versions = match game_versions {
            Some(versions) => {
                let registry = self.registry();
                let game = &registry.game(&loaded.game)?.value;
                let specific = game.versions.files.is_empty() || {
                    let files = self
                        .store
                        .files(&hash, locked.format, &artifact.file_name())?;
                    compat::is_version_specific(game, files.iter().map(|f| &f.rel))
                };
                specific.then_some(versions)
            }
            None => None,
        };
        Ok(locked)
    }

    /// Puts the artifact of mod `id` (named `name` in the profile) from
    /// `source` into the store.
    /// `profile` is the one being locked, if any, for the download's
    /// record (see [`crate::downloads`]).
    #[allow(clippy::too_many_arguments)]
    async fn fetch(
        &self,
        game: &str,
        source: &str,
        id: &str,
        name: &str,
        artifact: &ArtifactLocation,
        format: ArtifactFormat,
        profile: Option<uuid::Uuid>,
        reporter: &dyn Reporter,
    ) -> Result<ContentHash> {
        let what = DownloadFor {
            name,
            game: Some(game),
            source: Some(source),
            mod_id: Some(id),
            file: None,
            profile,
        };
        match artifact {
            ArtifactLocation::Path { path } => self.store.ingest_path(path, format),
            ArtifactLocation::Local { .. } => match self.local_origin(id)? {
                Some(path) => self.store.ingest_path(&path, format),
                None => Err(local::not_here(name)),
            },
            ArtifactLocation::Url { url } => {
                // a URL is taken to always serve the same file (see
                // `lock_mod`), so one downloaded already, by a lock that
                // didn't get as far as saving its lockfile, say, isn't
                // downloaded again
                if let Some(hash) = self.known_url(game, source, url, format) {
                    return Ok(hash);
                }
                let hash = self.fetch_url(url, &what, format, reporter).await?;
                // only a cache: the file's in the store either way
                let _ = self.remember_url(game, source, url, hash);
                Ok(hash)
            }
            ArtifactLocation::Source { file, .. } => {
                // known by the mod alone, as links from the browser give it
                let file = SourceFile {
                    game: game.to_owned(),
                    source: source.to_owned(),
                    id: self.source(source)?.mod_id(id).to_owned(),
                    file: file.clone(),
                };
                if let Some(hash) = self.known_source_file(&file, format) {
                    return Ok(hash);
                }
                let registry = self.registry();
                let game = &registry.game(game)?.value;
                let settings = self.settings();
                let ctx = SourceContext {
                    game,
                    config: game.sources.get(source),
                    settings: settings.source(source),
                    env: None,
                    links: registry.links(),
                };
                match self.source(source)?.download(&ctx, id, &file.file).await? {
                    Download::Url(url) => {
                        let what = DownloadFor {
                            file: Some(&file),
                            ..what
                        };
                        let hash = self.fetch_url(&url, &what, format, reporter).await?;
                        self.remember_source_file(&file, hash)?;
                        Ok(hash)
                    }
                    Download::NeedsUser { page, expect } => {
                        let pending = PendingDownload {
                            name: name.to_owned(),
                            page,
                            file,
                            expect,
                        };
                        // downloaded already, and waiting in the downloads
                        // folder
                        if let Some(hash) = self.pick_up_download(&pending)? {
                            return Ok(hash);
                        }
                        Err(Error::NeedsDownload(vec![pending]))
                    }
                }
            }
        }
    }

    /// Downloads `url` into the store, reporting its progress to
    /// `reporter` as `what`'s name, and records how it went (see
    /// [`crate::downloads`]).
    async fn fetch_url(
        &self,
        url: &str,
        what: &DownloadFor<'_>,
        format: ArtifactFormat,
        reporter: &dyn Reporter,
    ) -> Result<ContentHash> {
        if format == ArtifactFormat::Dir {
            return Err(Error::invalid(tr!(
                "download-is-folder",
                url = url.to_string()
            )));
        }
        // said only here, where something really is downloaded: a file the
        // store has already, or one the user has to download from the
        // browser, isn't
        reporter.report(Event::Fetching {
            name: what.name.to_owned(),
        });
        // downloads run side by side while locking, so each gets a file of
        // its own: the file's partial download, or a temporary one
        let target = downloads::Target::new(&self.paths.downloads(), url, what)?;
        let started = Timestamp::now();
        let (stats, downloaded) = downloads::download(url, &target, what.name, reporter).await;
        let stored = downloaded.and_then(|()| {
            let stored = self.store.ingest_path(target.path(), format);
            target.finish();
            stored
        });
        let record = downloads::record_of(url, what, started, &stats, stored.as_ref().err());
        reporter.report(Event::Downloaded {
            name: what.name.to_owned(),
            error: record.error.clone(),
        });
        if let Err(e) = downloads::record(&self.paths.data, record) {
            reporter.report(Event::Warning(tr!(
                "download-record-failed",
                error = e.to_string()
            )));
        }
        stored
    }

    /// The downloads that have run, newest first (see
    /// [`crate::downloads`]).
    pub fn download_history(&self) -> Vec<DownloadRecord> {
        let mut history = downloads::load_history(&self.paths.data);
        history.reverse();
        history
    }

    /// Forgets the downloads that have run. Partial downloads are kept, so
    /// trying again still carries on from where they got to.
    pub fn clear_download_history(&self) -> Result<()> {
        downloads::clear_history(&self.paths.data)
    }

    // Downloads the user finishes

    /// Takes a file the user downloaded themselves for a
    /// [`PendingDownload`]. The next lock uses it. When its source said what
    /// the file should be ([`PendingDownload::expect`]), another file is
    /// refused; otherwise there's no telling, so it's up to the user.
    pub fn provide(&self, pending: &PendingDownload, path: &Path) -> Result<ContentHash> {
        let file = &pending.file;
        self.source(&file.source)?;
        self.registry().game(&file.game)?;
        if let Some(expect) = &pending.expect
            && !expect.matches(path).at(path)?
        {
            return Err(Error::invalid(tr!(
                "provided-wrong-file",
                name = pending.name.as_str(),
                file = expect.name.as_str(),
                path = path.display().to_string()
            )));
        }
        // source files are single files, which are stored the same way
        // whether they're archives or not
        let hash = self.store.ingest_path(path, ArtifactFormat::File)?;
        self.remember_source_file(file, hash)?;
        Ok(hash)
    }

    /// Looks in the browser's downloads folder ([`Paths::browser_downloads`])
    /// for the files `pending` wait on, and takes those that are there, as
    /// [`Patchwork::provide`] does. Only downloads whose source said what
    /// they should be can be found. Returns the ones taken.
    pub fn pick_up_downloads(&self, pending: &[PendingDownload]) -> Vec<SourceFile> {
        pending
            .iter()
            .filter(|p| matches!(self.pick_up_download(p), Ok(Some(_))))
            .map(|p| p.file.clone())
            .collect()
    }

    /// Takes `pending`'s file from the browser's downloads folder, if it's
    /// there. A file of the right size and name is looked at first, then
    /// any other of the right size, since browsers rename a download whose
    /// name is taken.
    fn pick_up_download(&self, pending: &PendingDownload) -> Result<Option<ContentHash>> {
        let (Some(expect), Some(dir)) = (&pending.expect, &self.paths.browser_downloads) else {
            return Ok(None);
        };
        let Ok(entries) = fs::read_dir(dir) else {
            return Ok(None);
        };
        let mut candidates: Vec<PathBuf> = entries
            .flatten()
            .filter(|e| {
                e.metadata()
                    .is_ok_and(|m| m.is_file() && m.len() == expect.size)
            })
            .map(|e| e.path())
            .collect();
        candidates.sort_by_key(|p| p.file_name().is_none_or(|n| *n != *expect.name));
        for path in candidates {
            if expect.matches(&path).unwrap_or(false) {
                return self.provide(pending, &path).map(Some);
            }
        }
        Ok(None)
    }

    /// Downloads the file that a link from the user's browser is for, like a
    /// Nexus `nxm://` link, so the next lock uses it. `Ok(None)` means no
    /// source recognizes the link. [`Patchwork::link_file`] and
    /// [`Patchwork::download_linked`] do the same in two steps.
    pub async fn accept_link(&self, link: &str) -> Result<Option<SourceFile>> {
        let Some(linked) = self.link_file(link).await? else {
            return Ok(None);
        };
        self.download_linked(&linked).await?;
        Ok(Some(linked.file))
    }

    /// Which file a link from the user's browser is for, and where to get
    /// it, without downloading it yet. `Ok(None)` means no source
    /// recognizes the link.
    pub async fn link_file(&self, link: &str) -> Result<Option<LinkedFile>> {
        let registry = self.registry();
        for (source_id, source) in &self.sources {
            for entry in registry.games() {
                let game = &entry.value;
                let Some(config) = game.sources.get(source_id) else {
                    continue;
                };
                let settings = self.settings();
                let ctx = SourceContext {
                    game,
                    config: Some(config),
                    settings: settings.source(source_id),
                    env: None,
                    links: registry.links(),
                };
                let Some(handoff) = source.accept_link(&ctx, link).await? else {
                    continue;
                };
                let file = SourceFile {
                    game: game.id.clone(),
                    source: source_id.clone(),
                    id: handoff.id,
                    file: handoff.file,
                };
                return Ok(Some(LinkedFile {
                    name: file.key(),
                    file,
                    url: handoff.url,
                }));
            }
        }
        Ok(None)
    }

    /// Downloads a file from [`Patchwork::link_file`], reporting its
    /// progress under its `name`, so the next lock uses it.
    pub async fn download_linked(&self, linked: &LinkedFile) -> Result<()> {
        let what = DownloadFor {
            name: &linked.name,
            game: Some(&linked.file.game),
            source: Some(&linked.file.source),
            mod_id: Some(&linked.file.id),
            file: Some(&linked.file),
            profile: None,
        };
        let hash = self
            .fetch_url(&linked.url, &what, ArtifactFormat::File, &*self.reporter)
            .await?;
        self.remember_source_file(&linked.file, hash)
    }

    /// The store entry for `file`, if it's been downloaded and is still
    /// there.
    fn known_source_file(&self, file: &SourceFile, format: ArtifactFormat) -> Option<ContentHash> {
        let known: KnownSourceFile = fsutil::read_json(&self.source_file_entry(file))
            .ok()
            .flatten()?;
        (known.file == *file && self.store.contains(&known.hash, format)).then_some(known.hash)
    }

    fn remember_source_file(&self, file: &SourceFile, hash: ContentHash) -> Result<()> {
        let known = KnownSourceFile {
            file: file.clone(),
            hash,
        };
        fsutil::write_json(&self.source_file_entry(file), &known)
    }

    /// The store entry `url` was downloaded into for a mod of `game` from
    /// `source`, if it's still there.
    fn known_url(
        &self,
        game: &str,
        source: &str,
        url: &str,
        format: ArtifactFormat,
    ) -> Option<ContentHash> {
        let entry = cache_file(&self.paths.downloaded_urls(), game, source, url);
        let known: KnownUrl = fsutil::read_json(&entry).ok().flatten()?;
        self.store
            .contains(&known.hash, format)
            .then_some(known.hash)
    }

    fn remember_url(&self, game: &str, source: &str, url: &str, hash: ContentHash) -> Result<()> {
        let entry = cache_file(&self.paths.downloaded_urls(), game, source, url);
        fsutil::write_json(&entry, &KnownUrl { hash })
    }

    fn source_file_entry(&self, file: &SourceFile) -> PathBuf {
        let id = format!("{}\0{}", file.id, file.file);
        cache_file(&self.paths.source_files(), &file.game, &file.source, &id)
    }

    // Sharing

    pub fn formats(&self) -> impl Iterator<Item = &dyn ProfileFormat> {
        self.formats.values().map(|f| f.as_ref())
    }

    pub fn format(&self, id: &str) -> Result<&dyn ProfileFormat> {
        self.formats
            .get(id)
            .map(|f| f.as_ref())
            .ok_or_else(|| Error::UnknownFormat(id.to_owned()))
    }

    fn format_context<'a>(
        &'a self,
        game: Option<&'a GameDef>,
        scratch: &'a Path,
    ) -> FormatContext<'a> {
        FormatContext {
            game,
            sources: &self.sources,
            settings: self.settings(),
            links: self.registry().links().clone(),
            reporter: self.reporter.as_ref(),
            scratch,
            env: None,
        }
    }

    /// Exports a profile in the given format. Formats that need the exact
    /// versions lock the profile first, which may fetch mods.
    pub async fn export_profile(&self, profile: &ProfileRef, format: &str) -> Result<Vec<u8>> {
        let format = self.format(format)?;
        let loaded = self.load_profile(profile)?;
        let registry = self.registry();
        let game = &registry.game(&loaded.game)?.value;
        if !format.supports(game) || !format.exports() {
            return Err(Error::invalid(tr!(
                "cant-export-as",
                game = game.name.as_str(),
                format = format.id()
            )));
        }
        // linked folders go as ordinary ones; whoever imports it doesn't
        // have the sets. Optional ones do too, their mods on or off as
        // they are for this person.
        let folders = loaded
            .all_folders()
            .map(|f| Folder {
                optional: false,
                ..f.clone()
            })
            .collect();
        let mut shared = SharedProfile {
            game: Some(loaded.game.clone()),
            name: Some(loaded.name.clone()),
            id: Some(loaded.id),
            mods: loaded.mods,
            hidden_tags: Some(loaded.hidden_tags),
            shown_tags: Some(loaded.shown_tags),
            ext: Some(loaded.ext),
            config: Some(loaded.config),
            env: Some(loaded.env),
            channel: Some(loaded.channel),
            folders: Some(folders),
            starting_files: loaded
                .starting_files
                .filter(|h| self.store.contains(h, ArtifactFormat::Dir))
                .map(|h| Bundled {
                    path: self.store.path(&h, ArtifactFormat::Dir),
                    name: STARTING_FILES.to_owned(),
                    format: Some(ArtifactFormat::Dir),
                }),
            ..Default::default()
        };
        if format.needs_lock() || format.needs_instance() {
            let lock = self.lock(profile, false).await?;
            if format.needs_instance() {
                // what deploying would place, worked out as `conflicts` does,
                // without the game's folder
                let reloaded = self.load_profile(profile)?;
                let deployer = self.deployer(&game.deployer.kind)?;
                let (config, _, _) = self.deploy_config(game)?;
                let ctx = DeployContext {
                    game,
                    config: &config,
                    registry: &registry,
                };
                let (mods, _) =
                    self.installed(&reloaded, game, None, &deploy_order(&reloaded, &lock))?;
                let desired = deployer.plan(&ctx, &mods)?;
                for p in desired.placements {
                    let Src::Mod { hash, rel } = p.src else {
                        continue;
                    };
                    let Some(file) = mods
                        .iter()
                        .filter(|m| m.hash == hash)
                        .flat_map(|m| &m.files)
                        .find(|f| f.rel == rel)
                    else {
                        continue;
                    };
                    shared.placed.push(Placed {
                        dst: p.dst,
                        src: file.src.clone(),
                        hash,
                    });
                }
                shared.env_defaults = self.env_defaults(game, &reloaded).await?;
            }
            for m in &lock.mods {
                if let ArtifactLocation::Path { .. } | ArtifactLocation::Local { .. } = m.artifact {
                    let bundled = Bundled {
                        path: self.store.path(&m.hash, m.format),
                        name: m.artifact.file_name(),
                        format: Some(m.format),
                    };
                    shared.bundled.insert(m.hash, bundled);
                }
            }
            shared.lock = Some(lock);
        }
        let scratch = self.import_scratch();
        format
            .export(&self.format_context(Some(game), &scratch), &shared)
            .await
    }

    /// The pack `text` is a link to, if it's one link to a source's pack
    /// (see [`Source::pack`]), such as a Minecraft modpack's page, which is
    /// imported as a profile of its own rather than as a mod.
    pub async fn find_pack(&self, game: &str, text: &str) -> Result<Option<FoundPack>> {
        let link = text.trim();
        let one_link = (link.starts_with("https://") || link.starts_with("http://"))
            && !link.contains(|c: char| c.is_whitespace() || c == ',');
        if !one_link {
            return Ok(None);
        }
        let Some(spec) = self.source_link(game, link)? else {
            return Ok(None);
        };
        let registry = self.registry();
        let def = &registry.game(game)?.value;
        let settings = self.settings();
        let ctx = SourceContext {
            game: def,
            config: def.sources.get(&spec.source),
            settings: settings.source(&spec.source),
            env: None,
            links: registry.links(),
        };
        let source = self.source(&spec.source)?;
        let Some(pack) = source.pack(&ctx, &spec.id).await? else {
            return Ok(None);
        };
        // Links can pin a version some other way than its number.
        let pinned = match spec.version {
            Some(v) if !pack.versions.iter().any(|p| p.number == v) => source
                .version_number(&ctx, &spec.id, &v)
                .await
                .ok()
                .flatten()
                .or(Some(v)),
            other => other,
        };
        Ok(Some(FoundPack {
            source: spec.source,
            id: spec.id,
            pinned,
            pack,
        }))
    }

    /// Downloads version `wanted` of `found` (see [`FoundPack::pick`]).
    async fn download_pack(
        &self,
        game: &str,
        found: &FoundPack,
        wanted: Option<&str>,
    ) -> Result<Vec<u8>> {
        let version = found.pick(wanted)?;
        let url = match &version.artifact {
            ArtifactLocation::Url { url } => url.clone(),
            ArtifactLocation::Source { file, .. } => {
                let registry = self.registry();
                let def = &registry.game(game)?.value;
                let settings = self.settings();
                let ctx = SourceContext {
                    game: def,
                    config: def.sources.get(&found.source),
                    settings: settings.source(&found.source),
                    env: None,
                    links: registry.links(),
                };
                match self
                    .source(&found.source)?
                    .download(&ctx, &found.id, file)
                    .await?
                {
                    Download::Url(url) => url,
                    Download::NeedsUser { page, .. } => {
                        return Err(Error::invalid(tr!(
                            "pack-by-hand",
                            name = found.pack.name.as_str(),
                            page = page.to_string()
                        )));
                    }
                }
            }
            other => {
                return Err(Error::invalid(tr!(
                    "pack-cant-download",
                    name = found.pack.name.as_str(),
                    version = version.number.as_str(),
                    from = format!("{other:?}")
                )));
            }
        };
        self.reporter.report(Event::Resolving {
            name: format!("{} {}", found.pack.name, version.number),
        });
        let reqwest_error = |result| Error::Reqwest {
            url: url.clone(),
            result,
        };
        let response = crate::http_get(&url)
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(reqwest_error)?;
        if crate::is_web_page(&response) {
            return Err(Error::invalid(tr!(
                "pack-web-page",
                url = url.to_string(),
                name = found.pack.name.as_str()
            )));
        }
        Ok(response.bytes().await.map_err(reqwest_error)?.to_vec())
    }

    /// The name a profile imported from `input` would get (unless it's
    /// given one), if its file says one, for suggesting it beforehand.
    pub fn import_name(&self, input: &[u8]) -> Option<String> {
        let format = self.formats().find(|f| f.detect(input))?;
        Some(profile_name_from(&format.name(input)?))
    }

    /// Creates a profile from an export (or updates one; see
    /// [`ImportOptions::replace`]). Nothing is fetched until it's locked,
    /// except a pack that `input` links to (see [`Patchwork::find_pack`]),
    /// which is downloaded to be imported.
    pub async fn import_profile(
        &self,
        input: &[u8],
        options: &ImportOptions<'_>,
    ) -> Result<Imported> {
        let pack;
        let input = match (options.format, options.game, std::str::from_utf8(input)) {
            (None, Some(game), Ok(text)) => match self.find_pack(game, text).await? {
                Some(found) => {
                    pack = self
                        .download_pack(game, &found, options.pack_version)
                        .await?;
                    &pack[..]
                }
                None => input,
            },
            _ => input,
        };
        let format = match options.format {
            Some(id) => self.format(id)?,
            None => self
                .formats()
                .find(|f| f.detect(input))
                .ok_or(Error::UnrecognizedImport)?,
        };
        let registry = self.registry();
        let explicit = match options.game {
            Some(id) => {
                let game = &registry.game(id)?.value;
                if !format.supports(game) {
                    return Err(Error::invalid(tr!(
                        "cant-import-from",
                        game = game.name.as_str(),
                        format = format.id()
                    )));
                }
                Some(game)
            }
            None => None,
        };
        let game = explicit.or_else(|| {
            let mut supported = registry
                .games()
                .map(|e| &e.value)
                .filter(|g| format.supports(g));
            match (supported.next(), supported.next()) {
                (Some(only), None) => Some(only),
                _ => None,
            }
        });

        let scratch = self.import_scratch();
        if scratch.exists() {
            fs::remove_dir_all(&scratch).at(&scratch)?;
        }
        fs::create_dir_all(&scratch).at(&scratch)?;
        let mut ctx = self.format_context(game, &scratch);
        if let (Some(game), Some(env)) = (game, options.env) {
            let mut picks = BTreeMap::new();
            for (axis, value) in env {
                picks.insert(axis.clone(), game.env.check(axis, value)?);
            }
            ctx.env = Some(GameEnv::from_picks(&game.env.picks(&picks)));
        }
        let result = match format.import(&ctx, input).await {
            Ok(shared) => self.save_import(shared, format.id(), game, explicit.is_some(), options),
            Err(e) => Err(e),
        };
        let _ = fs::remove_dir_all(&scratch);
        result
    }

    fn save_import(
        &self,
        mut shared: SharedProfile,
        format: &str,
        game: Option<&GameDef>,
        explicit_game: bool,
        options: &ImportOptions<'_>,
    ) -> Result<Imported> {
        let game = match (shared.game.take(), game) {
            (Some(theirs), Some(ours)) if explicit_game && theirs != ours.id => {
                return Err(Error::invalid(tr!(
                    "import-other-game",
                    theirs = theirs.to_string(),
                    game = ours.id.as_str()
                )));
            }
            (Some(theirs), _) => theirs,
            (None, Some(ours)) => ours.id.clone(),
            (None, None) => {
                return Err(Error::invalid(tr!("import-unknown-game")));
            }
        };
        self.registry().game(&game)?;
        if let Some(m) = shared.mods.iter().find(|m| !self.has_source(&m.source)) {
            return Err(Error::UnknownSource(m.source.clone()));
        }
        if let Some(lock) = &shared.lock {
            if lock.schema > LOCK_SCHEMA {
                return Err(Error::invalid(tr!(
                    "import-lock-schema",
                    found = lock.schema,
                    supported = LOCK_SCHEMA
                )));
            }
            if lock.game.id != game {
                return Err(Error::invalid(tr!(
                    "import-lock-other-game",
                    theirs = lock.game.id.as_str(),
                    game = game.to_string()
                )));
            }
        }

        let name = match options.name {
            Some(name) => profile_name(name)?,
            None => profile_name_from(shared.name.as_deref().unwrap_or("imported")),
        };
        let profiles = self.profiles()?;
        let same_id = shared
            .id
            .and_then(|id| profiles.iter().find(|(r, _)| r.uuid == id));
        let same_label = profiles.iter().find(|(_, p)| p.is_named(&game, &name));
        let target = if options.replace {
            same_id.or(same_label)
        } else if let Some((_, existing)) = same_label {
            return Err(import_clash(
                tr!("import-name-taken", profile = existing.label()),
                tr!("import-name-taken-title", profile = existing.name.as_str()),
                tr!("import-name-taken-detail", profile = existing.name.as_str()),
                existing,
                &profiles,
            ));
        } else if let Some((_, existing)) = same_id.filter(|_| options.name.is_none()) {
            return Err(import_clash(
                tr!("import-already-here", profile = existing.label()),
                tr!(
                    "import-already-here-title",
                    profile = existing.name.as_str()
                ),
                tr!(
                    "import-already-here-detail",
                    profile = existing.name.as_str()
                ),
                existing,
                &profiles,
            ));
        } else {
            None
        };

        let (profile_ref, mut profile) = match target {
            Some((r, existing)) => {
                if existing.game != game {
                    return Err(Error::invalid(tr!(
                        "import-replace-other-game",
                        profile = existing.label(),
                        theirs = existing.game.as_str(),
                        game = game.to_string()
                    )));
                }
                (r.clone(), existing.clone())
            }
            None => {
                let mut profile = Profile::new(&game, &name);
                // A copy of a profile that's already here needs its own id.
                if let Some(id) = shared.id.filter(|_| same_id.is_none()) {
                    profile.id = id;
                }
                (profile.reference(), profile)
            }
        };

        // Local mods come along as files, which go straight into the store.
        if let Some(lock) = &mut shared.lock {
            // Exports from before local mods had ids of their own used their
            // paths, which are no use here.
            local::portable_ids(&mut shared.mods, lock);
            for locked in &lock.mods {
                if !matches!(locked.artifact, ArtifactLocation::Local { .. })
                    || self.store.contains(&locked.hash, locked.format)
                {
                    continue;
                }
                let Some(bundled) = shared.bundled.get(&locked.hash) else {
                    continue;
                };
                let hash = self.store.ingest_path(&bundled.path, locked.format)?;
                if hash != locked.hash {
                    return Err(Error::invalid(tr!(
                        "import-file-not-locked",
                        name = locked.name.as_str()
                    )));
                }
            }
        }

        // Local mods a format brings along with no lockfile (a modpack's
        // own files, say) are locked here, to the files that came with them,
        // since nothing else could lock them.
        let unlocked: Vec<LockedMod> = shared
            .mods
            .iter()
            .filter(|m| m.source == LOCAL)
            .filter(|m| {
                let key = mod_key(&m.source, &m.id);
                !shared
                    .lock
                    .iter()
                    .flat_map(|l| &l.mods)
                    .any(|l| l.has_key(&key))
            })
            .filter_map(|m| {
                let hash: ContentHash = m.id.parse().ok()?;
                Some((m, hash, shared.bundled.get(&hash)?))
            })
            .map(|(m, hash, bundled)| {
                let format = bundled
                    .format
                    .unwrap_or_else(|| ArtifactFormat::of_path(&bundled.path));
                if self.store.ingest_path(&bundled.path, format)? != hash {
                    return Err(Error::invalid(tr!(
                        "import-files-not-added",
                        name = m.name.as_str()
                    )));
                }
                Ok(LockedMod {
                    name: m.name.clone(),
                    source: LOCAL.to_owned(),
                    id: m.id.clone(),
                    requested: None,
                    version: None,
                    hash,
                    format,
                    artifact: ArtifactLocation::Local {
                        name: bundled.name.clone(),
                    },
                    dependencies: Vec::new(),
                    replaced: Default::default(),
                    without: Vec::new(),
                    added: Vec::new(),
                    requires: Default::default(),
                    soft_dependencies: Vec::new(),
                    incompatible: Default::default(),
                    game_versions: None,
                    env: Default::default(),
                    kind: None,
                })
            })
            .collect::<Result<_>>()?;
        if !unlocked.is_empty() {
            let lock = shared.lock.get_or_insert_with(|| Lockfile {
                schema: LOCK_SCHEMA,
                game: LockedGame {
                    id: game.clone(),
                    env: Default::default(),
                },
                mods: Vec::new(),
            });
            lock.mods.extend(unlocked);
        }

        if let Some(files) = &shared.starting_files {
            profile.starting_files =
                Some(self.store.ingest_path(&files.path, ArtifactFormat::Dir)?);
        }
        profile.mods = dedupe_names(shared.mods);
        if let Some(tags) = shared.hidden_tags {
            profile.hidden_tags = tags;
        }
        if let Some(tags) = shared.shown_tags {
            profile.shown_tags = tags;
        }
        if let Some(folders) = shared.folders {
            profile.folders = folders;
        }
        if let Some(config) = shared.config {
            profile.config = config;
        }
        match (shared.env, options.env) {
            (Some(env), _) => profile.env = env,
            (None, Some(env)) => {
                let registry = self.registry();
                let def = &registry.game(&game)?.value;
                for (axis, value) in env {
                    profile
                        .env
                        .insert(axis.clone(), def.env.check(axis, value)?);
                }
            }
            (None, None) => {}
        }
        if let Some(channel) = shared.channel {
            profile.channel = channel;
        }
        if let Some(ext) = shared.ext {
            profile.ext = ext;
        }
        self.save_profile(&profile_ref, &profile)?;
        if let Some(lock) = &shared.lock {
            self.save_lock(&profile_ref, lock)?;
        }
        Ok(Imported {
            label: profile.label(),
            profile: profile_ref,
            format: format.to_owned(),
            mods: profile.mods.len(),
            replaced: target.is_some(),
        })
    }

    /// Where formats unpack imports. It's under `data` so bundled files can
    /// be renamed into a profile rather than copied.
    fn import_scratch(&self) -> PathBuf {
        self.paths.data.join("import.tmp")
    }

    // Deploying

    /// Where `profile`'s mods are deployed to: its instance if it uses one
    /// (see [`Patchwork::uses_instance`]), otherwise the game's folder.
    pub fn deploy_target(&self, profile: &Profile) -> Result<DeployTarget> {
        Ok(if self.uses_instance(profile)? {
            DeployTarget::Instance {
                game: profile.game.clone(),
                profile: profile.reference(),
            }
        } else {
            DeployTarget::Game(profile.game.clone())
        })
    }

    /// The directory mods for `target` go in, if it's been set up: its
    /// `game` root. Instances are always set up, though their folder is
    /// only made when something's first deployed to it.
    pub fn target_root(&self, target: &DeployTarget) -> Result<Option<PathBuf>> {
        match target {
            DeployTarget::Game(game) => Ok(self.game_install(game)?.map(|i| i.path)),
            DeployTarget::Instance { profile, .. } => Ok(Some(self.instance_dir(profile))),
        }
    }

    /// Every folder mods for `target` can go in that could be found, if
    /// it's been set up.
    pub fn target_roots(&self, target: &DeployTarget) -> Result<Option<Roots>> {
        Ok(self.resolve_roots(target)?.map(|roots| roots.roots()))
    }

    /// Where each of `target`'s roots is, or why it couldn't be found, and
    /// what may go in it. `None` until it's been set up.
    pub fn resolve_roots(&self, target: &DeployTarget) -> Result<Option<ResolvedRoots>> {
        let game = target.game();
        let install = match target {
            DeployTarget::Game(_) => self.game_install(game)?,
            // The game's other roots are wherever they are for the install,
            // if there is one.
            DeployTarget::Instance { profile, .. } => {
                let path = self.instance_dir(profile);
                Some(match self.game_install(game)? {
                    Some(install) => GameInstall { path, ..install },
                    None => GameInstall::new(path),
                })
            }
        };
        let Some(install) = install else {
            return Ok(None);
        };
        let registry = self.registry();
        Ok(Some(resolve_roots(&registry.game(game)?.value, &install)))
    }

    pub fn deploy_state(&self, target: &DeployTarget) -> Result<DeployState> {
        let path = self.deploy_state_file(target);
        // A game with many files deployed has a big state, and showing a
        // profile reads it several times, so it's only parsed again once
        // the file's been replaced (it's always written whole; see
        // `fsutil::atomic_write`).
        let states = || self.deploy_states.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(stamp) = fsutil::FileStamp::of(&path) {
            if let Some((seen, state)) = states().get(&path)
                && *seen == stamp
            {
                return Ok(DeployState::clone(state));
            }
            if let Some(state) = fsutil::read_json::<DeployState>(&path)? {
                // stamped before reading, so a write meanwhile reads again
                states().insert(path, (stamp, Arc::new(state.clone())));
                return Ok(state);
            }
        } else if let Some(state) = fsutil::read_json(&path)? {
            // there, but it can't be looked at: reading it says why
            return Ok(state);
        }
        let roots = self.target_roots(target)?;
        let roots = roots.unwrap_or_else(|| Roots::game(Path::new("")));
        Ok(DeployState::empty(target.game(), &roots))
    }

    fn deploy_state_file(&self, target: &DeployTarget) -> PathBuf {
        self.paths
            .deployments()
            .join(format!("{}.json", target.key()))
    }

    /// Locks the profile if needed and works out what deploying it would
    /// change, without changing anything.
    pub async fn plan_deploy(&self, profile: &ProfileRef) -> Result<DeployPlan> {
        self.plan_deploy_checked(profile, Check::Quick, &Cancel::never())
            .await
    }

    /// Like [`Patchwork::plan_deploy`], checking that files already
    /// deployed are still as they were as closely as `check` says, so any
    /// that aren't are put back. Stops with [`Error::Cancelled`] between
    /// steps, or while downloading, once `cancel` is cancelled; nothing in
    /// the game has changed by then.
    pub async fn plan_deploy_checked(
        &self,
        profile: &ProfileRef,
        check: Check,
        cancel: &Cancel,
    ) -> Result<DeployPlan> {
        let lock = cancel.guard(self.lock(profile, false)).await?;
        cancel.check()?;
        self.not_while_running(&self.deploy_target(&self.load_profile(profile)?)?)?;
        // Whatever's deployed now is about to be replaced, so the settings
        // the game changed in its config files are kept first.
        self.read_back_config(&self.deploy_target(&self.load_profile(profile)?)?)?;
        // which deploying would put back
        self.check_in_game(profile)?;
        let loaded = self.load_profile(profile)?;
        let registry = self.registry();
        let entry = registry.game(&loaded.game)?;
        let game = &entry.value;
        let target = self.deploy_target(&loaded)?;
        let Some(resolved) = self.resolve_roots(&target)? else {
            return Err(not_installed(game));
        };
        let roots = resolved.roots();
        let root = roots.game_path().to_owned();
        // what the game needs in its own folder (Everest, say), which a
        // profile with an instance of its own doesn't use
        if let DeployTarget::Game(_) = target {
            self.check_game_setups(game, &root, &game.env.picks(&loaded.env))?;
        }
        let deployer = self.deployer(&game.deployer.kind)?;
        let (config, link, overrides) = self.deploy_config(game)?;

        let ctx = DeployContext {
            game,
            config: &config,
            registry: &registry,
        };
        let mut prev = self.deploy_state(&target)?;
        if prev.files.is_empty() {
            prev = DeployState::empty(&loaded.game, &roots);
        } else if let Some((moved, was)) = prev.moved_root(&roots) {
            let was = was.display().to_string();
            let game = game.name.as_str();
            let (message, why) = match roots.get(&moved) {
                Some(now) => {
                    let now = now.display().to_string();
                    (
                        tr!(
                            "root-moved",
                            path = was.as_str(),
                            game = game,
                            now = now.as_str()
                        ),
                        tr!(
                            "root-moved-why",
                            path = was.as_str(),
                            game = game,
                            now = now
                        ),
                    )
                }
                None => (
                    tr!("root-gone", path = was.as_str(), game = game),
                    tr!("root-gone-why", path = was, game = game),
                ),
            };
            return Err(self.undeploy_first(&target, message, &why)?);
        } else {
            prev.set_roots(&roots);
        }

        let order = deploy_order(&loaded, &lock);
        let fingerprint = deployer.fingerprint(&ctx, &GameFiles::new(&root, &prev))?;
        let inputs = deploy_inputs(
            profile,
            &registry,
            entry.hash,
            &overrides,
            &roots,
            &order,
            &loaded,
            &self.extensions_on(game),
            fingerprint,
        );
        let (mods, installer_warnings) =
            self.installed(&loaded, game, Some(&GameFiles::new(&root, &prev)), &order)?;
        cancel.check()?;

        let env = GameEnv::for_profile(game, Some(&root), &loaded).unwrap_or_default();
        let desired = deployer.plan(&ctx, &mods)?;
        let mut placements =
            deploy::resolve(deployer.kind(), desired.placements, &mods, None, &resolved)?;
        let mut warnings = installer_warnings;
        warnings.extend(desired.warnings);
        for issue in self.incompatible(&loaded, &lock, &env)? {
            warnings.push(issue.message);
        }
        for issue in self.incompatible_mods(&loaded, &lock) {
            warnings.push(issue.message);
        }
        let files = GameFiles::new(&root, &prev);
        let lists = self.make_lists(&loaded, &ctx, &files, &mods)?;
        let no_fixes = |_: &[String]| Vec::new();
        let found = self.found_issues(
            game,
            &loaded.not_needed,
            Some(&env),
            &files,
            &lists,
            &mods,
            &no_fixes,
        );
        for issue in found {
            warnings.push(issue.message);
        }
        if deployer.builds(&ctx) {
            cancel.check()?;
            let (built, built_warnings) = self.build(
                deployer, &ctx, &target, inputs.all, &prev, &mods, &resolved, &lists, cancel,
            )?;
            placements.extend(built);
            warnings.extend(built_warnings);
            cancel.check()?;
        }
        self.place_config(
            &loaded,
            &ctx,
            &target,
            inputs.all,
            &prev,
            &resolved,
            &mut placements,
            &mut warnings,
        )?;
        let mut plan = deploy::plan(
            target,
            &prev,
            placements,
            warnings,
            Some(profile.to_string()),
            link,
            check,
        )?;
        plan.inputs = Some(inputs.all);
        plan.profile_inputs = Some(inputs.profile);
        plan.env = Some(env);
        // mods the game would load along with these, which aren't the
        // profile's
        let placing = plan.ops.iter().filter_map(|op| match op {
            DeployOp::Place { dst, .. } | DeployOp::Backup { dst } => Some(dst),
            DeployOp::Remove { .. } => None,
        });
        let ours = prev.files.keys().chain(placing);
        let strays = self.strays_in(&plan.target, &plan.roots, ours)?;
        if !strays.is_empty() {
            return Err(self.strays_blocker(&loaded.game, &strays)?);
        }
        Ok(plan)
    }

    /// Whether deploying `profile` would change anything, worked out from
    /// what was recorded at the last deploy rather than a whole plan, so
    /// it's cheap and never touches the network.
    ///
    /// A change to the profile that might change what's deployed
    /// (enabling, reordering or updating mods, say) makes it
    /// [`DeployStatus::Stale`], even when the files would come out the same.
    /// So does the game changing, as far as [`GameEnv`] can tell, and
    /// deployed files changing or going missing, as far as a
    /// [`Check::Quick`] can tell, or the deployer's fingerprint of the
    /// game's files. A change to patchwork or the registry alone makes it
    /// [`DeployStatus::Unchecked`] instead, for
    /// [`Patchwork::check_deployed`] to settle.
    pub fn deploy_status(&self, profile: &ProfileRef) -> Result<DeployStatus> {
        let loaded = self.load_profile(profile)?;
        let target = self.deploy_target(&loaded)?;
        let state = self.deploy_state(&target)?;
        match state.profile.as_deref() {
            None => return Ok(DeployStatus::NotDeployed),
            Some(p) if p != profile.to_string() => return Ok(DeployStatus::OtherProfile),
            Some(_) => {}
        }
        // synced settings the game changed, which deploying puts back
        if !self.changed_in_game(profile)?.is_empty() {
            return Ok(DeployStatus::Stale);
        }
        let (Some(recorded), Some(lock), Some(roots)) = (
            state.inputs,
            self.load_lock(profile)?,
            self.target_roots(&target)?,
        ) else {
            return Ok(DeployStatus::Stale);
        };
        // Deploying would lock again first, so a mod that isn't locked the
        // way the profile asks could deploy as something else.
        let registry = self.registry();
        let entry = registry.game(&loaded.game)?;
        let game = &entry.value;
        let locked =
            lock.game.env == game.env.picks(&loaded.env) && not_locked(&loaded, &lock).is_empty();
        if !locked {
            return Ok(DeployStatus::Stale);
        }
        let deployer = self.deployer(&game.deployer.kind)?;
        let (config, _, overrides) = self.deploy_config(game)?;
        let ctx = DeployContext {
            game,
            config: &config,
            registry: &registry,
        };
        let root = roots.game_path();
        let fingerprint = deployer.fingerprint(&ctx, &GameFiles::new(root, &state))?;
        let order = deploy_order(&loaded, &lock);
        let inputs = deploy_inputs(
            profile,
            &registry,
            entry.hash,
            &overrides,
            &roots,
            &order,
            &loaded,
            &self.extensions_on(game),
            fingerprint,
        );
        // Not part of the inputs, so that deploys from before it was
        // recorded don't all look stale.
        let same_game = state.env.as_ref().is_none_or(|env| {
            Some(env) == GameEnv::for_profile(game, Some(root), &loaded).as_ref()
        });
        if !same_game || !deploy::check_files(&state, Check::Quick)?.is_empty() {
            return Ok(DeployStatus::Stale);
        }
        Ok(if inputs.all == recorded {
            DeployStatus::Deployed
        } else if state.profile_inputs == Some(inputs.profile) {
            DeployStatus::Unchecked
        } else {
            DeployStatus::Stale
        })
    }

    /// [`Patchwork::deploy_status`], with [`DeployStatus::Unchecked`]
    /// settled: it works out what deploying would do and, if that's
    /// nothing, records that what's deployed is current, without touching
    /// the game, so it's [`DeployStatus::Deployed`]. Otherwise, or if it
    /// can't tell (the game's running, say, or there's something to sort
    /// out first, which deploying will raise), it's
    /// [`DeployStatus::Stale`].
    ///
    /// Working it out locks the profile like deploying does, which can use
    /// the network, and keeps settings the game changed in its config
    /// files.
    pub async fn check_deployed(
        &self,
        profile: &ProfileRef,
        cancel: &Cancel,
    ) -> Result<DeployStatus> {
        let status = self.deploy_status(profile)?;
        if status != DeployStatus::Unchecked {
            return Ok(status);
        }
        let target = self.deploy_target(&self.load_profile(profile)?)?;
        let before = self.deploy_state(&target)?;
        let plan = match self
            .plan_deploy_checked(profile, Check::Quick, cancel)
            .await
        {
            Ok(plan) => plan,
            Err(Error::Cancelled) => return Err(Error::Cancelled),
            Err(_) => return Ok(DeployStatus::Stale),
        };
        if !plan.is_noop() {
            return Ok(DeployStatus::Stale);
        }
        let mut state = self.deploy_state(&plan.target)?;
        // something deployed meanwhile
        if state.inputs != before.inputs || state.profile != before.profile {
            return self.deploy_status(profile);
        }
        state.inputs = plan.inputs;
        state.profile_inputs = plan.profile_inputs;
        state.env = plan.env.clone();
        fsutil::write_json(&self.deploy_state_file(&plan.target), &state)?;
        // in case locking again changed the lockfile, which deploying
        // would have recorded too
        self.save_deployed(profile, true)?;
        self.deploy_status(profile)
    }

    /// `locked`'s files as they're packed, from the store, with the kind
    /// `loaded` says it is if it says (see [`ProfileMod::kind`]).
    /// A mod that isn't in the store (say, a profile synced from another
    /// PC that hasn't been downloaded here) is a blocker that downloads it,
    /// or gets a local mod's file from the other PC.
    fn packed(&self, loaded: &Profile, locked: &LockedMod) -> Result<InstalledMod> {
        let here = self.store.contains(&locked.hash, locked.format)
            || self.store.unpacked(&locked.hash, locked.format).is_some();
        if !here {
            if self.local_elsewhere(&locked.source, &locked.id)? {
                return Err(local::not_here(&locked.name));
            }
            return Err(not_downloaded(&locked.name, &loaded.label()));
        }
        let files = self
            .store
            .files(&locked.hash, locked.format, &locked.artifact.file_name())?;
        Ok(InstalledMod {
            name: locked.name.clone(),
            source: locked.source.clone(),
            id: locked.id.clone(),
            version: locked.version.clone(),
            hash: locked.hash,
            files,
            kind: kind_of(loaded, locked).map(str::to_owned),
            ext: Default::default(),
        })
    }

    /// The files that more than one of `profile`'s enabled mods provide,
    /// and whose copy of each deploying would use. Like
    /// [`Patchwork::list`], only mods that have been locked count, so
    /// this never touches the network.
    pub fn conflicts(&self, profile: &ProfileRef) -> Result<Conflicts> {
        let loaded = self.load_profile(profile)?;
        let Some(lock) = self.load_lock(profile)? else {
            return Ok(Conflicts::default());
        };
        let registry = self.registry();
        let game = &registry.game(&loaded.game)?.value;
        let deployer = self.deployer(&game.deployer.kind)?;
        let (config, _, _) = self.deploy_config(game)?;
        let ctx = DeployContext {
            game,
            config: &config,
            registry: &registry,
        };
        let target = self.deploy_target(&loaded)?;
        let root = self.target_root(&target)?;
        let state = self.deploy_state(&target)?;
        let files = root.as_deref().map(|root| GameFiles::new(root, &state));
        let (mods, _) =
            self.installed(&loaded, game, files.as_ref(), &deploy_order(&loaded, &lock))?;
        let desired = deployer.plan(&ctx, &mods)?;
        Ok(conflicts::find(&mods, &desired.placements))
    }

    /// Works out how to remove everything patchwork deployed to `target`,
    /// unless the game's running there.
    pub fn plan_undeploy(&self, target: &DeployTarget) -> Result<DeployPlan> {
        self.not_while_running(target)?;
        self.read_back_config(target)?;
        let registry = self.registry();
        let (_, link, _) = self.deploy_config(&registry.game(target.game())?.value)?;
        let prev = self.deploy_state(target)?;
        deploy::plan(
            target.clone(),
            &prev,
            Vec::new(),
            Vec::new(),
            None,
            link,
            Check::Quick,
        )
    }

    pub fn apply(&self, plan: &DeployPlan) -> Result<DeployState> {
        self.apply_cancellable(plan, &Cancel::never())
    }

    /// Like [`Patchwork::apply`], stopping with [`Error::Cancelled`] before
    /// the next file once `cancel` is cancelled. What was done by then is
    /// recorded like any deploy that failed partway, so deploying again
    /// finishes it and undeploying takes it back out.
    pub fn apply_cancellable(&self, plan: &DeployPlan, cancel: &Cancel) -> Result<DeployState> {
        let target = &plan.target;
        let mut state = self.deploy_state(target)?;
        // What was in the game's folder before, if it's still the same
        // folder; see `crate::capture`. Undeploying forgets it.
        // Kept over the undeploy after a play too, as the next play's.
        let previous = state.baseline.take().filter(|_| {
            (plan.profile.is_some() || plan.after_play) && state.root == plan.roots.game_path()
        });
        // What the undeploy after a play keeps, for the next play to reuse.
        let kept_build = state.inputs.filter(|_| plan.after_play);
        let play = state
            .play
            .take()
            .filter(|_| state.profile == plan.profile || plan.after_play);
        if state.files.is_empty() {
            state = DeployState::empty(target.game(), &plan.roots);
        }
        if let DeployTarget::Instance { profile, .. } = target
            && plan.profile.is_some()
        {
            let dir = self.instance_dir(profile);
            fs::create_dir_all(&dir).at(&dir)?;
        }
        let backups = self.paths.backups().join(target.key());
        let result = deploy::apply(plan, &mut state, &backups, self.reporter.as_ref(), cancel);
        // A new instance starts off with the profile's starting files,
        // before what's in it is recorded, so they're not taken for what a
        // tool wrote.
        if result.is_ok()
            && plan.profile.is_some()
            && let DeployTarget::Instance { profile, .. } = target
            && let Err(e) = self.seed_instance(profile, plan.roots.game_path())
        {
            self.reporter.report(Event::Warning(tr!(
                "starting-files-not-copied",
                error = e.to_string()
            )));
        }
        // What's in it now, so what tools write there later can be told
        // apart from it. What's deployed is left out, so that has to have
        // finished.
        state.baseline = previous.clone();
        if result.is_ok() && plan.profile.is_some() {
            match self.capture_baseline(target.game(), &state, previous.as_ref()) {
                Ok(baseline) => state.baseline = baseline,
                Err(e) => self.reporter.report(Event::Warning(format!(
                    "couldn't record what's in the game's folder, so files tools write there might not be found: {e}"
                ))),
            }
        }
        state.play = if plan.for_play {
            Some(PlayDeploy::now())
        } else if plan.automatic && !plan.after_play {
            // kept up to date in the background, which doesn't make it a
            // deploy by hand
            play
        } else if plan.after_play && result.is_err() {
            // tried again next time
            play
        } else {
            None
        };
        // Saved even on failure, so whatever did get deployed can be undone.
        fsutil::write_json(&self.deploy_state_file(target), &state)?;
        self.prune_generated(target, &state, plan.inputs.or(kept_build));
        result?;
        if let Some(profile) = plan.profile.as_deref() {
            let profile = profile.parse()?;
            self.save_deployed(&profile, plan.automatic)?;
            // the profile's values for synced settings are back
            self.put_back_in_game(&profile, None)?;
            if !plan.automatic {
                self.deployed_by_hand(&profile)?;
            }
        }
        Ok(state)
    }

    /// Runs `deployer`'s build for a deploy with these `inputs`, or reuses
    /// what an earlier build with the same inputs made. Returns the build's
    /// placements, resolved, and its warnings.
    #[allow(clippy::too_many_arguments)]
    fn build(
        &self,
        deployer: &dyn Deployer,
        ctx: &DeployContext<'_>,
        target: &DeployTarget,
        inputs: ContentHash,
        prev: &DeployState,
        mods: &[InstalledMod],
        roots: &ResolvedRoots,
        lists: &[List],
        cancel: &Cancel,
    ) -> Result<(Vec<Resolved>, Vec<String>)> {
        let dir = self.paths.generated().join(target.key());
        let out = dir.join(inputs.to_string());
        let record = dir.join(format!("{inputs}.json"));
        // Anything wrong with an earlier build (a record from an older
        // version, or files that have since been deleted) just means
        // building again.
        if let Ok(Some(built)) = fsutil::read_json::<DesiredState>(&record)
            && let Ok(placements) =
                deploy::resolve(deployer.kind(), built.placements, mods, Some(&out), roots)
        {
            return Ok((placements, built.warnings));
        }
        // Left over from a build that didn't finish.
        if out.exists() {
            fs::remove_dir_all(&out).at(&out)?;
        }
        fs::create_dir_all(&out).at(&out)?;
        let cache = self.paths.deployer_cache(deployer.kind());
        fs::create_dir_all(&cache).at(&cache)?;
        let build = BuildContext {
            game: GameFiles::new(&prev.root, prev),
            out: &out,
            cache: &cache,
            reporter: self.reporter.as_ref(),
            lists,
            cancel,
        };
        let built = match deployer.build(ctx, &build, mods) {
            // However it stopped, it stopped because it was called off, and
            // what it made may not be whole.
            _ if cancel.is_cancelled() => {
                let _ = fs::remove_dir_all(&out);
                return Err(Error::Cancelled);
            }
            Ok(built) => built,
            Err(e) => {
                let _ = fs::remove_dir_all(&out);
                return Err(e);
            }
        };
        let placements = match deploy::resolve(
            deployer.kind(),
            built.placements.clone(),
            mods,
            Some(&out),
            roots,
        ) {
            Ok(placements) => placements,
            Err(e) => {
                let _ = fs::remove_dir_all(&out);
                return Err(e);
            }
        };
        fsutil::write_json(&record, &built)?;
        Ok((placements, built.warnings))
    }

    /// Deletes built files for `target` that nothing deployed comes from,
    /// keeping those for `keep` (the deploy just applied) for next time.
    fn prune_generated(
        &self,
        target: &DeployTarget,
        state: &DeployState,
        keep: Option<ContentHash>,
    ) {
        let dir = self.paths.generated().join(target.key());
        let Ok(entries) = fs::read_dir(&dir) else {
            return;
        };
        let keep = keep.map(|k| k.to_string());
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let build = name.strip_suffix(".json").unwrap_or(name);
            let out = dir.join(build);
            let used = keep.as_deref() == Some(build)
                || state.files.values().any(|f| f.src.starts_with(&out));
            if used {
                continue;
            }
            // Best effort: whatever's left is tried again next time.
            let _ = if path.is_dir() {
                fs::remove_dir_all(&path)
            } else {
                fs::remove_file(&path)
            };
        }
        // Config files (see `config.rs`), a folder for each deploy's and
        // each copy read back from the game.
        let config = dir.join("config");
        for entry in fs::read_dir(&config).into_iter().flatten().flatten() {
            let path = entry.path();
            let used = keep.as_deref() == path.file_name().and_then(|n| n.to_str())
                || state.files.values().any(|f| f.src.starts_with(&path));
            if !used {
                let _ = fs::remove_dir_all(&path);
            }
        }
    }
}

/// Where a profile stands against what's deployed to its
/// [`DeployTarget`], from [`Patchwork::deploy_status`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DeployStatus {
    /// Nothing's deployed to the target.
    NotDeployed,
    /// A different profile is deployed to the target.
    OtherProfile,
    /// This profile is deployed, but deploying again would change something,
    /// or the game has changed since (say, by updating).
    Stale,
    /// This profile is deployed and hasn't changed since, but patchwork or
    /// the registry has, so deploying again might
    /// change something or nothing; [`Patchwork::check_deployed`] finds
    /// out.
    Unchecked,
    /// This profile is deployed as it is now.
    Deployed,
}

/// The locked mods deploying `loaded` places, in load order.
/// Dependencies the profile turned off are left out, along with what only
/// they need.
/// The mods (as `<source>:<id>`) that `lock` doesn't have locked the way
/// `loaded` asks: enabled mods it doesn't have, or not at the version
/// they're pinned to, and dependencies that aren't at the version they're
/// pinned to, or still are at one they no longer are. It doesn't look at
/// the env the lock was made for.
fn not_locked(loaded: &Profile, lock: &Lockfile) -> Vec<String> {
    let mods = loaded
        .mods
        .iter()
        .filter(|m| m.enabled)
        .filter(|m| {
            !lock
                .mods
                .iter()
                .any(|l| l.source == m.source && l.id == m.id && l.requested == m.version)
        })
        .map(|m| mod_key(&m.source, &m.id));
    let dependencies = lock
        .mods
        .iter()
        .filter(|l| {
            !loaded
                .mods
                .iter()
                .any(|m| l.has_key(&mod_key(&m.source, &m.id)))
                && l.requested.as_deref() != loaded.dependency_version(&l.key())
        })
        .map(LockedMod::key);
    mods.chain(dependencies).collect()
}

fn deploy_order<'a>(loaded: &Profile, lock: &'a Lockfile) -> Vec<&'a LockedMod> {
    let by_key: HashMap<String, &LockedMod> = lock
        .mods
        .iter()
        .map(|m| (m.key(), m))
        .filter(|(key, _)| !loaded.dependency_disabled(key))
        .collect();
    let mut order = Vec::new();
    let mut visited = HashSet::new();
    for m in order::load_order(&loaded.mods)
        .into_iter()
        .filter(|m| m.enabled)
    {
        visit(
            &mod_key(&m.source, &m.id),
            &by_key,
            &mut visited,
            &mut order,
        );
    }
    order
}

/// For each mod in `loaded`'s lockfile, the names of the profile's enabled
/// mods that bring it in, in load order: the mods that need it, directly
/// or through other dependencies. A mod doesn't bring itself in, and
/// dependencies the profile turned off bring nothing in.
fn brought_in_by(loaded: &Profile, lock: &Lockfile) -> HashMap<String, Vec<String>> {
    let by_key: HashMap<String, &LockedMod> = lock.mods.iter().map(|m| (m.key(), m)).collect();
    let mut brought: HashMap<String, Vec<String>> = HashMap::new();
    for m in order::load_order(&loaded.mods)
        .into_iter()
        .filter(|m| m.enabled)
    {
        let own = mod_key(&m.source, &m.id);
        let mut seen = HashSet::from([own.clone()]);
        let mut stack: Vec<String> = by_key
            .get(&own)
            .map(|l| l.dependencies.clone())
            .unwrap_or_default();
        while let Some(key) = stack.pop() {
            if !seen.insert(key.clone()) || loaded.dependency_disabled(&key) {
                continue;
            }
            if let Some(locked) = by_key.get(&key) {
                stack.extend(locked.dependencies.iter().cloned());
            }
            brought.entry(key).or_default().push(m.name.clone());
        }
    }
    brought
}

/// The ways out of `sides` (locked mods of `loaded`) not working together,
/// first one first: taking out each that's one of the profile's own mods,
/// or turning it off if it's a dependency, then taking out the mods that
/// bring in the dependencies. `brought_in` is from [`brought_in_by`].
fn clash_fixes(
    loaded: &Profile,
    brought_in: &HashMap<String, Vec<String>>,
    sides: &[&LockedMod],
) -> Vec<Fix> {
    let mut fixes = Vec::new();
    let mut parents = Vec::new();
    for side in sides {
        if loaded
            .mods
            .iter()
            .any(|p| side.has_key(&mod_key(&p.source, &p.id)))
        {
            fixes.push(Fix::RemoveMods {
                names: vec![side.name.clone()],
            });
            continue;
        }
        fixes.push(Fix::DisableDependency {
            key: side.key(),
            name: side.name.clone(),
        });
        if let Some(by) = brought_in.get(&side.key()) {
            parents.push(Fix::RemoveMods { names: by.clone() });
        }
    }
    for fix in parents {
        if !fixes.contains(&fix) {
            fixes.push(fix);
        }
    }
    fixes
}

/// A notice for each dependency `loaded` turned off that its enabled mods
/// still need, offering to turn it back on.
fn dependencies_off(loaded: &Profile, lock: &Lockfile) -> Vec<Issue> {
    if loaded.disabled_dependencies.is_empty() {
        return Vec::new();
    }
    // who'd bring it in if it were on
    let mut on = loaded.clone();
    on.disabled_dependencies.clear();
    let brought_in = brought_in_by(&on, lock);
    lock.mods
        .iter()
        .filter(|m| loaded.dependency_disabled(&m.key()))
        .filter_map(|m| {
            let by = brought_in.get(&m.key())?;
            Some(Issue::dependency_off(&m.key(), &m.name, by))
        })
        .collect()
}

/// The settings each source takes, by id.
/// Loads the registry without the games whose deployer this build doesn't
/// have, like Hitman when patchwork is built without the `smf` extension:
/// they couldn't be deployed, so they aren't offered.
fn load_registry(
    paths: &Paths,
    deployers: &BTreeMap<String, Arc<dyn Deployer>>,
) -> Result<Registry> {
    let mut registry = Registry::load(paths)?;
    registry.retain_games(|game| deployers.contains_key(&game.deployer.kind));
    Ok(registry)
}

fn source_specs(sources: &BTreeMap<String, Arc<dyn Source>>) -> BTreeMap<&str, Vec<SettingSpec>> {
    sources
        .iter()
        .map(|(id, s)| (id.as_str(), s.settings()))
        .filter(|(_, specs)| !specs.is_empty())
        .collect()
}

/// Where `def`'s roots are for `install` on this machine.
fn resolve_roots(def: &GameDef, install: &GameInstall) -> ResolvedRoots {
    if def.roots.is_empty() {
        return ResolvedRoots::game(&install.path);
    }
    let os = Os::current();
    let prefix = match (&install.prefix, os) {
        (Some(prefix), _) => Some(prefix.clone()),
        (None, Os::Windows) => None,
        (None, _) => locate::wine_prefix(def, &install.path),
    };
    // A prefix the user set says it runs in Wine, even if it doesn't look
    // like a Windows build.
    let wine = os != Os::Windows && (install.prefix.is_some() || windows_build(def, &install.path));
    // what to do about roots in a prefix it hasn't got
    let no_prefix = (os != Os::Windows && prefix.is_none()).then(|| {
        if locate::in_steam_library(&install.path) {
            launch::start_from_steam(Some(&def.name), "prefix")
        } else {
            launch::no_prefix(def)
        }
    });
    ResolvedRoots::new(
        &def.id,
        &def.roots,
        &RootSetup {
            os,
            game: &install.path,
            host: &Folders::host(),
            prefix: prefix.as_deref(),
            wine,
            set: &install.roots,
        },
    )
    .when_no_prefix(no_prefix)
}

/// Whether the build of `def` in `install` is the Windows one: one of the
/// exes that mark it as the game is a Windows program. Games with native
/// builds as well list theirs too, so the one that's there says which.
fn windows_build(def: &GameDef, install: &Path) -> bool {
    def.detect.exe.iter().any(|exe| {
        Path::new(exe)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
            && install.join(exe).is_file()
    })
}

/// The error for a game that hasn't been set up, saying how to.
fn not_installed(game: &GameDef) -> Error {
    let name = game.name.as_str();
    let message = tr!("not-installed", game = name);
    let title = tr!("not-installed-title", game = name);
    match Locator::scan().find(game).as_slice() {
        [found] => Error::blocked(
            message,
            title,
            tr!(
                "not-installed-found",
                game = name,
                path = found.path.display().to_string()
            ),
            Fix::SetGamePath {
                game: game.id.clone(),
                path: found.path.clone(),
            },
        ),
        _ => Error::blocked(
            message,
            title,
            tr!("not-installed-detail", game = name),
            Fix::ChooseGamePath {
                game: game.id.clone(),
            },
        ),
    }
}

/// `path` made absolute, if it's a directory.
fn existing_dir(path: &Path) -> Result<PathBuf> {
    let path = path.canonicalize().at(path)?;
    if !path.is_dir() {
        return Err(Error::invalid(tr!(
            "not-a-folder",
            path = path.display().to_string()
        )));
    }
    Ok(path)
}

/// What sort of thing `locked` is: what `loaded` says (see
/// [`ProfileMod::kind`]), else what its source says.
fn kind_of<'a>(loaded: &'a Profile, locked: &'a LockedMod) -> Option<&'a str> {
    loaded
        .find(&locked.name)
        .and_then(|m| m.kind.as_deref())
        .or(locked.kind.as_deref())
}

/// What [`deploy_inputs`] comes to: a hash of everything a deploy depends
/// on ([`DeployPlan::inputs`]) and of the profile's own part of it
/// ([`DeployPlan::profile_inputs`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DeployInputs {
    all: ContentHash,
    profile: ContentHash,
}

/// Hashes [`DeployInputs`], each field into `all`, and the profile's own
/// into `profile` too.
struct InputsHasher {
    all: blake3::Hasher,
    profile: blake3::Hasher,
}

impl InputsHasher {
    fn put(hasher: &mut blake3::Hasher, bytes: &[u8]) {
        hasher.update(&(bytes.len() as u64).to_le_bytes());
        hasher.update(bytes);
    }

    /// Something patchwork, the registry or the game brings to a deploy.
    fn other(&mut self, bytes: &[u8]) {
        Self::put(&mut self.all, bytes);
    }

    /// Something of the profile's own.
    fn own(&mut self, bytes: &[u8]) {
        Self::put(&mut self.all, bytes);
        Self::put(&mut self.profile, bytes);
    }

    fn finish(&self) -> DeployInputs {
        DeployInputs {
            all: self.all.finalize().into(),
            profile: self.profile.finalize().into(),
        }
    }
}

/// Hashes everything a deploy depends on, for [`DeployPlan::inputs`], and
/// the profile's own part of it, for [`DeployPlan::profile_inputs`].
///
/// Deployers can read any registry data, so all of it is included rather
/// than only what this game uses. Patchwork's version stands in for changes
/// to the deployers themselves. Those and the game's definition aren't the
/// profile's own: a change to them alone often deploys the same files, so
/// [`Patchwork::deploy_status`] has it checked rather than calling the
/// deploy stale. The user's deployer settings and the deployer's
/// fingerprint of the game's files count as the profile's, since they're
/// changed to deploy differently, and a deployer gives one to say when
/// deploying again is needed.
#[allow(clippy::too_many_arguments)]
fn deploy_inputs(
    profile: &ProfileRef,
    registry: &Registry,
    game: ContentHash,
    deployer_settings: &toml::Table,
    roots: &Roots,
    order: &[&LockedMod],
    loaded: &Profile,
    ext_on: &[&str],
    fingerprint: Option<ContentHash>,
) -> DeployInputs {
    let mods = &loaded.mods;
    let mut h = InputsHasher {
        all: blake3::Hasher::new(),
        profile: blake3::Hasher::new(),
    };
    h.other(env!("CARGO_PKG_VERSION").as_bytes());
    h.own(profile.to_string().as_bytes());
    h.other(game.to_string().as_bytes());
    // Only when there are any, so deploys from before they existed don't
    // all look stale.
    if !deployer_settings.is_empty() {
        h.own(deployer_settings.to_string().as_bytes());
    }
    // The game root on its own, as it was before there were others, so
    // existing deploys don't all look stale.
    for (id, path) in roots.iter() {
        if !id.is_game() {
            h.own(id.as_str().as_bytes());
        }
        h.own(path.as_os_str().as_encoded_bytes());
    }
    // Only when there is one, so deploys from before fingerprints existed
    // don't all look stale.
    if let Some(fingerprint) = fingerprint {
        h.own(fingerprint.to_string().as_bytes());
    }
    for (kind, id, hash) in registry.data_hashes() {
        h.other(kind.as_bytes());
        h.other(id.as_bytes());
        h.other(hash.to_string().as_bytes());
    }
    for m in order {
        h.own(m.key().as_bytes());
        h.own(m.name.as_bytes());
        h.own(m.hash.to_string().as_bytes());
        h.own(format!("{:?}", m.format).as_bytes());
        h.own(m.artifact.file_name().as_bytes());
        // Only when the profile says, so deploys from before it could
        // don't all look stale (the source's is in the lockfile's hash).
        if let Some(kind) = loaded.find(&m.name).and_then(|p| p.kind.as_deref()) {
            h.own(b"kind");
            h.own(kind.as_bytes());
        }
    }
    // Only when there are any, so deploys from before they existed don't
    // all look stale.
    if !loaded.config.is_empty() {
        h.own(b"config");
        h.own(
            toml::Value::try_from(&loaded.config)
                .map(|v| v.to_string())
                .unwrap_or_default()
                .as_bytes(),
        );
    }
    // Only extensions that are on for the game, so state kept by one it
    // doesn't use any more can't make deploys stale, and only what they've
    // kept, like the picks.
    let deployed: Vec<&ProfileMod> = mods
        .iter()
        .filter(|m| order.iter().any(|o| o.name == m.name))
        .collect();
    for id in ext_on {
        if let Some(state) = loaded.ext.get(*id) {
            h.own(b"ext");
            h.own(id.as_bytes());
            h.own(state.to_string().as_bytes());
        }
        for m in &deployed {
            if let Some(state) = m.ext.get(*id) {
                h.own(b"mod-ext");
                h.own(m.name.as_bytes());
                h.own(id.as_bytes());
                h.own(state.to_string().as_bytes());
            }
        }
    }
    h.finish()
}

/// Tells the user that mod `name` lists `unsure` (by name) but its source
/// doesn't say whether it needs them.
/// Personal mods (see [`crate::personal`]) need newer versions of what
/// the shared profile has locked than it has, which they can't change.
fn personal_needs_newer(loaded: &Profile, unmet: &[&UnmetRequirement]) -> Error {
    let mut names: Vec<String> = unmet.iter().map(|u| u.name.clone()).collect();
    names.sort();
    names.dedup();
    let needs: Vec<String> = unmet.iter().map(|u| u.to_string()).collect();
    let label = loaded.label();
    Error::blocked(
        tr!(
            "personal-needs-newer",
            needs = needs.join("; "),
            profile = label.as_str()
        ),
        tr!("personal-needs-newer-title"),
        tr!(
            "personal-needs-newer-detail",
            needs = needs.join(". "),
            count = names.len(),
            name = names[0].as_str(),
            profile = label.as_str()
        ),
        Fix::RemoveMods { names },
    )
}

/// Depth-first, so dependencies come before the mods that need them.
fn visit<'a>(
    key: &str,
    by_key: &HashMap<String, &'a LockedMod>,
    visited: &mut HashSet<String>,
    order: &mut Vec<&'a LockedMod>,
) {
    let Some(locked) = by_key.get(key) else {
        return;
    };
    if !visited.insert(key.to_owned()) {
        return;
    }
    for dep in &locked.dependencies {
        visit(dep, by_key, visited, order);
    }
    order.push(locked);
}

mod accounts;
mod actions;
mod capture;
mod changed_folders;
mod checkpoint;
mod checks;
mod cleanup;
mod config;
mod copying;
mod extensions;
mod folders;
mod game_setup;
pub use game_setup::{GameSetupStatus, SetUp};
pub use migration::{
    GameUpdate, MigrationPlan, ModAction, ModMigration, Outcome as MigrationOutcome, Readiness,
    Replacement, ReplacementCheck,
};
mod history;
mod in_game;
mod instances;
mod keep;
mod lists;
mod local;
mod migration;
mod needed;
mod options;
mod personal;
mod play;
mod profiles;
mod provision;
mod relocate;
mod running;
mod sets;
mod starting;
mod strays;
mod sync;
mod sync_overview;
mod synced_sets;

pub use capture::{Captured, ToolRan};
pub use checkpoint::{Checkpoint, Edit};
pub use cleanup::StoreCleanup;
pub use config::{
    ConfigFileInfo, ConfigSet, ConfigView, Received, SaveTo, SentFileView, SentSettingView,
    SentState, SentView, SharedSetting,
};
pub use copying::Copied;
pub use history::{Change, HISTORY_LIMIT, HistoryEntry};
pub use in_game::ChangedInGame;
pub use instances::{InstanceContents, ProfileRunner};
pub use keep::{AvailableUpdate, FoundUpdates, UpdateFailure};
pub use lists::ListInfo;
pub use needed::NeededAdded;
pub use options::{ModOptionsInfo, ModOptionsView, ModOptionsWarnings};
pub use play::{AfterPlay, PLAY_GRACE, played_targets};
pub use provision::{EnvMove, NewProfileAxis, NewProfileValues, Provisioned};
pub use relocate::{DataMove, Movable, MoveProgress};
pub use running::{GameStatus, GameStopped, LaunchedAt};
pub use starting::StartingFiles;
pub(crate) use strays::{stray_names, strays_fixes};
pub use sync::{Applied as SyncApplied, ProfileChange};
pub use sync_overview::{ModSettings, OptionalFolder, SyncOverview, SyncedFile};

/// What to call `resolved` when its own name is taken: its name with its
/// file's after it, without the archive's extension, like
/// `BepInEx (BepInEx_win_x86_5.4.23)` for a second file of BepInEx.
fn file_named(resolved: &ResolvedMod) -> Option<String> {
    let file = resolved.artifact.file_name();
    let stem = match is_archive_name(&file) {
        true => file
            .rsplit_once('.')
            .map_or(file.as_str(), |(stem, _)| stem),
        false => file.as_str(),
    };
    (!stem.is_empty() && stem != resolved.name).then(|| format!("{} ({stem})", resolved.name))
}

/// `name` (in `profile`) isn't in the store yet: downloading gets it.
/// Importing over `existing`, which the import would be, without being
/// asked to replace it: offers to update it or to import as a new profile
/// under a name that's free.
fn import_clash(
    message: String,
    title: String,
    detail: String,
    existing: &Profile,
    profiles: &[(ProfileRef, Profile)],
) -> Error {
    let taken = |name: &str| {
        profiles
            .iter()
            .any(|(_, p)| p.is_named(&existing.game, name))
    };
    let free = profiles::numbered_name(&existing.name, taken);
    Error::blocked_by(
        message,
        crate::fix::Blocker::with_fixes(
            title,
            detail,
            vec![
                Fix::ImportReplacing {
                    profile: existing.label(),
                },
                Fix::ImportAs { name: free },
            ],
        ),
    )
}

fn not_downloaded(name: &str, profile: &str) -> Error {
    Error::blocked(
        tr!("not-downloaded", name = name),
        tr!("not-downloaded-title", name = name),
        tr!("not-downloaded-detail", name = name, profile = profile),
        Fix::Lock,
    )
}

#[cfg(test)]
mod tests;

/// `tags` trimmed, without blanks, repeats or any in `except` (all ignoring
/// case).
fn tidy_tags(tags: &[String], except: &[String]) -> Vec<String> {
    let same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
    let mut kept: Vec<String> = Vec::new();
    for tag in tags.iter().map(|t| t.trim()) {
        if !tag.is_empty()
            && !kept.iter().any(|k| same(k, tag))
            && !except.iter().any(|e| same(e, tag))
        {
            kept.push(tag.to_owned());
        }
    }
    kept
}
