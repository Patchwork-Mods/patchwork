//! Moving a profile to something else for the game's `[env]` axes, like
//! another Minecraft version or mod loader, seeing first what that does to
//! its mods.
//!
//! [`Patchwork::plan_migration`] resolves every mod for what the profile
//! would run on, without saving or downloading anything, and says for each
//! of the profile's own mods whether it stays as it is, moves to another
//! version, or has nothing that fits (itself, or a dependency it needs).
//! [`Patchwork::migrate`] then makes the move, with what the user chose to
//! do about the ones that don't fit, and relocks. If relocking fails,
//! everything goes back to how it was, so a profile is never left picking
//! one thing and locked for another.
//!
//! For a mod with nothing that fits, the plan looks for another of the same
//! name that does (a port to the other loader, say) by searching the game's
//! sources for it, and offers that as its [`ModMigration::replacement`].
//! A mod the user picks themselves is checked the same way, with
//! [`Patchwork::check_replacement`].
//!
//! Games whose version is found out from the install rather than picked
//! (most Steam games) move when the game updates instead: a plan with no
//! picks resolves every mod for the version installed now, and says how
//! that differs from the one deployed in [`MigrationPlan::game`]; see
//! [`Patchwork::game_update`].

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

use futures_util::{StreamExt, stream};
use serde::{Deserialize, Serialize};

use super::{LOCK_CONCURRENCY, Patchwork, set_pick};
use crate::environment::GameEnv;
use crate::fsutil;
use crate::game::EnvDefs;
use crate::lock::{Lockfile, mod_key, replace_dependencies};
use crate::migration_note::{MigrationContext, MigrationNote};
use crate::profile::{Profile, ProfileMod, ProfileRef};
use crate::relpath::RelPath;
use crate::search::{HiddenMods, SearchPage, SearchQuery};
use crate::source::{ModSpec, ResolvedMod, SourceContext};
use crate::{Error, Result, tr};

/// What moving a profile to other `[env]` picks would do; see
/// [`Patchwork::plan_migration`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationPlan {
    /// What the profile runs on now, each axis's pick or default.
    pub from: BTreeMap<String, String>,
    /// What it would run on.
    pub to: BTreeMap<String, String>,
    /// The profile's own picks after the move, which is what
    /// [`Patchwork::migrate`] is given back.
    pub picks: BTreeMap<String, String>,
    /// The profile's own mods, in its order.
    pub mods: Vec<ModMigration>,
    /// Dependencies that would come in that aren't locked now, by name.
    pub added: Vec<String>,
    /// Locked dependencies nothing would need any more, by name.
    pub dropped: Vec<String>,
    /// For a game whose version is found out from the install, how it's
    /// changed since the profile was deployed, if it has.
    pub game: Option<GameUpdate>,
    /// What the game's extensions say about the move beyond its mods; see
    /// [`crate::migration_note`].
    pub notes: Vec<MigrationNote>,
}

/// A game, whose version is found out from its install rather than picked,
/// that's updated since a profile was deployed to it; see
/// [`Patchwork::game_update`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameUpdate {
    /// The version that was deployed to.
    pub from: String,
    /// The version installed now.
    pub to: String,
}

/// What a move does to one of the profile's own mods.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModMigration {
    pub name: String,
    /// Whether it's turned on now.
    pub enabled: bool,
    /// The version it's locked at now, if it's locked and has one.
    pub from: Option<String>,
    pub outcome: Outcome,
    /// For one that's on and has nothing that fits, another mod going by
    /// the same name that does, if one could be found.
    pub replacement: Option<Replacement>,
}

/// A mod that could take the place of one with nothing that fits; see
/// [`ModMigration::replacement`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Replacement {
    pub source: String,
    pub id: String,
    pub name: String,
    /// The version it'd be locked at, if its source says.
    pub version: Option<String>,
    /// Its page on its source's site.
    pub url: Option<String>,
}

/// Whether a mod the user picked could replace one; see
/// [`Patchwork::check_replacement`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum ReplacementCheck {
    /// It fits, with everything it needs.
    Fits(Replacement),
    /// It, or something it needs, has nothing that fits: why.
    NoFit { problems: Vec<String> },
}

