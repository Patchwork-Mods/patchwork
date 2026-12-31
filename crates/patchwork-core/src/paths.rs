use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::IoContext;
use crate::{Error, Result, fsutil, tr};

/// Where patchwork keeps its state on disk.
///
/// Everything under `config` and `data` is the source of truth; `cache` can be
/// deleted at any time.
#[derive(Debug, Clone)]
pub struct Paths {
    pub config: PathBuf,
    pub data: PathBuf,
    pub cache: PathBuf,
    /// Where mods' files are, when they were moved out of the data folder
    /// on their own; see [`Paths::store`].
    pub moved_store: Option<PathBuf>,
    /// Extra registry directories from `$PATCHWORK_REGISTRY_PATH`, loaded on
    /// top of installed registries. Meant for working on definitions without
    /// rebuilding, e.g. pointing at this repo's `registry/`.
    pub extra_registries: Vec<PathBuf>,
    /// Whether secrets can go in the system keychain. Not for installs under
    /// `$PATCHWORK_HOME`, which keep everything in one place (and so that
    /// tests never touch the real keychain).
    pub keychain: bool,
    /// The folder the user's browser saves downloads in, where files they
    /// download for a [`crate::source::PendingDownload`] are looked for:
    /// `$PATCHWORK_DOWNLOADS`, or the platform's Downloads folder.
    pub browser_downloads: Option<PathBuf>,
}

impl Paths {
    /// Uses `$PATCHWORK_HOME` if set (handy for tests and portable installs),
    /// otherwise the platform's standard directories, with the data folder
    /// wherever `<config>/locations.toml` says it was moved to (see
    /// [`Paths::located`]). `$PATCHWORK_REGISTRY_PATH` is a list of extra
    /// registry directories, separated like `$PATH`.
    pub fn from_env() -> Result<Self> {
        let mut paths = match std::env::var_os("PATCHWORK_HOME") {
            Some(home) => Self::rooted(Path::new(&home)),
            None => {
                let dirs = directories::ProjectDirs::from("", "", "patchwork")
                    .ok_or_else(|| Error::invalid("could not determine the home directory"))?;
                Self {
                    config: dirs.config_dir().to_owned(),
                    data: dirs.data_dir().to_owned(),
                    cache: dirs.cache_dir().to_owned(),
                    moved_store: None,
                    extra_registries: Vec::new(),
                    keychain: true,
                    browser_downloads: None,
                }
            }
        };
        paths.browser_downloads = match std::env::var_os("PATCHWORK_DOWNLOADS") {
            Some(dir) => Some(PathBuf::from(dir)).filter(|d| !d.as_os_str().is_empty()),
            None => directories::UserDirs::new().and_then(|u| u.download_dir().map(Path::to_owned)),
        };
        if let Some(list) = std::env::var_os("PATCHWORK_REGISTRY_PATH") {
            paths.extra_registries = std::env::split_paths(&list)
                .filter(|p| !p.as_os_str().is_empty())
                .collect();
        }
        paths.located()
    }

    /// These paths with the data folder and store where [`Locations`] says
    /// they are, if they were moved. A moved folder that isn't there (on a
    /// drive that's unplugged, say) is an error rather than a fresh, empty
    /// one.
    pub fn located(mut self) -> Result<Self> {
        let locations = Locations::load(&self)?;
        let file = self.locations();
        let missing = |what: &str, path: &Path| {
            Error::invalid(tr!(
                "folder-missing",
                what = what,
                path = path.display().to_string(),
                file = file.display().to_string()
            ))
        };
        if let Some(data) = locations.data {
            if !data.is_dir() {
                return Err(missing("data", &data));
            }
            self.data = data;
        }
        if let Some(store) = locations.store {
            if !store.is_dir() {
                return Err(missing("store", &store));
            }
            self.moved_store = Some(store);
        }
        Ok(self)
    }

    /// Where the data folder and store were moved to; see [`Locations`].
    /// It's in `config` so it's found before the data folder is.
    pub fn locations(&self) -> PathBuf {
        self.config.join("locations.toml")
    }

    pub fn rooted(root: &Path) -> Self {
        Self {
            config: root.join("config"),
            data: root.join("data"),
            cache: root.join("cache"),
            moved_store: None,
            extra_registries: Vec::new(),
            keychain: false,
            browser_downloads: None,
        }
    }

    /// The user's own registry layer, which overrides every other one.
    pub fn user_registry(&self) -> &Path {
        &self.config
    }

    pub fn registries(&self) -> PathBuf {
        self.data.join("registries")
    }

    /// Every mod's files, content-addressed: in the data folder unless
    /// they were moved somewhere else on their own.
    pub fn store(&self) -> PathBuf {
        self.moved_store
            .clone()
            .unwrap_or_else(|| self.default_store())
    }

    /// Where the store usually is, in the data folder.
    pub fn default_store(&self) -> PathBuf {
        self.data.join("store")
    }

    /// Where artifacts are downloaded to before they go into the store.
    pub fn downloads(&self) -> PathBuf {
        self.cache.join("downloads")
    }

    /// The last version lists fetched for mods, so UIs can show them
    /// without going to the network.
    pub fn known_versions(&self) -> PathBuf {
        self.cache.join("versions")
    }

    /// The last summaries fetched for mods (name, picture, ...), so UIs can
    /// show added mods without going to the network.
    pub fn known_summaries(&self) -> PathBuf {
        self.cache.join("summaries")
    }

    /// Which store entry each mod's download link went into, so a lock that
    /// was cut short doesn't download what it got through again. Only a
    /// cache: a link that's gone from it is downloaded again.
    pub fn downloaded_urls(&self) -> PathBuf {
        self.downloads().join("urls")
    }

