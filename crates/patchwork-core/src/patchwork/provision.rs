//! Setting the game itself up for profiles started in instances of their
//! own, with the provisioner that's on for their game, and starting it
//! there; see [`crate::provision`].

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use futures_util::{StreamExt, TryStreamExt, stream};
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};

use super::Patchwork;
use crate::account::AccountGroup;
use crate::environment::GameEnv;
use crate::error::IoContext;
use crate::event::{Meter, Stage};
use crate::ext::{Hook, hook_id};
use crate::fix::Fix;
use crate::fsutil;
use crate::game::{EnvDefs, GameDef};
use crate::launch::{self, Launch as LaunchCommand};
use crate::profile::{Profile, ProfileRef};
use crate::provision::{EnvValue, ProvisionContext, Provisioner, RuntimeFile, Setup, Unpack};
use crate::relpath::RelPath;
use crate::{Error, Result, tr};

/// How many files are downloaded at once. Setups can have thousands of
/// small ones (all of Minecraft's sounds, say).
const DOWNLOADS_AT_ONCE: usize = 16;

/// What [`Patchwork::provision`] did.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Provisioned {
    /// The setup's id.
    pub setup: String,
    /// How many files it has.
    pub files: usize,
    /// How many of them weren't there yet and were downloaded.
    pub downloaded: usize,
    pub bytes: u64,
    /// The axes the profile leaves to Auto whose value has moved on since
    /// it was last set up: a newer stable mod loader, say.
    pub moved: Vec<EnvMove>,
}

/// An `[env]` axis a new profile is asked to pick as it's made (see
/// [`Patchwork::new_profile_axes`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NewProfileAxis {
    pub id: String,
    /// What it's called, in the language in use.
    pub name: String,
    /// What can be picked; empty if it's anything (a version), whose
    /// values [`Patchwork::new_profile_values`] looks up.
    pub choices: Vec<String>,
    /// What it starts on, for one with choices.
    pub default: Option<String>,
}

/// What a new profile can pick for an axis without choices, from
/// [`Patchwork::new_profile_values`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NewProfileValues {
    /// Newest first; `None` if patchwork can't say.
    pub values: Option<Vec<EnvValue>>,
    /// What it starts on, if there's something to suggest.
    pub initial: Option<String>,
}

/// An axis left to Auto that [`Patchwork::provision`] set up with another
/// value than last time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvMove {
    pub axis: String,
    /// The axis's name, as the game's definition words it.
    pub name: String,
    pub from: String,
    pub to: String,
}

/// Which setup a profile was last set up with on this machine.
#[derive(Debug, Serialize, Deserialize)]
struct ProvisionState {
    /// The provisioner's hook id.
    provisioner: String,
    setup: String,
    /// What the profile picked for the game's `[env]` then, so picking
    /// something else means setting it up again.
    env: BTreeMap<String, String>,
    /// What it was set up with for every axis that had a value: `env`,
    /// with what the provisioner used for the axes left to Auto. Missing
    /// from setups made before it was kept.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    values: BTreeMap<String, String>,
}

impl Patchwork {
    /// The provisioner that's on for `def`, with its hook id: the first by
    /// id, if more than one is.
    pub(super) fn provisioner_on(&self, def: &GameDef) -> Option<(&str, &Hook<dyn Provisioner>)> {
        self.provisioners
            .iter()
            .find(|(_, hook)| self.hook_on(def, hook.ext, hook.name))
            .map(|(id, hook)| (id.as_str(), hook))
    }

    /// Whether patchwork can set `def`'s game up and start it itself, in a
    /// profile's instance.
    pub fn can_provision(&self, def: &GameDef) -> bool {
        self.provisioner_on(def).is_some()
    }