impl Replacement {
    /// What [`Patchwork::migrate`] is told to do to put it in place.
    pub fn action(&self) -> ModAction {
        ModAction::Replace {
            source: self.source.clone(),
            id: self.id.clone(),
            name: self.name.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Outcome {
    /// It stays at the version it's locked at.
    Same,
    /// It moves to version `to` (`None` if its source doesn't say).
    Moves { to: Option<String> },
    /// It, or something it needs, has nothing that fits: each problem,
    /// worded.
    #[serde(rename_all = "camelCase")]
    NoFit { problems: Vec<String> },
    /// It's pinned to `version`, which doesn't fit. Unpinned, it'd move to
    /// `latest`; `None` if nothing fits then either.
    Pinned {
        version: String,
        latest: Option<String>,
    },
    /// It can't be looked up here (a local file on another computer), so it
    /// stays as it's locked.
    Kept,
}

impl Outcome {
    /// Whether the user has to say what to do about it before moving.
    pub fn needs_action(&self) -> bool {
        matches!(self, Outcome::NoFit { .. } | Outcome::Pinned { .. })
    }
}

/// What to do about a mod when a profile moves; see [`Patchwork::migrate`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ModAction {
    /// Turn it off, so it's left unlocked until it's turned back on.
    Disable,
    /// Take it out of the profile.
    Remove,
    /// Stop asking for the version it's pinned to.
    Unpin,
    /// Put another mod in its place (see [`ModMigration::replacement`]),
    /// keeping where it is in the profile, its folder, priority and
    /// whether it's on. It takes `name`, unless another mod has it.
    Replace {
        source: String,
        id: String,
        name: String,
    },
}

impl MigrationPlan {
    /// The folders its notes offer to back up, each once, for
    /// [`Patchwork::back_up_for_migration`].
    pub fn backup(&self) -> Vec<String> {
        let mut folders: Vec<String> = Vec::new();
        for folder in self.notes.iter().flat_map(|n| &n.backup) {
            if !folders.contains(folder) {
                folders.push(folder.clone());
            }
        }
        folders
    }

    /// Whether it changes what the profile runs on at all, or the game has
    /// updated under it.
    pub fn changes_env(&self) -> bool {
        self.from != self.to || self.game.is_some()
    }

    /// What to do about each mod that needs something done (see
    /// [`Outcome::needs_action`]): pinned ones unpinned where something
    /// newer fits, those with a [`ModMigration::replacement`] replaced,
    /// and `unfit` for the rest. Mods that are already off are left as
    /// they are.
    pub fn default_actions(&self, unfit: &ModAction) -> BTreeMap<String, ModAction> {
        self.mods
            .iter()
            .filter_map(|m| {
                let action = match &m.outcome {
                    Outcome::Pinned {
                        latest: Some(_), ..
                    } => ModAction::Unpin,
                    _ if !m.enabled && *unfit == ModAction::Disable => return None,
                    Outcome::NoFit { .. } | Outcome::Pinned { .. } => match &m.replacement {
                        Some(r) => r.action(),
                        None => unfit.clone(),
                    },
                    _ => return None,
                };
                Some((m.name.clone(), action))
            })
            .collect()
    }
}

/// How ready a profile is to move to something else for one of its game's
/// `[env]` axes; see [`Patchwork::env_readiness`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Readiness {
    /// How many of the profile's mods that are turned on have a version
    /// that fits.
    pub ready: usize,
    /// Those with nothing that fits, by name.
    pub unfit: Vec<String>,
    /// How many can't be told without resolving them (their source can't
    /// say, or couldn't be reached), which are in neither.
    pub unknown: usize,
}

impl Readiness {
    /// How many could be told about.
    pub fn known(&self) -> usize {
        self.ready + self.unfit.len()
    }
}

/// One mod as resolved for the plan, by key.
enum Resolved {
    Fits {
        version: Option<String>,
        name: String,
        dependencies: Vec<String>,
    },
    NoFit(String),
    /// Locked, and can't be looked up here.
    Kept {
        dependencies: Vec<String>,
    },
}

impl Patchwork {
    /// What moving `profile` to `picks` (for each axis, a value, or `None`
    /// for the game's default; axes left out stay as they are) would do to
    /// its mods. Every mod is looked up for what it'd run on, but nothing
    /// is saved or downloaded.
    pub async fn plan_migration(
        &self,
        profile: &ProfileRef,
        picks: &BTreeMap<String, Option<String>>,
    ) -> Result<MigrationPlan> {
        let loaded = self.load_profile(profile)?;
        let lock = self.load_lock(profile)?;
        let target = self.moved(&loaded, picks)?;
        let registry = self.registry();
        let defs = &registry.game(&loaded.game)?.value.env;
        let from = defs.picks(&loaded.env);
        let to = defs.picks(&target.env);
        drop(registry);

        let game = self.game_update_of(profile, &target)?;
        let resolved = self.resolve_for_plan(&target, lock.as_ref()).await?;
        let locked_version = |key: &str| {
            lock.as_ref()
                .and_then(|l| l.mods.iter().find(|m| m.has_key(key)))
                .map(|m| m.version.clone())
        };
        let name_of = |key: &str| match resolved.get(key) {
            Some(Resolved::Fits { name, .. }) => name.clone(),
            _ => lock
                .as_ref()
                .and_then(|l| l.mods.iter().find(|m| m.has_key(key)))
                .map_or_else(|| key.to_owned(), |m| m.name.clone()),
        };

        let mut mods = Vec::new();
        // everything the profile's mods would bring in, by key
        let mut needed: HashSet<String> = HashSet::new();
        for m in &loaded.mods {
            let key = mod_key(&m.source, &m.id);
            let from = locked_version(&key).flatten();
            let mut problems = Vec::new();
            let outcome = match resolved.get(&key) {
                Some(Resolved::Kept { .. }) => Outcome::Kept,
                Some(Resolved::NoFit(message)) => match &m.version {
                    Some(version) => Outcome::Pinned {
                        version: version.clone(),
                        latest: match resolved.get(&unpinned_key(&key)) {
                            Some(Resolved::Fits { version, .. }) => {
                                Some(version.clone().unwrap_or_default())
                            }
                            _ => None,
                        },
                    },
                    None => {
                        problems.push(message.clone());
                        Outcome::NoFit {
                            problems: Vec::new(),
                        }
                    }
                },
                // filled in with what it needs below
                Some(Resolved::Fits { version, .. }) => match locked_version(&key) {
                    Some(locked) if locked == *version => Outcome::Same,
                    _ => Outcome::Moves {
                        to: version.clone(),
                    },
                },
                None => Outcome::Kept,
            };
            // What it needs, as resolved: a pinned one that doesn't fit is
            // followed as it'd be unpinned.
            let start = match &outcome {
                Outcome::Pinned { .. } => unpinned_key(&key),
                _ => key.clone(),
            };
            let mut seen = HashSet::new();
            let mut todo = vec![(start, None::<String>)];
            while let Some((key, by)) = todo.pop() {
                if !seen.insert(key.clone()) {
                    continue;
                }
                // A dependency that's one of the profile's mods, pinned to a
                // version that doesn't fit, is followed as it'd be unpinned,
                // which is what it's done with unless the user says
                // otherwise.
                let looked_up = match resolved.get(&key) {
                    Some(Resolved::NoFit(_))
                        if by.is_some()
                            && matches!(
                                resolved.get(&unpinned_key(&key)),
                                Some(Resolved::Fits { .. })
                            ) =>
                    {
                        unpinned_key(&key)
                    }
                    _ => key.clone(),
                };
                let dependencies = match resolved.get(&looked_up) {
                    Some(Resolved::Fits { dependencies, .. })
                    | Some(Resolved::Kept { dependencies }) => dependencies,
                    Some(Resolved::NoFit(message)) => {
                        if let Some(by) = &by {
                            problems.push(tr!(
                                "no-fit-needed-by",
                                message = message.as_str(),
                                by = by.as_str()
                            ));
                        }
                        continue;
                    }
                    None => continue,
                };
                if by.is_some() {
                    needed.insert(key.clone());
                }
                let name = name_of(&key);
                for dep in dependencies {
                    todo.push((dep.clone(), Some(name.clone())));
                }
            }
            let outcome = match outcome {
                // unpinned, it'd still need something that doesn't fit
                Outcome::Pinned { version, .. } if !problems.is_empty() => Outcome::Pinned {
                    version,
                    latest: None,
                },
                Outcome::Pinned { .. } | Outcome::Kept => outcome,
                _ if !problems.is_empty() => Outcome::NoFit { problems },
                outcome => outcome,
            };
            mods.push(ModMigration {
                name: m.name.clone(),
                enabled: m.enabled,
                from,
                outcome,
                replacement: None,
            });
        }

        // Replacements for the ones that are on and have nothing that fits,
        // gathered first, as with `env_readiness`.
        let mut finding = Vec::new();
        let mut finding_for = Vec::new();
        for (i, (m, planned)) in loaded.mods.iter().zip(&mods).enumerate() {
            if m.enabled
                && matches!(
                    planned.outcome,
                    Outcome::NoFit { .. } | Outcome::Pinned { latest: None, .. }
                )
            {
                finding.push(self.find_replacement(&target, m, &to));
                finding_for.push(i);
            }
        }
        let found: Vec<Option<Replacement>> = stream::iter(finding)
            .buffered(LOCK_CONCURRENCY)
            .collect()
            .await;
        for (i, replacement) in finding_for.into_iter().zip(found) {
            mods[i].replacement = replacement;
        }

        let own: HashSet<String> = loaded
            .mods
            .iter()
            .map(|m| mod_key(&m.source, &m.id))
            .collect();
        let locked: HashSet<String> = lock.iter().flat_map(|l| &l.mods).map(|m| m.key()).collect();
        let mut added: Vec<String> = needed
            .iter()
            .filter(|k| !own.contains(*k) && !locked.contains(*k))
            .map(|k| name_of(k))
            .collect();
        added.sort();
        let mut dropped: Vec<String> = lock
            .iter()
            .flat_map(|l| &l.mods)
            // ones with nothing that fits are among their mods' problems
            .filter(|m| !matches!(resolved.get(&m.key()), Some(Resolved::NoFit(_))))
            .filter(|m| !own.contains(&m.key()) && !needed.contains(&m.key()))
            .map(|m| m.name.clone())
            .collect();
        dropped.sort();
        let notes = self
            .migration_notes(profile, &target, &from, &to, game.as_ref())
            .await?;
        Ok(MigrationPlan {
            from,
            to,
            picks: target.env,
            mods,
            added,
            dropped,
            game,
            notes,
        })
    }

