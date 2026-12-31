//! Installing what games need in their own folders before their mods work,
//! with the game setups that are on for them; see [`crate::game_setup`].

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Serialize;

use super::provision::{download, make_executable};
use super::{Patchwork, not_installed, windows_build};
use crate::deploy::Os;
use crate::error::IoContext;
use crate::event::Event;
use crate::ext::Hook;
use crate::fix::{Blocker, Fix};
use crate::game::GameDef;
use crate::game_setup::{GameSetup, GameSetupContext, Install, Installed};
use crate::issue::Issue;
use crate::launch;
use crate::provision::EnvValue;
use crate::relpath::RelPath;
use crate::{Error, Result, tr};

/// How many lines of what an installer printed go in the error when it
/// fails.
const OUTPUT_LINES: usize = 25;

/// One of a game's setups, and whether it's installed; see
/// [`Patchwork::game_setups`].
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameSetupStatus {
    /// Its hook id.
    pub id: String,
    /// What it installs.
    pub name: String,
    pub installed: Installed,
    /// The version the profile it was asked for picks, if it picks one
    /// (see [`GameSetup::version_axis`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wanted: Option<String>,
    /// Whether it has to be installed, or `wanted` installed in place of
    /// what is, before that profile can be deployed.
    pub needed: bool,
    /// Its website, where the user can get it themselves (see
    /// [`GameSetup::page`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
}

/// What [`Patchwork::set_up_game`] installed.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetUp {
    pub name: String,
    pub version: String,
}

impl Patchwork {
    /// The game setups that are on for `def`, in id order.
    fn game_setups_on(&self, def: &GameDef) -> Vec<(&str, &Hook<dyn GameSetup>)> {
        self.game_setups
            .iter()
            .filter(|(_, hook)| self.hook_on(def, hook.ext, hook.name))
            .map(|(id, hook)| (id.as_str(), hook))
            .collect()
    }