    /// The extension whose accounts `def`'s game is signed in with when
    /// patchwork starts it: its provisioner's, if that extension has kinds
    /// of account.
    pub fn sign_in_ext(&self, def: &GameDef) -> Option<&'static str> {
        let (_, hook) = self.provisioner_on(def)?;
        self.account_kinds
            .values()
            .any(|k| k.ext == hook.ext)
            .then_some(hook.ext)
    }

    /// The accounts `profile` is started signed in to: its game's sign-in
    /// extension's (see [`Patchwork::sign_in_ext`]), with only that game
    /// in `games`, when patchwork starts it in the profile's instance.
    /// `None` when it doesn't, or the game needs no account. What
    /// frontends show by Play, so the user can see and change who they'll
    /// play as.
    pub fn profile_accounts(&self, profile: &Profile) -> Result<Option<AccountGroup>> {
        let registry = self.registry();
        let game = &registry.game(&profile.game)?.value;
        let Some(ext) = self.sign_in_ext(game) else {
            return Ok(None);
        };
        if !self.uses_instance(profile)? {
            return Ok(None);
        }
        let kinds = self
            .account_kinds
            .iter()
            .filter(|(_, hook)| hook.ext == ext)
            .map(|(id, hook)| self.kind_info(id, hook))
            .collect();
        Ok(Some(AccountGroup {
            ext: ext.to_owned(),
            games: vec![game.name.clone()],
            kinds,
            accounts: self.accounts(ext)?,
        }))
    }

    /// What the provisioner that's on for `profile`'s game can set up for
    /// its `[env]` axis `axis`, given the profile's other picks, newest
    /// first. `None` if there's no provisioner, the axis has choices of its
    /// own, or the provisioner can't say.
    pub async fn env_values(
        &self,
        profile: &ProfileRef,
        axis: &str,
    ) -> Result<Option<Vec<EnvValue>>> {
        let loaded = self.load_profile(profile)?;
        let registry = self.registry();
        let game = &registry.game(&loaded.game)?.value;
        let Some(def) = game.env.get(axis) else {
            return Err(Error::invalid(tr!(
                "game-no-env",
                game = game.name.as_str(),
                axis = axis.to_string()
            )));
        };
        if !def.choices.is_empty() {
            return Ok(None);
        }
        // a version of something installed into the game's folder
        if let Some(values) = self.setup_env_values(game, axis).await? {
            return Ok(Some(values));
        }
        let Some((_, hook)) = self.provisioner_on(game) else {
            return Ok(None);
        };
        let picks = game.env.picks(&loaded.env);
        let env = GameEnv::from_picks(&picks);
        let empty = toml::Table::new();
        let ctx = ProvisionContext {
            game,
            config: game.hook_config(hook.ext, hook.name).unwrap_or(&empty),
            env: &env,
            os: crate::deploy::Os::current(),
            arch: std::env::consts::ARCH,
        };
        hook.hook.env_values(&ctx, axis).await
    }

    /// What the provisioner that's on for `game` sets it up with for the
    /// `[env]` axes `loaded` leaves unpicked (and that have no choices of
    /// their own), for the ones it can say.
    pub(super) async fn env_defaults(
        &self,
        game: &GameDef,
        loaded: &Profile,
    ) -> Result<BTreeMap<String, String>> {
        let mut defaults = BTreeMap::new();
        let Some((_, hook)) = self.provisioner_on(game) else {
            return Ok(defaults);
        };
        let picks = game.env.picks(&loaded.env);
        let env = GameEnv::from_picks(&picks);
        let empty = toml::Table::new();
        let ctx = ProvisionContext {
            game,
            config: game.hook_config(hook.ext, hook.name).unwrap_or(&empty),
            env: &env,
            os: crate::deploy::Os::current(),
            arch: std::env::consts::ARCH,
        };
        for (axis, def) in game.env.iter() {
            if picks.contains_key(axis) || !def.choices.is_empty() {
                continue;
            }
            if let Some(value) = hook.hook.default_value(&ctx, axis).await? {
                defaults.insert(axis.to_owned(), value);
            }
        }
        Ok(defaults)
    }

    /// Sets up what `profile`'s game needs to run as the profile picks for
    /// its `[env]`, downloading whatever isn't already there. Only for
    /// profiles that use an instance of their own: the game's folder is
    /// whatever installed it's to set up.
    pub async fn provision(&self, profile: &ProfileRef) -> Result<Provisioned> {
        let loaded = self.load_profile(profile)?;
        let registry = self.registry();
        let game = &registry.game(&loaded.game)?.value;
        let Some((id, hook)) = self.provisioner_on(game) else {
            return Err(Error::invalid(tr!(
                "cant-provision",
                game = game.name.as_str()
            )));
        };
        if !self.uses_instance(&loaded)? {
            return Err(Error::invalid(tr!(
                "provision-no-instance",
                profile = loaded.label()
            )));
        }
        let picks = game.env.picks(&loaded.env);
        // what's left to Auto is worked out first, so what's set up is
        // what's recorded
        let mut values = picks.clone();
        values.extend(self.env_defaults(game, &loaded).await?);
        if game.env.get(EnvDefs::VERSION).is_some() && !values.contains_key(EnvDefs::VERSION) {
            return Err(pick_version(game, &loaded));
        }
        let env = GameEnv::from_picks(&values);
        let empty = toml::Table::new();
        let ctx = ProvisionContext {
            game,
            config: game.hook_config(hook.ext, hook.name).unwrap_or(&empty),
            env: &env,
            os: crate::deploy::Os::current(),
            arch: std::env::consts::ARCH,
        };
        let setup = hook.hook.plan(&ctx).await.map_err(|e| match e {
            Error::Extension { .. } | Error::Blocked(_) => e,
            e => Error::Extension {
                id: hook.ext.to_owned(),
                message: tr!(
                    "provision-failed",
                    game = game.name.as_str(),
                    error = e.to_string()
                ),
            },
        })?;
        let setup_file = self.setup_file(hook, &setup.id)?;
        let runtime = self.paths.runtime(id);
        let (downloaded, bytes) = self.fetch_runtime(&runtime, &setup).await?;
        steps::run(
            &*self.reporter,
            &runtime,
            &setup,
            &setup_file.with_extension("steps"),
        )
        .await?;
        fsutil::write_json(&setup_file, &setup)?;
        let state_file = self.provision_state_file(profile);
        let before = fsutil::read_toml::<ProvisionState>(&state_file)
            .ok()
            .flatten()
            .filter(|before| before.provisioner == id);
        let moved = before
            .map(|before| moved_on(game, &before, &picks, &values))
            .unwrap_or_default();
        let state = ProvisionState {
            provisioner: id.to_owned(),
            setup: setup.id.clone(),
            env: picks,
            values,
        };
        fsutil::write_toml(&state_file, &state)?;
        Ok(Provisioned {
            setup: setup.id,
            files: setup.files.len(),
            downloaded,
            bytes,
            moved,
        })
    }

    /// The setup `profile` was last set up with on this machine, and the
    /// folder its files are in, unless it's picked something else for the
    /// game's `[env]` since.
    pub fn provisioned(&self, profile: &ProfileRef) -> Result<Option<(Setup, PathBuf)>> {
        let loaded = self.load_profile(profile)?;
        let registry = self.registry();
        let game = &registry.game(&loaded.game)?.value;
        let Some((id, hook)) = self.provisioner_on(game) else {
            return Ok(None);
        };
        let Some(state) = fsutil::read_toml::<ProvisionState>(&self.provision_state_file(profile))?
        else {
            return Ok(None);
        };
        if state.provisioner != id || state.env != game.env.picks(&loaded.env) {
            return Ok(None);
        }
        let setup = fsutil::read_json(&self.setup_file(hook, &state.setup)?)?;
        Ok(setup.map(|setup| (setup, self.paths.runtime(id))))
    }

    /// Whether `profile` is to be started in its instance and hasn't been
    /// set up for that as it picks now, so [`Patchwork::provision`] has to
    /// run before it can be.
    pub fn needs_provisioning(&self, profile: &ProfileRef) -> Result<bool> {
        let loaded = self.load_profile(profile)?;
        let registry = self.registry();
        let game = &registry.game(&loaded.game)?.value;
        Ok(self.can_provision(game)
            && self.uses_instance(&loaded)?
            && self.provisioned(profile)?.is_none())
    }

    /// [`Patchwork::needs_provisioning`], or whether an axis it leaves to
    /// Auto has moved on since it was last set up (a newer stable mod
    /// loader is out, say), so starting it sets it up again first. If
    /// that can't be looked up (offline, say), what's set up will do.
    pub async fn provision_due(&self, profile: &ProfileRef) -> Result<bool> {
        if self.needs_provisioning(profile)? {
            return Ok(true);
        }
        let loaded = self.load_profile(profile)?;
        let registry = self.registry();
        let game = &registry.game(&loaded.game)?.value;
        if !self.can_provision(game) || !self.uses_instance(&loaded)? {
            return Ok(false);
        }
        let Some(state) = fsutil::read_toml::<ProvisionState>(&self.provision_state_file(profile))?
        else {
            return Ok(false);
        };
        let Ok(auto) = self.env_defaults(game, &loaded).await else {
            return Ok(false);
        };
        Ok(auto
            .iter()
            .any(|(axis, value)| state.values.get(axis) != Some(value)))
    }

    /// What `loaded` runs on now, for each `[env]` axis that has a value:
    /// what it picks, or for an axis it leaves to Auto, what's there. In
    /// its own instance, that's what it was last set up with; otherwise
    /// it's the installed game's version, and the version of something a
    /// game setup installed into its folder (Everest, say). An axis with no
    /// default that nothing's set up yet is left out.
    pub fn env_current(&self, loaded: &Profile) -> Result<BTreeMap<String, String>> {
        let registry = self.registry();
        let game = &registry.game(&loaded.game)?.value;
        let picks = game.env.picks(&loaded.env);
        let mut current = BTreeMap::new();
        if self.can_provision(game) && self.uses_instance(loaded)? {
            let state = fsutil::read_toml::<ProvisionState>(
                &self.provision_state_file(&loaded.reference()),
            )?;
            if let Some(state) = state.filter(|s| s.env == picks) {
                current = state.values;
            }
        } else {
            current = self.installed_setup_versions(game)?;
            if let Some(version) = self.env_of(loaded)?.and_then(|e| e.version) {
                current.insert(EnvDefs::VERSION.to_owned(), version);
            }
        }
        current.extend(picks);
        current.retain(|axis, _| game.env.get(axis).is_some());
        Ok(current)
    }

    /// What setting `profile` up would use for each axis it leaves to
    /// Auto, where that's looked up rather than what's there: the newest
    /// stable mod loader, say. Empty unless patchwork sets its game up in
    /// the profile's own instance. It may ask the internet.
    pub async fn env_auto(&self, profile: &ProfileRef) -> Result<BTreeMap<String, String>> {
        let loaded = self.load_profile(profile)?;
        let registry = self.registry();
        let game = &registry.game(&loaded.game)?.value;
        if !self.can_provision(game) || !self.uses_instance(&loaded)? {
            return Ok(BTreeMap::new());
        }
        self.env_defaults(game, &loaded).await
    }

    /// Picks what a new profile starts with for the `[env]` axes it has to
    /// have picked to be set up in its own instance, like Minecraft's
    /// version (its latest release), as the provisioner suggests. Leaves
    /// them unpicked if it can't say (offline, say): the profile's settings
    /// ask for them then.
    pub async fn start_env(&self, profile: &ProfileRef) -> Result<()> {
        let mut loaded = self.load_profile(profile)?;
        let registry = self.registry();
        let game = &registry.game(&loaded.game)?.value;
        let Some((_, hook)) = self.provisioner_on(game) else {
            return Ok(());
        };
        if !self.uses_instance(&loaded)? {
            return Ok(());
        }
        let picks = game.env.picks(&loaded.env);
        let env = GameEnv::from_picks(&picks);
        let empty = toml::Table::new();
        let ctx = ProvisionContext {
            game,
            config: game.hook_config(hook.ext, hook.name).unwrap_or(&empty),
            env: &env,
            os: crate::deploy::Os::current(),
            arch: std::env::consts::ARCH,
        };
        let mut changed = false;
        for (axis, def) in game.env.iter() {
            if picks.contains_key(axis) || !def.choices.is_empty() {
                continue;
            }
            if let Ok(Some(value)) = hook.hook.initial_value(&ctx, axis).await {
                loaded.env.insert(axis.to_owned(), value);
                changed = true;
            }
        }
        if changed {
            self.save_profile(profile, &loaded)?;
        }
        Ok(())
    }

    /// The `[env]` axes a new profile of `game` is asked to pick as it's
    /// made, like Minecraft's version and mod loader: the ones shown under
    /// a profile's name by themselves (not after another), that have
    /// choices and a default to start on, or that patchwork looks values
    /// up for because it sets new profiles up in instances of their own.
    /// The rest are left to Auto, or to the profile's settings.
    pub fn new_profile_axes(&self, game: &str) -> Result<Vec<NewProfileAxis>> {
        let registry = self.registry();
        let def = &registry.game(game)?.value;
        let set_up_here =
            self.can_provision(def) && def.instances.as_ref().is_some_and(|i| i.default);
        Ok(def
            .env
            .iter()
            .filter(|(_, axis)| axis.summary && axis.with.is_none())
            .filter(|(_, axis)| {
                if axis.choices.is_empty() {
                    set_up_here
                } else {
                    axis.default.is_some()
                }
            })
            .map(|(id, axis)| NewProfileAxis {
                id: id.to_owned(),
                name: def.env_name(id).unwrap_or_else(|| axis.name.clone()),
                choices: axis.choices.clone(),
                default: axis.default.clone(),
            })
            .collect())
    }

    /// What a new profile of `game` can pick for its `[env]` axis `axis`
    /// (one without choices, from [`Self::new_profile_axes`]), given
    /// `picks` for the others, and what to start on: what
    /// [`Self::start_env`] would pick, like Minecraft's latest release. It
    /// asks the internet.
    pub async fn new_profile_values(
        &self,
        game: &str,
        picks: &BTreeMap<String, String>,
        axis: &str,
    ) -> Result<NewProfileValues> {
        let registry = self.registry();
        let def = &registry.game(game)?.value;
        let Some((_, hook)) = self.provisioner_on(def) else {
            return Ok(NewProfileValues::default());
        };
        let picks = def.env.picks(picks);
        let env = GameEnv::from_picks(&picks);
        let empty = toml::Table::new();
        let ctx = ProvisionContext {
            game: def,
            config: def.hook_config(hook.ext, hook.name).unwrap_or(&empty),
            env: &env,
            os: crate::deploy::Os::current(),
            arch: std::env::consts::ARCH,
        };
        let (values, initial) = futures_util::future::join(
            hook.hook.env_values(&ctx, axis),
            hook.hook.initial_value(&ctx, axis),
        )
        .await;
        Ok(NewProfileValues {
            values: values?,
            // only a suggestion, so not worth failing over
            initial: initial.unwrap_or(None),
        })
    }

    /// How to start `profile`'s game in its instance, as it was last set
    /// up, signed in as the default account of the provisioner's extension
    /// (if it has accounts), refreshing its sign-in if need be.
    pub(super) async fn plan_provisioned_launch(
        &self,
        profile: &ProfileRef,
    ) -> Result<LaunchCommand> {
        let loaded = self.load_profile(profile)?;
        let registry = self.registry();
        let game = &registry.game(&loaded.game)?.value;
        if self.provisioner_on(game).is_none() {
            return Err(Error::invalid(tr!(
                "cant-start-instance",
                game = game.name.as_str(),
                profile = loaded.label()
            )));
        }
        let Some((setup, runtime)) = self.provisioned(profile)? else {
            return Err(Error::invalid(tr!(
                "not-provisioned",
                game = game.name.as_str(),
                profile = loaded.label()
            )));
        };
        let vars = match self.sign_in_ext(game) {
            Some(ext) => self
                .account_vars(ext, None)
                .await
                .map_err(|e| self.sign_in_blocker(ext, game, e))?,
            None => BTreeMap::new(),
        };
        let install = self.game_install(&loaded.game)?;
        let mut run_setup = launch::Setup::instance(self.instance_dir(profile), install.as_ref());
        // the profile's own settings go over the game's, one by one
        for (runner, own) in self.profile_runner_settings(profile)? {
            run_setup
                .runner_settings
                .entry(runner)
                .or_default()
                .extend(own);
        }
        let provisioned = launch::java::Provisioned {
            launch: &setup.launch,
            runtime: &runtime,
            vars: &vars,
        };
        let runners = launch::Runners::new(&self.runners, &registry);
        launch::plan_provisioned(game, &run_setup, provisioned, &runners)
    }

    /// What's in the way of starting `game` when its account (from
    /// extension `ext`) couldn't be used: there being none, or `e`. Either
    /// way, signing in clears it.
    fn sign_in_blocker(&self, ext: &str, game: &GameDef, e: Error) -> Error {
        if matches!(e, Error::Blocked(_)) {
            return e;
        }
        let fix = Fix::SignIn {
            ext: ext.to_owned(),
            game: game.name.clone(),
        };
        if self.accounts(ext).is_ok_and(|a| a.is_empty()) {
            let game = game.name.as_str();
            return Error::blocked(
                tr!("sign-in-needed", game = game, ext = ext),
                tr!("sign-in-needed-title", game = game),
                tr!("sign-in-needed-detail", game = game),
                fix,
            );
        }
        Error::blocked(
            e.to_string(),
            tr!("sign-in-failed-title", game = game.name.as_str()),
            tr!("sign-in-failed-detail", error = e.to_string()),
            fix,
        )
    }

    fn setup_file(&self, hook: &Hook<dyn Provisioner>, id: &str) -> Result<PathBuf> {
        let name = RelPath::new(id)
            .ok()
            .filter(|rel| rel.components().count() == 1)
            .ok_or_else(|| Error::Extension {
                id: hook.ext.to_owned(),
                message: format!("`{id}` can't be the name of a setup"),
            })?;
        Ok(self
            .paths
            .runtime(&hook_id(hook.ext, hook.name))
            .join("setups")
            .join(format!("{name}.json")))
    }

    fn provision_state_file(&self, profile: &ProfileRef) -> PathBuf {
        self.profile_state_dir(profile).join("provisioned.toml")
    }

    /// Downloads the files of `setup` that aren't in `runtime` yet, and
    /// unpacks those that need it. Returns how many it downloaded, and
    /// how much.
    async fn fetch_runtime(&self, runtime: &Path, setup: &Setup) -> Result<(usize, u64)> {
        let missing: Vec<&RuntimeFile> = setup
            .files
            .iter()
            .filter(|f| !is_present(&f.path.under(runtime), f.size))
            .collect();
        let downloaded = missing.len();
        let meter = (!missing.is_empty()).then(|| {
            let size: Option<u64> = missing.iter().map(|f| f.size).sum();
            Arc::new(Meter::shared(
                self.reporter.clone(),
                Stage::GameFiles,
                missing.len(),
                size,
            ))
        });
        // Futures that own what they need, so the one this is in can be
        // sent between threads (by Tauri, say).
        let bytes: Vec<u64> = stream::iter(missing.into_iter().cloned())
            .map(|file| {
                let runtime = runtime.to_owned();
                let meter = meter.clone();
                async move {
                    let fetched = fetch_file(&runtime, &file, meter.as_deref()).await;
                    if let Some(meter) = &meter {
                        meter.update(false, |p| {
                            p.done += 1;
                            p.failed += usize::from(fetched.is_err());
                        });
                    }
                    fetched
                }
            })
            .buffer_unordered(DOWNLOADS_AT_ONCE)
            .try_collect()
            .await?;
        if let Some(meter) = &meter {
            meter.finish();
        }
        let mut unpacks: BTreeMap<&RelPath, Vec<(&RuntimeFile, &Unpack)>> = BTreeMap::new();
        for file in &setup.files {
            if let Some(unpack) = &file.unpack {
                unpacks.entry(&unpack.to).or_default().push((file, unpack));
            }
        }
        for (to, zips) in unpacks {
            let to = to.under(runtime);
            if !to.exists() {
                unpack_zips(runtime, &to, &zips)?;
            }
        }
        for dir in setup.launch.dirs() {
            let dir = dir.under(runtime);
            fs::create_dir_all(&dir).at(&dir)?;
        }
        Ok((downloaded, bytes.iter().sum()))
    }
}