    /// What the hooks that are on for `target`'s game say about moving
    /// `profile` from `from` to `to` (as `target` has it), with the
    /// folders they offer to back up that aren't there or are empty left
    /// out.
    async fn migration_notes(
        &self,
        profile: &ProfileRef,
        target: &Profile,
        from: &BTreeMap<String, String>,
        to: &BTreeMap<String, String>,
        game: Option<&GameUpdate>,
    ) -> Result<Vec<MigrationNote>> {
        let (mut from, mut to) = (from.clone(), to.clone());
        if let Some(game) = game {
            from.insert(EnvDefs::VERSION.to_owned(), game.from.clone());
            to.insert(EnvDefs::VERSION.to_owned(), game.to.clone());
        }
        if from == to {
            return Ok(Vec::new());
        }
        let hooks: Vec<_> = {
            let registry = self.registry();
            let def = &registry.game(&target.game)?.value;
            self.migration_notes
                .values()
                .filter(|hook| self.hook_on(def, hook.ext, hook.name))
                .map(|hook| (hook.ext, hook.name, hook.hook.clone()))
                .collect()
        };
        if hooks.is_empty() {
            return Ok(Vec::new());
        }
        let version = match (from.get(EnvDefs::VERSION), to.get(EnvDefs::VERSION)) {
            (Some(a), Some(b)) if a != b => self.order_versions(profile, a, b).await,
            _ => None,
        };
        let root = self.target_root(&self.deploy_target(target)?)?;
        let has_something = |folder: &str| {
            let Ok(rel) = RelPath::new(folder) else {
                return false;
            };
            root.as_ref().is_some_and(|root| {
                std::fs::read_dir(rel.under(root)).is_ok_and(|mut d| d.next().is_some())
            })
        };
        let registry = self.registry();
        let def = &registry.game(&target.game)?.value;
        let empty = toml::Table::new();
        let mut notes = Vec::new();
        for (ext, name, hook) in hooks {
            let config = def.hook_config(ext, name).unwrap_or(&empty);
            let ctx = MigrationContext::new(def, config, &from, &to, version);
            for mut note in hook.notes(&ctx) {
                let asked = !note.backup.is_empty();
                note.backup.retain(|f| has_something(f));
                if asked && note.backup.is_empty() {
                    continue;
                }
                notes.push(note);
            }
        }
        Ok(notes)
    }