    /// The names of the game setups extension `ext` has.
    pub(super) fn game_setup_names(&self, ext: &str) -> impl Iterator<Item = &'static str> {
        self.game_setups
            .values()
            .filter(move |h| h.ext == ext)
            .map(|h| h.name)
    }

    /// Whether each of `def`'s game setups is installed in `path`, and is
    /// the version `picks` (a profile's, from
    /// [`EnvDefs::picks`](crate::game::EnvDefs::picks)) asks for. One that
    /// can't tell is left out, with a warning, so a setup that's broken
    /// doesn't stop the game being deployed.
    fn setup_statuses(
        &self,
        def: &GameDef,
        path: &Path,
        picks: &BTreeMap<String, String>,
    ) -> Vec<GameSetupStatus> {
        let empty = toml::Table::new();
        let mut statuses = Vec::new();
        for (id, hook) in self.game_setups_on(def) {
            let config = def.hook_config(hook.ext, hook.name).unwrap_or(&empty);
            let ctx = setup_context(def, config, path);
            let name = hook.hook.name();
            let wanted = hook
                .hook
                .version_axis()
                .filter(|axis| def.env.get(axis).is_some())
                .and_then(|axis| picks.get(axis))
                .cloned();
            match hook.hook.status(&ctx) {
                Ok(installed) => statuses.push(GameSetupStatus {
                    id: id.to_owned(),
                    name,
                    needed: match (&installed, &wanted) {
                        (Installed::Missing, _) => true,
                        // one whose version can't be told is taken to be it
                        (Installed::Present { version: Some(v) }, Some(wanted)) => {
                            !hook.hook.is_version(v, wanted)
                        }
                        _ => false,
                    },
                    installed,
                    wanted,
                    page: hook.hook.page(),
                }),
                Err(e) => self.reporter.report(Event::Warning(tr!(
                    "game-setup-unknown",
                    name = name,
                    error = e.to_string()
                ))),
            }
        }
        statuses
    }

    /// The version each of `def`'s setups that picks its version with an
    /// `[env]` axis has installed in the game's folder, by that axis. Ones
    /// that aren't installed, or can't tell, are left out.
    pub(super) fn installed_setup_versions(
        &self,
        def: &GameDef,
    ) -> Result<BTreeMap<String, String>> {
        let mut found = BTreeMap::new();
        let Some(install) = self.game_install(&def.id)? else {
            return Ok(found);
        };
        let empty = toml::Table::new();
        for (_, hook) in self.game_setups_on(def) {
            let Some(axis) = hook
                .hook
                .version_axis()
                .filter(|a| def.env.get(a).is_some())
            else {
                continue;
            };
            let config = def.hook_config(hook.ext, hook.name).unwrap_or(&empty);
            let ctx = setup_context(def, config, &install.path);
            if let Ok(Installed::Present { version: Some(v) }) = hook.hook.status(&ctx) {
                found.insert(axis.to_owned(), v);
            }
        }
        Ok(found)
    }

    /// Whether each of `game`'s setups is installed in its folder. Empty
    /// if it has none, or if it isn't set up here.
    pub fn game_setups(&self, game: &str) -> Result<Vec<GameSetupStatus>> {
        self.game_setups_for(game, &BTreeMap::new())
    }

    /// [`Patchwork::game_setups`], for a profile that picks `picks`.
    fn game_setups_for(
        &self,
        game: &str,
        picks: &BTreeMap<String, String>,
    ) -> Result<Vec<GameSetupStatus>> {
        let registry = self.registry();
        let def = &registry.game(game)?.value;
        Ok(match self.game_install(game)? {
            Some(install) => self.setup_statuses(def, &install.path, picks),
            None => Vec::new(),
        })
    }

    /// Stops a deploy of `def` to `path`, for a profile that picks `picks`,
    /// while something it needs there isn't, or is another version than
    /// it picks, with the fix that installs it.
    pub(super) fn check_game_setups(
        &self,
        def: &GameDef,
        path: &Path,
        picks: &BTreeMap<String, String>,
    ) -> Result<()> {
        let Some(needed) = self
            .setup_statuses(def, path, picks)
            .into_iter()
            .find(|s| s.needed)
        else {
            return Ok(());
        };
        let game = def.name.as_str();
        let name = needed.name.as_str();
        let fix = set_up_fix(def, &needed);
        let page = page_fix(&needed);
        let blocked = |message, title, detail, fix| {
            Error::blocked_by(
                message,
                Blocker::with_fixes(
                    title,
                    detail,
                    [fix].into_iter().chain(page.clone()).collect(),
                ),
            )
        };
        Err(match (&needed.installed, &needed.wanted) {
            (
                Installed::Present {
                    version: Some(installed),
                },
                Some(wanted),
            ) => {
                let (installed, wanted) = (installed.as_str(), wanted.as_str());
                blocked(
                    tr!(
                        "game-setup-wrong-version",
                        game = game,
                        name = name,
                        installed = installed,
                        wanted = wanted
                    ),
                    tr!(
                        "game-setup-wrong-version-title",
                        game = game,
                        name = name,
                        installed = installed,
                        wanted = wanted
                    ),
                    tr!(
                        "game-setup-wrong-version-detail",
                        game = game,
                        name = name,
                        installed = installed,
                        wanted = wanted
                    ),
                    fix,
                )
            }
            _ => blocked(
                tr!("game-setup-missing", game = game, name = name),
                tr!("game-setup-missing-title", game = game, name = name),
                tr!("game-setup-missing-detail", game = game, name = name),
                fix,
            ),
        })
    }

    /// An issue for each of `def`'s setups that isn't installed in its
    /// folder, or is another version than `picks` (the profile's) asks
    /// for, if it's set up here. Only for a profile that's deployed there:
    /// until one is, it doesn't matter (deploying asks for it then), and a
    /// profile synced to a computer it isn't played on shouldn't nag.
    pub(super) fn game_setup_issues(
        &self,
        def: &GameDef,
        picks: &BTreeMap<String, String>,
    ) -> Result<Vec<Issue>> {
        Ok(self
            .game_setups_for(&def.id, picks)?
            .into_iter()
            .filter(|s| s.needed)
            .map(|s| {
                let issue = match (&s.installed, &s.wanted) {
                    (
                        Installed::Present {
                            version: Some(installed),
                        },
                        Some(wanted),
                    ) => Issue::game_setup_version(&def.name, &s.id, &s.name, installed, wanted),
                    _ => Issue::game_setup_missing(&def.name, &s.id, &s.name),
                };
                Issue {
                    fix: Some(set_up_fix(def, &s)),
                    other_fixes: page_fix(&s).into_iter().collect(),
                    ..issue
                }
            })
            .collect())
    }

    /// What the game setup that's on for `def` and picks its version with
    /// `[env]` axis `axis` can install, newest first. `None` if none does,
    /// or the game isn't set up here.
    pub(super) async fn setup_env_values(
        &self,
        def: &GameDef,
        axis: &str,
    ) -> Result<Option<Vec<EnvValue>>> {
        let Some((_, hook)) = self
            .game_setups_on(def)
            .into_iter()
            .find(|(_, hook)| hook.hook.version_axis() == Some(axis))
        else {
            return Ok(None);
        };
        let Some(install) = self.game_install(&def.id)? else {
            return Ok(None);
        };
        let empty = toml::Table::new();
        let config = def.hook_config(hook.ext, hook.name).unwrap_or(&empty);
        let ctx = setup_context(def, config, &install.path);
        hook.hook.versions(&ctx).await.map(Some)
    }

    /// Installs `version` of `game`'s setup `setup` (by hook id; `None` for
    /// its first) into its folder, in place of whatever version is there,
    /// or its newest version if `version` is `None`. This changes the
    /// game's own files, which undeploying doesn't take back out.
    pub async fn set_up_game(
        &self,
        game: &str,
        setup: Option<&str>,
        version: Option<&str>,
    ) -> Result<SetUp> {
        let registry = self.registry();
        let def = &registry.game(game)?.value;
        let install = self.game_install(game)?.ok_or_else(|| not_installed(def))?;
        let path = install.path.as_path();
        let on = self.game_setups_on(def);
        let found = match setup {
            Some(id) => on.into_iter().find(|(i, _)| *i == id),
            None => on.into_iter().next(),
        };
        let Some((_, hook)) = found else {
            return Err(Error::invalid(match setup {
                Some(id) => tr!("no-such-game-setup", game = def.name.as_str(), id = id),
                None => tr!("no-game-setup", game = def.name.as_str()),
            }));
        };
        let empty = toml::Table::new();
        let config = def.hook_config(hook.ext, hook.name).unwrap_or(&empty);
        let ctx = setup_context(def, config, path);
        let name = hook.hook.name();
        let plan = hook.hook.plan(&ctx, version).await?;
        self.reporter.report(Event::Fetching {
            name: format!("{name} {}", plan.version),
        });
        let tmp = tempfile::Builder::new()
            .suffix(".zip")
            .tempfile()
            .at(&std::env::temp_dir())?
            .into_temp_path();
        download(&plan.url, &tmp, None).await?;
        let size = fs::metadata(&tmp).at(&tmp)?.len();
        if let Some(expected) = plan.size
            && expected != size
        {
            return Err(Error::invalid(tr!(
                "runtime-file-size",
                url = plan.url.as_str(),
                size = size,
                expected = expected
            )));
        }
        self.reporter.report(Event::Building {
            step: tr!("game-setup-installing", name = name.as_str()),
        });
        install_into(path, &tmp, &plan, &name, launch::fhs_wrapper(Os::current()))?;
        match hook.hook.status(&ctx)? {
            Installed::Missing => {
                return Err(Error::invalid(tr!(
                    "game-setup-still-missing",
                    name = name.as_str()
                )));
            }
            Installed::Present {
                version: Some(installed),
            } if version.is_some_and(|v| !hook.hook.is_version(&installed, v)) => {
                return Err(Error::invalid(tr!(
                    "game-setup-still-wrong",
                    name = name.as_str(),
                    installed = installed,
                    wanted = plan.version.as_str()
                )));
            }
            Installed::Present { .. } => {}
        }
        Ok(SetUp {
            name,
            version: plan.version,
        })
    }
}