fn is_present(path: &Path, size: Option<u64>) -> bool {
    fs::metadata(path).is_ok_and(|m| m.is_file() && size.is_none_or(|s| s == m.len()))
}

#[cfg(unix)]
pub(super) fn make_executable(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut permissions = fs::metadata(path).at(path)?.permissions();
    permissions.set_mode(permissions.mode() | 0o111);
    fs::set_permissions(path, permissions).at(path)
}

#[cfg(not(unix))]
pub(super) fn make_executable(_: &Path) -> Result<()> {
    Ok(())
}

/// Downloads `file` into `runtime`, checking it on the way, and returns
/// its size, counting what's downloaded into `meter`. It's only put in
/// place once it's checked out, so a download that's cut short isn't taken
/// for the file next time.
async fn fetch_file(runtime: &Path, file: &RuntimeFile, meter: Option<&Meter<'_>>) -> Result<u64> {
    let dest = file.path.under(runtime);
    let dir = dest.parent().unwrap_or(runtime);
    fs::create_dir_all(dir).at(dir)?;
    let tmp = tempfile::Builder::new()
        .suffix(".tmp")
        .tempfile_in(dir)
        .at(dir)?
        .into_temp_path();
    download(&file.url, &tmp, meter).await?;
    let size = fs::metadata(&tmp).at(&tmp)?.len();
    if let Some(expected) = file.size
        && expected != size
    {
        return Err(Error::invalid(tr!(
            "runtime-file-size",
            url = file.url.as_str(),
            size = size,
            expected = expected
        )));
    }
    if let Some(expected) = &file.sha1 {
        let found = sha1_of(&tmp)?;
        if !found.eq_ignore_ascii_case(expected) {
            return Err(Error::invalid(tr!(
                "runtime-file-hash",
                url = file.url.as_str(),
                found = found.to_string()
            )));
        }
    }
    if file.executable {
        make_executable(&tmp)?;
    }
    tmp.persist(&dest).map_err(|e| e.error).at(&dest)?;
    Ok(size)
}