    /// How game version `b` compares with `a`: by where they are in what
    /// the game can be set up with, if both are there, otherwise by their
    /// numbers.
    async fn order_versions(&self, profile: &ProfileRef, a: &str, b: &str) -> Option<Ordering> {
        if let Ok(Some(values)) = self.env_values(profile, EnvDefs::VERSION).await {
            let at = |v: &str| values.iter().position(|x| x.value == v);
            // newest first
            if let (Some(a), Some(b)) = (at(a), at(b)) {
                return Some(a.cmp(&b));
            }
        }
        crate::version::compare(b, a)
    }

    /// Copies `folders` (under the game's or instance's folder that
    /// `profile` deploys to, as [`MigrationPlan::backup`] gives them) into
    /// a new folder in the backups, before a move whose notes offer it.
    /// Returns that folder, or `None` if there was nothing to copy.
    pub fn back_up_for_migration(
        &self,
        profile: &ProfileRef,
        folders: &[String],
    ) -> Result<Option<PathBuf>> {
        let loaded = self.load_profile(profile)?;
        let Some(root) = self.target_root(&self.deploy_target(&loaded)?)? else {
            return Ok(None);
        };
        let stamp = jiff::Zoned::now().strftime("%Y-%m-%d %H%M%S").to_string();
        let dir = self
            .paths
            .backups()
            .join("before-switching")
            .join(profile.to_string())
            .join(stamp);
        let mut copied = false;
        for folder in folders {
            let rel = RelPath::new(folder).map_err(Error::Invalid)?;
            let from = rel.under(&root);
            if !from.is_dir() {
                continue;
            }
            fsutil::copy_dir(&from, &rel.under(&dir))?;
            copied = true;
        }
        Ok(copied.then_some(dir))
    }

    /// How the game `profile` is deployed to has updated since it was, for
    /// a game whose version is found out from its install rather than
    /// picked: `None` if the profile picks it, isn't what's deployed, or
    /// either version isn't known. [`Patchwork::plan_migration`] with no
    /// picks says what that does to its mods, and [`Patchwork::migrate`]
    /// moves them.
    pub fn game_update(&self, profile: &ProfileRef) -> Result<Option<GameUpdate>> {
        self.game_update_of(profile, &self.load_profile(profile)?)
    }

    /// [`Patchwork::game_update`] for `profile` as `loaded`.
    pub(super) fn game_update_of(
        &self,
        profile: &ProfileRef,
        loaded: &Profile,
    ) -> Result<Option<GameUpdate>> {
        let picked = self
            .registry()
            .game(&loaded.game)?
            .value
            .env
            .picks(&loaded.env)
            .contains_key(EnvDefs::VERSION);
        if picked {
            return Ok(None);
        }
        let state = self.deploy_state(&self.deploy_target(loaded)?)?;
        if state.profile.as_deref() != Some(profile.to_string().as_str()) {
            return Ok(None);
        }
        let Some(from) = state.env.and_then(|env| env.version) else {
            return Ok(None);
        };
        let Some(to) = self.env_of(loaded)?.and_then(|env| env.version) else {
            return Ok(None);
        };
        Ok((from != to).then_some(GameUpdate { from, to }))
    }

