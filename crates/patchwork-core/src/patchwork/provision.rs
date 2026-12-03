//! Setting the game itself up for profiles started in instances of their
//! own, with the provisioner that's on for their game, and starting it
//! there; see [`crate::provision`].

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use futures_util::{StreamExt, TryStreamExt, stream};
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};

use super::Patchwork;
use crate::account::AccountGroup;
use crate::environment::GameEnv;
use crate::error::IoContext;
use crate::event::Event;
use crate::ext::{Hook, hook_id};
use crate::fix::Fix;
use crate::fsutil;
use crate::game::GameDef;
use crate::launch::{self, Launch as LaunchCommand};
use crate::profile::{Profile, ProfileRef};
use crate::provision::{EnvValue, ProvisionContext, Provisioner, RuntimeFile, Setup, Unpack};
use crate::relpath::RelPath;
use crate::{Error, Result};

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
            return Err(Error::invalid(format!("{} has no env `{axis}`", game.name)));
        };
        if !def.choices.is_empty() {
            return Ok(None);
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
            return Err(Error::invalid(format!(
                "patchwork can't set {} up itself; whatever installed it does",
                game.name
            )));
        };
        if !self.uses_instance(&loaded)? {
            return Err(Error::invalid(format!(
                "{0} is deployed to the game's folder, which is set up by whatever installed it; \
                 run `patchwork --profile {0} instance on` to give it a folder of its own",
                loaded.label()
            )));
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
        let setup = hook.hook.plan(&ctx).await.map_err(|e| match e {
            Error::Extension { .. } => e,
            e => Error::Extension {
                id: hook.ext.to_owned(),
                message: format!("couldn't work out how to set {} up: {e}", game.name),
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
        let state = ProvisionState {
            provisioner: id.to_owned(),
            setup: setup.id.clone(),
            env: picks,
        };
        fsutil::write_toml(&self.provision_state_file(profile), &state)?;
        Ok(Provisioned {
            setup: setup.id,
            files: setup.files.len(),
            downloaded,
            bytes,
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
            return Err(Error::invalid(format!(
                "patchwork can't start {} in an instance of its own; start it from the launcher the instance is for, or run `patchwork --profile {} instance off` to deploy it to the game's folder",
                game.name,
                loaded.label()
            )));
        }
        let Some((setup, runtime)) = self.provisioned(profile)? else {
            return Err(Error::invalid(format!(
                "{} isn't set up for what {} picks; run `patchwork --profile {} provision` first",
                game.name,
                loaded.label(),
                loaded.label()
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
            return Error::blocked(
                format!(
                    "sign in to play {}: `patchwork account add {ext}`",
                    game.name
                ),
                format!("Sign in to play {}", game.name),
                format!(
                    "{} starts signed in to your account. Sign in once and Patchwork \
                     remembers it, keeping its tokens in the system keychain.",
                    game.name
                ),
                fix,
            );
        }
        Error::blocked(
            e.to_string(),
            format!("Couldn't sign in to {}", game.name),
            format!("{e}. Sign in again, or if you're offline, try again once you're back online."),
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
        if !missing.is_empty() {
            let size: u64 = missing.iter().filter_map(|f| f.size).sum();
            self.reporter.report(Event::Fetching {
                name: format!(
                    "{} files ({:.1} MB) for {}",
                    missing.len(),
                    size as f64 / 1e6,
                    setup.id
                ),
            });
        }
        let downloaded = missing.len();
        // Futures that own what they need, so the one this is in can be
        // sent between threads (by Tauri, say).
        let bytes: Vec<u64> = stream::iter(missing.into_iter().cloned())
            .map(|file| {
                let runtime = runtime.to_owned();
                async move { fetch_file(&runtime, &file).await }
            })
            .buffer_unordered(DOWNLOADS_AT_ONCE)
            .try_collect()
            .await?;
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
fn make_executable(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut permissions = fs::metadata(path).at(path)?.permissions();
    permissions.set_mode(permissions.mode() | 0o111);
    fs::set_permissions(path, permissions).at(path)
}

#[cfg(not(unix))]
fn make_executable(_: &Path) -> Result<()> {
    Ok(())
}

/// Downloads `file` into `runtime`, checking it on the way, and returns
/// its size. It's only put in place once it's checked out, so a download
/// that's cut short isn't taken for the file next time.
async fn fetch_file(runtime: &Path, file: &RuntimeFile) -> Result<u64> {
    let dest = file.path.under(runtime);
    let dir = dest.parent().unwrap_or(runtime);
    fs::create_dir_all(dir).at(dir)?;
    let tmp = tempfile::Builder::new()
        .suffix(".tmp")
        .tempfile_in(dir)
        .at(dir)?
        .into_temp_path();
    download(&file.url, &tmp).await?;
    let size = fs::metadata(&tmp).at(&tmp)?.len();
    let wrong = |what: String| {
        Error::invalid(format!(
            "{} was {what}, so it's been left out in case it's corrupt; try again",
            file.url
        ))
    };
    if let Some(expected) = file.size
        && expected != size
    {
        return Err(wrong(format!("{size} bytes rather than {expected}")));
    }
    if let Some(expected) = &file.sha1 {
        let found = sha1_of(&tmp)?;
        if !found.eq_ignore_ascii_case(expected) {
            return Err(wrong(format!("not the file expected (sha1 {found})")));
        }
    }
    if file.executable {
        make_executable(&tmp)?;
    }
    tmp.persist(&dest).map_err(|e| e.error).at(&dest)?;
    Ok(size)
}

async fn download(url: &str, dest: &Path) -> Result<()> {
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

mod steps;

#[cfg(test)]
mod tests;