/// Downloads `url` to `dest`, counting what's downloaded into `meter`.
pub(super) async fn download(url: &str, dest: &Path, meter: Option<&Meter<'_>>) -> Result<()> {
    use std::io::Write;
    let reqwest_error = |result| Error::Reqwest {
        url: url.to_owned(),
        result,
    };
    let mut response = crate::http_get(url)
        .await
        .and_then(|r| r.error_for_status())
        .map_err(reqwest_error)?;
    let mut file = File::create(dest).at(dest)?;
    while let Some(chunk) = response.chunk().await.map_err(reqwest_error)? {
        file.write_all(&chunk).at(dest)?;
        if let Some(meter) = meter {
            meter.add_bytes(chunk.len() as u64);
        }
    }
    Ok(())
}

fn sha1_of(path: &Path) -> Result<String> {
    let mut file = File::open(path).at(path)?;
    let mut hasher = Sha1::new();
    io::copy(&mut file, &mut hasher).at(path)?;
    Ok(format!("{:x}", hasher.finalize()))
}

/// Unpacks each of `zips` (files in `runtime`) into `to`, as they say.
/// They're unpacked beside `to` first and moved into place, so `to`
/// existing means they're all there.
fn unpack_zips(runtime: &Path, to: &Path, zips: &[(&RuntimeFile, &Unpack)]) -> Result<()> {
    let parent = to.parent().unwrap_or(to);
    fs::create_dir_all(parent).at(parent)?;
    let tmp = tempfile::Builder::new()
        .prefix(".unpacking")
        .tempdir_in(parent)
        .at(parent)?;
    for (file, unpack) in zips {
        let archive = file.path.under(runtime);
        let bad = |e: zip::result::ZipError| Error::parse(&archive, e);
        let mut zip = zip::ZipArchive::new(File::open(&archive).at(&archive)?).map_err(bad)?;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).map_err(bad)?;
            let name = entry.name().map_err(bad)?.into_owned();
            let excluded = unpack.exclude.iter().any(|e| name.starts_with(e.as_str()));
            let Some(rel) = entry
                .enclosed_name()
                .filter(|_| entry.is_file() && !excluded)
            else {
                continue;
            };
            let dest = tmp.path().join(rel);
            if let Some(dir) = dest.parent() {
                fs::create_dir_all(dir).at(dir)?;
            }
            let mut out = File::create(&dest).at(&dest)?;
            io::copy(&mut entry, &mut out).at(&dest)?;
        }
    }
    let tmp = tmp.keep();
    fs::rename(&tmp, to).at(to)
}