    /// Moves `profile` to `picks` (as [`Patchwork::plan_migration`] takes
    /// them), doing `actions` to the mods they name first, then relocks it
    /// for them, every mod moving to its newest version that fits, as the
    /// plan has them. With no picks, that's for the version of the game
    /// installed now. If relocking fails, the profile is put back as it was,
    /// unless it's only waiting on downloads the user has to start, which
    /// locking again picks up once they're done.
    pub async fn migrate(
        &self,
        profile: &ProfileRef,
        picks: &BTreeMap<String, Option<String>>,
        actions: &BTreeMap<String, ModAction>,
    ) -> Result<Lockfile> {
        let before = self.checkpoint()?;
        let loaded = self.load_profile(profile)?;
        let mut target = self.moved(&loaded, picks)?;
        let label = target.label();
        let mut removed = Vec::new();
        for (name, action) in actions {
            if let ModAction::Replace { source, id, .. } = action
                && target
                    .mods
                    .iter()
                    .any(|m| m.source == *source && m.id == *id)
            {
                return Err(Error::invalid(tr!("mod-already-there", profile = label)));
            }
            let free = |new: &str| !target.mods.iter().any(|m| m.name == new);
            let new_name = match action {
                ModAction::Replace { name: new, .. } if free(new) => Some(new.clone()),
                _ => None,
            };
            let m = target
                .find_mut(name)
                .ok_or_else(|| super::no_such_mod(&label, name))?;
            match action {
                ModAction::Disable => m.enabled = false,
                ModAction::Unpin => m.version = None,
                ModAction::Remove => removed.push(name.clone()),
                ModAction::Replace { source, id, .. } => {
                    *m = replaced(m, source, id, new_name);
                }
            }
        }
        target.mods.retain(|m| !removed.contains(&m.name));
        self.save_profile(profile, &target)?;
        match self.lock(profile, true).await {
            Ok(lock) => Ok(lock),
            Err(e @ Error::NeedsDownload(_)) => Err(e),
            Err(e) => {
                if let Some(edit) = self.edit_since(&before)? {
                    self.undo_edit(&edit)?;
                }
                Err(e)
            }
        }
    }

    /// For each of `candidates` (an axis and values it could be given, the
    /// others staying as they are), how many of `profile`'s mods that are
    /// turned on have a version that fits it, going by what each one's
    /// source says ([`crate::source::Source::fits`]) rather than resolving
    /// them, so it's quick enough to show next to every version of the
    /// game. Values that can't be picked, or that leave nothing to go on
    /// (an install whose version isn't known, say), are left out.
    pub async fn env_readiness(
        &self,
        profile: &ProfileRef,
        candidates: &BTreeMap<String, Vec<String>>,
    ) -> Result<BTreeMap<String, BTreeMap<String, Readiness>>> {
        let loaded = self.load_profile(profile)?;
        let mut envs: Vec<GameEnv> = Vec::new();
        // the axis and value each of `envs` is for
        let mut slots: Vec<(&str, &str)> = Vec::new();
        for (axis, values) in candidates {
            for value in values {
                let picks = BTreeMap::from([(axis.clone(), Some(value.clone()))]);
                let Ok(target) = self.moved(&loaded, &picks) else {
                    continue;
                };
                if let Some(env) = self.env_of(&target)? {
                    envs.push(env);
                    slots.push((axis, value));
                }
            }
        }
        let mut found: BTreeMap<String, BTreeMap<String, Readiness>> = BTreeMap::new();
        for (axis, value) in &slots {
            found
                .entry((*axis).to_owned())
                .or_default()
                .insert((*value).to_owned(), Readiness::default());
        }
        if envs.is_empty() {
            return Ok(found);
        }

        let env = self.env_of(&loaded)?;
        let mods: Vec<_> = loaded.mods.iter().filter(|m| m.enabled).collect();
        // Gathered first, as a stream mapping them over borrowed mods isn't
        // Send for every lifetime, which a Tauri command needs.
        let mut asking = Vec::new();
        for m in &mods {
            asking.push(self.mod_fits(&loaded, env.as_ref(), m, &envs));
        }
        let mut answers: Vec<Result<Option<Vec<bool>>>> = stream::iter(asking)
            .buffered(LOCK_CONCURRENCY)
            .collect()
            .await;
        // Offline, say: nothing could be told, which is worth saying.
        if answers.iter().all(Result::is_err)
            && let Some(Err(e)) = answers.pop()
        {
            return Err(e);
        }
        for (m, answer) in mods.iter().zip(answers) {
            let answer = answer
                .ok()
                .flatten()
                .filter(|fits| fits.len() == envs.len());
            for (i, (axis, value)) in slots.iter().enumerate() {
                let readiness = found
                    .get_mut(*axis)
                    .and_then(|values| values.get_mut(*value))
                    .expect("every slot has an entry");
                match answer.as_ref().map(|fits| fits[i]) {
                    Some(true) => readiness.ready += 1,
                    Some(false) => readiness.unfit.push(m.name.clone()),
                    None => readiness.unknown += 1,
                }
            }
        }
        Ok(found)
    }