fn setup_context<'a>(
    def: &'a GameDef,
    config: &'a toml::Table,
    path: &'a Path,
) -> GameSetupContext<'a> {
    let os = Os::current();
    GameSetupContext {
        game: def,
        config,
        path,
        os,
        wine: os != Os::Windows && windows_build(def, path),
    }
}

/// Opens the setup's website, for getting it there instead, if it has one.
fn page_fix(status: &GameSetupStatus) -> Option<Fix> {
    status.page.as_ref().map(|url| Fix::OpenPage {
        name: status.name.clone(),
        url: url.clone(),
    })
}

fn set_up_fix(def: &GameDef, status: &GameSetupStatus) -> Fix {
    Fix::SetUpGame {
        game: def.id.clone(),
        setup: status.id.clone(),
        name: status.name.clone(),
        version: status.wanted.clone(),
    }
}

/// Does what `plan` says in the game's folder `path`, with the zip it
/// downloaded at `zip`, running its program through `fhs` if there is one
/// (see [`launch::fhs_wrapper`]).
fn install_into(
    path: &Path,
    zip: &Path,
    plan: &Install,
    name: &str,
    fhs: Option<PathBuf>,
) -> Result<()> {
    for rel in &plan.remove {
        let gone = rel.under(path);
        match fs::symlink_metadata(&gone) {
            Ok(m) if m.is_dir() => fs::remove_dir_all(&gone).at(&gone)?,
            Ok(_) => fs::remove_file(&gone).at(&gone)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e).at(&gone),
        }
    }
    unpack(path, zip, &plan.prefix)?;
    if let Some(run) = &plan.run {
        let program = run.program.under(path);
        if !program.is_file() {
            return Err(Error::invalid(tr!(
                "game-setup-no-program",
                name = name,
                path = program.display().to_string()
            )));
        }
        make_executable(&program)?;
        // the installer's a program for the usual Linux file layout, which
        // NixOS needs steam-run for, as with Java
        let mut command = match fhs {
            Some(fhs) => {
                let mut command = Command::new(fhs);
                command.arg(&program);
                command
            }
            None => Command::new(&program),
        };
        let output = command
            .args(&run.args)
            .current_dir(path)
            .output()
            .at(&program)?;
        if !output.status.success() {
            let mut printed = String::from_utf8_lossy(&output.stdout).into_owned();
            printed.push_str(&String::from_utf8_lossy(&output.stderr));
            let lines: Vec<&str> = printed.lines().collect();
            let tail = lines[lines.len().saturating_sub(OUTPUT_LINES)..].join("\n");
            let log = run
                .log
                .as_ref()
                .map(|l| l.under(path).display().to_string())
                // selects the message's form without one
                .unwrap_or_else(|| "none".to_owned());
            return Err(Error::invalid(tr!(
                "game-setup-failed",
                name = name,
                status = output.status.to_string(),
                output = tail,
                log = log
            )));
        }
    }
    Ok(())
}

/// Unpacks the files under `prefix` in `zip` over `path`, without it.
/// Files already there are replaced, rather than written through, so a
/// file hard-linked elsewhere is left as it was there.
fn unpack(path: &Path, zip: &Path, prefix: &str) -> Result<()> {
    let bad = |e: zip::result::ZipError| Error::parse(zip, e);
    let mut archive = zip::ZipArchive::new(File::open(zip).at(zip)?).map_err(bad)?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(bad)?;
        if !entry.is_file() {
            continue;
        }
        let name = entry.name().map_err(bad)?.into_owned();
        let Some(rest) = name.strip_prefix(prefix) else {
            continue;
        };
        let rel = RelPath::new(rest).map_err(|e| Error::parse(zip, e))?;
        let dest = rel.under(path);
        if let Some(dir) = dest.parent() {
            fs::create_dir_all(dir).at(dir)?;
        }
        match fs::remove_file(&dest) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e).at(&dest),
            _ => {}
        }
        let mut out = File::create(&dest).at(&dest)?;
        io::copy(&mut entry, &mut out).at(&dest)?;
        drop(out);
        if entry.unix_mode().is_some_and(|m| m & 0o111 != 0) {
            make_executable(&dest)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