/// The axes `picks` leaves to Auto, as it did `before`, that are set up
/// with something else in `values` than they were then.
fn moved_on(
    game: &GameDef,
    before: &ProvisionState,
    picks: &BTreeMap<String, String>,
    values: &BTreeMap<String, String>,
) -> Vec<EnvMove> {
    values
        .iter()
        .filter(|(axis, _)| !picks.contains_key(*axis) && !before.env.contains_key(*axis))
        .filter_map(|(axis, to)| {
            let from = before.values.get(axis).filter(|from| *from != to)?;
            // where Auto follows something picked, it moves with it
            let def = game.env.get(axis)?;
            if def
                .depends
                .iter()
                .any(|d| before.env.get(d) != picks.get(d))
            {
                return None;
            }
            Some(EnvMove {
                axis: axis.clone(),
                name: game.env_name(axis).unwrap_or_else(|| def.name.clone()),
                from: from.clone(),
                to: to.clone(),
            })
        })
        .collect()
}

/// Why `loaded` can't be set up yet: it picks no version of `game`.
fn pick_version(game: &GameDef, loaded: &Profile) -> Error {
    let game_name = game.name.as_str();
    let profile = loaded.label();
    Error::blocked(
        tr!(
            "provision-pick-version",
            game = game_name,
            profile = profile.as_str()
        ),
        tr!("provision-pick-version-title", game = game_name),
        tr!(
            "provision-pick-version-detail",
            game = game_name,
            profile = loaded.name.as_str()
        ),
        Fix::ProfileSettings,
    )
}

mod steps;

#[cfg(test)]
pub(super) mod tests;