    /// What `m`'s source says of which of `envs` it fits, for
    /// [`Patchwork::env_readiness`]; `loaded` runs on `env` now.
    async fn mod_fits(
        &self,
        loaded: &Profile,
        env: Option<&GameEnv>,
        m: &ProfileMod,
        envs: &[GameEnv],
    ) -> Result<Option<Vec<bool>>> {
        let source = self.source(&m.source)?;
        let registry = self.registry();
        let game = &registry.game(&loaded.game)?.value;
        let settings = self.settings();
        let ctx = SourceContext {
            game,
            config: game.sources.get(&m.source),
            settings: settings.source(&m.source),
            env,
            links: registry.links(),
        };
        source.fits(&ctx, &m.id, envs).await
    }

    /// `loaded` as it'd be with `picks` picked.
    fn moved(&self, loaded: &Profile, picks: &BTreeMap<String, Option<String>>) -> Result<Profile> {
        let registry = self.registry();
        let defs = &registry.game(&loaded.game)?.value.env;
        let mut target = loaded.clone();
        for (axis, value) in picks {
            let value = value.as_deref().map(str::trim).filter(|v| !v.is_empty());
            set_pick(defs, &mut target.env, axis, value)?;
        }
        Ok(target)
    }

    /// Resolves `target`'s mods and everything they need, by key, without
    /// downloading anything. A pinned mod that doesn't fit is resolved
    /// unpinned too, under [`unpinned_key`].
    async fn resolve_for_plan(
        &self,
        target: &Profile,
        lock: Option<&Lockfile>,
    ) -> Result<HashMap<String, Resolved>> {
        let replacements = target.replacements();
        let mut results: HashMap<String, Resolved> = HashMap::new();
        let mut level: Vec<(String, ModSpec, Option<String>)> = target
            .mods
            .iter()
            .map(|m| {
                let spec = ModSpec {
                    source: m.source.clone(),
                    id: m.id.clone(),
                    version: m.version.clone(),
                };
                (mod_key(&m.source, &m.id), spec, Some(m.name.clone()))
            })
            .collect();
        let mut seen: HashSet<String> = HashSet::new();
        while !level.is_empty() {
            let todo: Vec<_> = level
                .into_iter()
                .filter(|(key, ..)| seen.insert(key.clone()))
                .collect();
            let done: Vec<(String, Option<String>, Result<Resolved>)> = stream::iter(todo)
                .map(|(key, spec, name)| {
                    let replacements = &replacements;
                    async move {
                        let result = self
                            .resolve_planned(target, &spec, name.as_deref(), lock, replacements)
                            .await;
                        (key, spec.version, result)
                    }
                })
                .buffered(LOCK_CONCURRENCY)
                .collect()
                .await;
            level = Vec::new();
            for (key, pinned, result) in done {
                let resolved = result?;
                match &resolved {
                    Resolved::Fits { dependencies, .. } | Resolved::Kept { dependencies } => {
                        for dep in dependencies {
                            if let Some((source, id)) = dep.split_once(':') {
                                let spec = ModSpec {
                                    source: source.to_owned(),
                                    id: id.to_owned(),
                                    version: None,
                                };
                                level.push((dep.clone(), spec, None));
                            }
                        }
                    }
                    Resolved::NoFit(_) => {
                        if let (Some(_), Some((source, id))) = (pinned, key.split_once(':'))
                            && !key.ends_with(UNPINNED)
                        {
                            let spec = ModSpec {
                                source: source.to_owned(),
                                id: id.to_owned(),
                                version: None,
                            };
                            level.push((unpinned_key(&key), spec, None));
                        }
                    }
                }
                results.insert(key, resolved);
            }
        }
        Ok(results)
    }