    /// Extensions installed from outside the build, and the record of them
    /// (see [`crate::ext::install`]).
    pub fn extensions(&self) -> PathBuf {
        self.data.join("extensions")
    }

    /// Installed extensions compiled for this computer, so they aren't
    /// compiled again each time patchwork opens.
    pub fn compiled_extensions(&self) -> PathBuf {
        self.cache.join("extensions")
    }

    /// Which store entry each [`crate::source::SourceFile`] that's been
    /// downloaded is. Files the user downloaded themselves can't be fetched
    /// again without them, so this isn't a cache.
    pub fn source_files(&self) -> PathBuf {
        self.data.join("source-files")
    }

    /// Each profile's own files, `profiles/<id>/`: only what describes the
    /// profile and is the same on every machine that has it.
    pub fn profiles(&self) -> PathBuf {
        self.data.join("profiles")
    }

    /// Shared sets of mods that profiles include, `sets/<id>/set.toml`;
    /// see [`crate::set`].
    pub fn sets(&self) -> PathBuf {
        self.data.join("sets")
    }

    /// What only this machine knows about each profile, `profile-state/<id>/`:
    /// what was deployed from it here, and when.
    pub fn profile_state(&self) -> PathBuf {
        self.data.join("profile-state")
    }

    /// Where on this machine each local mod was added from, so it can be
    /// read again when it's relocked.
    pub fn local_mods(&self) -> PathBuf {
        self.data.join("local-mods.toml")
    }

    /// What keeping profiles in step with other machines needs: this
    /// machine's key, and what's been synced.
    pub fn sync(&self) -> PathBuf {
        self.data.join("sync")
    }

    /// The background daemon's own files: where it can be reached, its
    /// log, and what its tasks last did.
    pub fn daemon(&self) -> PathBuf {
        self.data.join("daemon")
    }

    /// Settings for the background daemon's tasks, such as which are on.
    pub fn daemon_settings(&self) -> PathBuf {
        self.config.join("daemon.toml")
    }

    /// Each extension's accounts, as `<extension>.toml` (see
    /// [`crate::account`]). It's in the user's registry layer's folder but
    /// isn't registry data, so the registry leaves it out.
    pub fn accounts(&self) -> PathBuf {
        self.config.join("accounts")
    }

    /// The mods the user follows (see [`crate::follow`]).
    pub fn follows(&self) -> PathBuf {
        self.config.join("follows.toml")
    }

    pub fn game_installs(&self) -> PathBuf {
        self.data.join("games")
    }

    /// Profiles' own folders to deploy to, `instances/<profile id>/`; see
    /// [`crate::game::InstancesDef`].
    pub fn instances(&self) -> PathBuf {
        self.data.join("instances")
    }

    pub fn deployments(&self) -> PathBuf {
        self.data.join("deployments")
    }

    /// What tools wrote into games' folders, captured as local mods, in
    /// `captured/<profile id>/<mod name>/`. Each is where its mod was added
    /// from, so capturing again updates it.
    pub fn captured(&self) -> PathBuf {
        self.data.join("captured")
    }

    pub fn backups(&self) -> PathBuf {
        self.data.join("backups")
    }

    /// What's in games' mod folders that patchwork didn't put there and the
    /// user said to keep, one `<target key>.json` each; see
    /// `patchwork::strays`.
    pub fn kept_strays(&self) -> PathBuf {
        self.data.join("kept-strays")
    }

    /// What mods' config files had when patchwork first saw them, one
    /// `<game>.json` each, standing in for defaults the files don't name;
    /// see `patchwork::first_seen`.
    pub fn first_seen(&self) -> PathBuf {
        self.data.join("first-seen")
    }

    /// Files deployers built, which deployed files can be links to.
    pub fn generated(&self) -> PathBuf {
        self.data.join("generated")
    }

    /// What a provisioner (by hook id) set games up with: the game itself,
    /// its libraries and the like, shared by every profile it set up; see
    /// [`crate::provision`].
    pub fn runtime(&self, provisioner: &str) -> PathBuf {
        self.data.join("runtime").join(provisioner)
    }

    /// Where a kind of deployer keeps intermediate results between builds.
    pub fn deployer_cache(&self, kind: &str) -> PathBuf {
        self.cache.join("deployers").join(kind)
    }

    /// What a game printed the last time patchwork started it.
    pub fn launch_log(&self, game: &str) -> PathBuf {
        self.data.join("logs").join(format!("launch-{game}.log"))
    }

    /// What a tool printed the last time patchwork ran one for `game`.
    pub fn tool_log(&self, game: &str) -> PathBuf {
        self.data.join("logs").join(format!("tool-{game}.log"))
    }

    pub fn state_file(&self) -> PathBuf {
        self.data.join("state.toml")
    }

    pub fn lock_file(&self) -> PathBuf {
        self.data.join(".lock")
    }
}

/// Where patchwork's folders were moved to, in `<config>/locations.toml`.
#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub struct Locations {
    /// The data folder, when it isn't in the usual place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<PathBuf>,
    /// A data folder that was copied from, removed the next time patchwork
    /// opens (it was still open while it was copied).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leftover: Option<PathBuf>,
    /// The store of mods' files, when it was moved out of the data folder
    /// on its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub store: Option<PathBuf>,
    /// A store that was moved away from, removed the next time patchwork
    /// opens, like `leftover`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub store_leftover: Option<PathBuf>,
}

impl Locations {
    pub fn load(paths: &Paths) -> Result<Self> {
        Ok(fsutil::read_toml(&paths.locations())?.unwrap_or_default())
    }

    pub fn save(&self, paths: &Paths) -> Result<()> {
        let path = paths.locations();
        if *self == Self::default() {
            return match std::fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e).at(&path),
                _ => Ok(()),
            };
        }
        fsutil::write_toml(&path, self)
    }
}