    /// One mod for [`Patchwork::resolve_for_plan`].
    async fn resolve_planned(
        &self,
        target: &Profile,
        spec: &ModSpec,
        name: Option<&str>,
        lock: Option<&Lockfile>,
        replacements: &BTreeMap<String, String>,
    ) -> Result<Resolved> {
        let key = mod_key(&spec.source, &spec.id);
        if self.local_elsewhere(&spec.source, &spec.id)? {
            let dependencies = lock
                .and_then(|l| l.mods.iter().find(|m| m.has_key(&key)))
                .map(|m| m.dependencies.clone())
                .unwrap_or_default();
            return Ok(Resolved::Kept { dependencies });
        }
        let label = name.map_or_else(|| key.clone(), str::to_owned);
        self.reporter
            .report(crate::event::Event::Resolving { name: label });
        let pinned = spec.version.is_some();
        let version = match &spec.version {
            Some(_) => None,
            None => self.channel_pick(target, spec, &key).await?,
        };
        let spec = ModSpec {
            version: version.or_else(|| spec.version.clone()),
            ..spec.clone()
        };
        match self.resolve(target, &spec).await {
            // A pinned version resolves whatever it's for, so whether it
            // fits is up to what it says it's for.
            Ok(resolved)
                if pinned && let Some(message) = self.unfit_pin(target, &key, &resolved)? =>
            {
                Ok(Resolved::NoFit(message))
            }
            Ok(resolved) => {
                let (dependencies, _) = replace_dependencies(
                    &mod_key(&spec.source, &resolved.id),
                    resolved
                        .dependencies
                        .iter()
                        .map(|d| mod_key(&d.source, &d.id))
                        .collect(),
                    replacements,
                );
                Ok(Resolved::Fits {
                    version: resolved.version,
                    name: name.map_or(resolved.name, str::to_owned),
                    dependencies,
                })
            }
            Err(Error::NoFit { message, .. }) => Ok(Resolved::NoFit(message)),
            Err(e) => Err(e),
        }
    }
}

impl Patchwork {
    /// Why `resolved`, a pinned version of `target`'s mod `key` (or a
    /// dependency's), doesn't fit what `target` runs on, going by the game
    /// versions and `[env]` values it says it's for (or the profile says
    /// for it); `None` if it fits, or there's no telling.
    fn unfit_pin(
        &self,
        target: &Profile,
        key: &str,
        resolved: &ResolvedMod,
    ) -> Result<Option<String>> {
        let Some(env) = self.env_of(target)? else {
            return Ok(None);
        };
        let name = resolved.name.as_str();
        let version = resolved.version.as_deref().unwrap_or_default();
        let supports = target
            .mods
            .iter()
            .find(|m| mod_key(&m.source, &m.id) == key)
            .and_then(|m| m.game_versions.as_ref())
            .or(resolved.game_versions.as_ref());
        let registry = self.registry();
        let game = &registry.game(&target.game)?.value;
        if let (Some(installed), Some(supports)) = (&env.version, supports)
            && supports.matches(installed) == Some(false)
        {
            return Ok(Some(tr!(
                "migration-pinned-game",
                name = name,
                version = version,
                game = game.name.as_str(),
                supports = supports.to_string(),
                installed = installed.as_str()
            )));
        }
        if let Some((axis, values)) = resolved.env.unmet(&env).first() {
            let axis_name = game.env_name(axis).unwrap_or_else(|| (*axis).to_owned());
            return Ok(Some(tr!(
                "migration-pinned-env",
                name = name,
                version = version,
                axis = axis_name,
                supports = crate::i18n::or_list(values),
                value = env.get(axis).unwrap_or_default()
            )));
        }
        Ok(None)
    }
}

impl Patchwork {
    /// Another mod going by `m`'s name that fits `target` (what `m`'s
    /// profile would run on, with `to` picked), with everything it needs:
    /// the best few found by searching the game's sources for its name,
    /// `m`'s own source first, are resolved for it. Searches that fail (a
    /// source that's offline or wants an API key) are passed over.
    async fn find_replacement(
        &self,
        target: &Profile,
        m: &ProfileMod,
        to: &BTreeMap<String, String>,
    ) -> Option<Replacement> {
        let mut sources: Vec<String> = self
            .search_sources(&target.game)
            .ok()?
            .into_iter()
            .map(str::to_owned)
            .collect();
        sources.sort_by_key(|s| *s != m.source);
        let taken: HashSet<String> = target
            .mods
            .iter()
            .map(|m| mod_key(&m.source, &m.id))
            .collect();
        // words a port's name can add to the name, like the loader it's for
        let mut extra: HashSet<String> = PORT_WORDS.iter().map(|w| (*w).to_owned()).collect();
        extra.extend(to.values().flat_map(|v| words(v)));
        let query = SearchQuery {
            text: Some(m.name.clone()),
            ..SearchQuery::default()
        };
        let env = self.env_of(target).ok().flatten();
        let mut candidates = Vec::new();
        for source in &sources {
            let Ok(page) = self
                .search_on(&target.game, source, &query, env.as_ref())
                .await
            else {
                continue;
            };
            let hidden = HiddenMods::of(&self.registry(), source).unwrap_or_default();
            for item in page.items.into_iter().take(SEARCHED) {
                if taken.contains(&mod_key(&item.source, &item.id)) || hidden.hides(&item.id) {
                    continue;
                }
                if let Some(rank) = name_match(&m.name, &item.name, &extra) {
                    candidates.push((rank, candidates.len(), item));
                }
            }
        }
        candidates.sort_by_key(|(rank, order, _)| (*rank, *order));
        for (_, _, item) in candidates.into_iter().take(TRIED) {
            let found = Replacement {
                source: item.source,
                id: item.id,
                name: item.name,
                version: None,
                url: item.url,
            };
            if let Ok(ReplacementCheck::Fits(replacement)) =
                self.try_replacement(target, m, found).await
            {
                return Some(replacement);
            }
        }
        None
    }

    /// Searches `source` for mods that could take the place of one of
    /// `profile`'s once it's moved to `picks` (as
    /// [`Patchwork::plan_migration`] takes them): those that run on what it
    /// would run on, for sources that can tell.
    pub async fn search_for_migration(
        &self,
        profile: &ProfileRef,
        picks: &BTreeMap<String, Option<String>>,
        source: &str,
        query: &SearchQuery,
    ) -> Result<SearchPage> {
        let target = self.moved(&self.load_profile(profile)?, picks)?;
        let env = self.env_of(&target)?;
        self.search_on(&target.game, source, query, env.as_ref())
            .await
    }

    /// Whether `found` could take the place of `profile`'s mod `name` once
    /// it's moved to `picks` (as [`Patchwork::plan_migration`] takes
    /// them): it, and everything it needs, has a version that fits. It's
    /// how a mod the user picked themselves is checked before it's offered
    /// as [`ModAction::Replace`]. `found.name` is what it's called (if
    /// empty, what its source calls it), and its `version` is filled in.
    pub async fn check_replacement(
        &self,
        profile: &ProfileRef,
        picks: &BTreeMap<String, Option<String>>,
        name: &str,
        mut found: Replacement,
    ) -> Result<ReplacementCheck> {
        let loaded = self.load_profile(profile)?;
        let target = self.moved(&loaded, picks)?;
        let label = target.label();
        let m = target
            .find(name)
            .ok_or_else(|| super::no_such_mod(&label, name))?;
        if target
            .mods
            .iter()
            .any(|o| o.source == found.source && o.id == found.id)
        {
            return Err(Error::invalid(tr!("mod-already-there", profile = label)));
        }
        if found.name.trim().is_empty() {
            let spec = ModSpec {
                source: found.source.clone(),
                id: found.id.clone(),
                version: None,
            };
            found.name = match self.resolve(&target, &spec).await {
                Ok(resolved) => resolved.name,
                Err(Error::NoFit { .. }) => found.id.clone(),
                Err(e) => return Err(e),
            };
        }
        self.try_replacement(&target, m, found).await
    }

    /// [`Patchwork::check_replacement`] for `target`, `m` being the mod
    /// `found` would replace.
    async fn try_replacement(
        &self,
        target: &Profile,
        m: &ProfileMod,
        mut found: Replacement,
    ) -> Result<ReplacementCheck> {
        let mut alone = target.clone();
        alone.mods = vec![replaced(
            m,
            &found.source,
            &found.id,
            Some(found.name.clone()),
        )];
        let resolved = self.resolve_for_plan(&alone, None).await?;
        let key = mod_key(&found.source, &found.id);
        let mut problems: Vec<String> = Vec::new();
        if let Some(Resolved::NoFit(message)) = resolved.get(&key) {
            problems.push(message.clone());
        }
        let mut others: Vec<&String> = resolved
            .iter()
            .filter(|(k, _)| **k != key)
            .filter_map(|(_, r)| match r {
                Resolved::NoFit(message) => Some(message),
                _ => None,
            })
            .collect();
        others.sort();
        problems.extend(others.into_iter().map(|message| {
            tr!(
                "no-fit-needed-by",
                message = message.as_str(),
                by = found.name.as_str()
            )
        }));
        if !problems.is_empty() {
            return Ok(ReplacementCheck::NoFit { problems });
        }
        if let Some(Resolved::Fits { version, .. }) = resolved.get(&key) {
            found.version = version.clone();
        }
        Ok(ReplacementCheck::Fits(found))
    }
}

/// How many of a search's results are looked at for a replacement, and how
/// many of those that go by the right name are resolved.
const SEARCHED: usize = 10;
const TRIED: usize = 3;

/// Words a mod's port or continuation adds to its name. They're matched, not
/// shown, so they're English, as mods' names mostly are.
const PORT_WORDS: &[&str] = &[
    "port",
    "ported",
    "forgified",
    "fork",
    "unofficial",
    "continued",
    "continuation",
    "reforged",
    "updated",
    "edition",
];

/// A name's words, lower case, split at anything that isn't a letter or
/// digit.
fn words(name: &str) -> Vec<String> {
    name.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// Whether `found` goes by `name`: `Some(0)` if it's the same name, give or
/// take case, spaces and punctuation, `Some(1)` if it is once words from
/// `extra` that `name` doesn't have are left out of it (`Xaero's Minimap
/// (Fabric)` for `Xaeros Minimap`, `Forgified Fabric API` for `Fabric
/// API`), `None` if it's another name (`Sodium Extra` for `Sodium`).
fn name_match(name: &str, found: &str, extra: &HashSet<String>) -> Option<u8> {
    let ours = words(name);
    let wanted = ours.concat();
    if wanted.is_empty() {
        return None;
    }
    let theirs = words(found);
    if theirs.concat() == wanted {
        return Some(0);
    }
    let kept: String = theirs
        .iter()
        .filter(|w| ours.contains(w) || !extra.contains(*w))
        .map(String::as_str)
        .collect();
    (kept == wanted).then_some(1)
}

/// `m` with another mod in its place, `source:id`, called `name` (or what
/// `m` is called). What was said about `m` itself (its version, the game
/// versions it's for, what it looks like, soft dependencies to ignore)
/// goes; where it is, whether it's on and its priority stay.
fn replaced(m: &ProfileMod, source: &str, id: &str, name: Option<String>) -> ProfileMod {
    ProfileMod {
        name: name.unwrap_or_else(|| m.name.clone()),
        source: source.to_owned(),
        id: id.to_owned(),
        version: None,
        seen: None,
        ignore_updates: false,
        game_versions: None,
        ignores: Vec::new(),
        edits: Default::default(),
        ..m.clone()
    }
}

/// What a pinned mod's key is resolved under unpinned.
const UNPINNED: &str = "#unpinned";

fn unpinned_key(key: &str) -> String {
    format!("{key}{UNPINNED}")
}

#[cfg(test)]
mod tests;
