//! The checks that are on for a profile's game, and the issues they and
//! the game's lists find; see [`crate::check`].

use std::collections::{BTreeMap, BTreeSet};

use super::{Patchwork, Updated, brought_in_by, deploy_order, not_locked};
use crate::check::{Check, CheckContext, Problem};
use crate::deploy::{DeployContext, GameFiles, InstalledMod};
use crate::environment::GameEnv;
use crate::ext::{Hook, hook_id};
use crate::fix::Fix;
use crate::game::GameDef;
use crate::issue::Issue;
use crate::list::List;
use crate::lock::LockedMod;
use crate::lock::Lockfile;
use crate::profile::Profile;
use crate::profile::ProfileRef;
use crate::source::ArtifactFormat;
use crate::{Error, Result};

impl Patchwork {
    /// The checks that are on for `def`, in id order.
    pub(super) fn checks_on(&self, def: &GameDef) -> Vec<(&str, &Hook<dyn Check>)> {
        self.checks
            .iter()
            .filter(|(_, hook)| self.hook_on(def, hook.ext, hook.name))
            .map(|(id, hook)| (id.as_str(), hook))
            .collect()
    }

    /// The names of the checks extension `ext` has.
    pub(super) fn check_names(&self, ext: &str) -> impl Iterator<Item = &'static str> {
        self.checks
            .values()
            .filter(move |h| h.ext == ext)
            .map(|h| h.name)
    }

    /// What's wrong with installing `mods` for `game`, on `env`: the
    /// problems with `lists` (the lists that are on for it), and what its
    /// checks find.
    ///
    /// `clash_fixes` gives the fixes for a problem that's a clash between
    /// the mods named (see [`Problem::clash`]). A problem that's a mod
    /// missing (see [`Problem::needs`]) gets [`Fix::AddNeeded`], and
    /// [`Fix::NotNeeded`] to choose instead. Checks are told what
    /// `not_needed` says the mods don't need (see
    /// [`Profile::not_needed`](crate::profile::Profile::not_needed)).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn found_issues(
        &self,
        game: &GameDef,
        not_needed: &BTreeMap<String, BTreeSet<String>>,
        env: Option<&GameEnv>,
        files: &GameFiles<'_>,
        lists: &[List],
        mods: &[InstalledMod],
        clash_fixes: &dyn Fn(&[String]) -> Vec<Fix>,
    ) -> Vec<Issue> {
        let mut issues: Vec<Issue> = lists
            .iter()
            .flat_map(|list| {
                list.problems
                    .iter()
                    .map(|p| Issue::list(&list.id, p.clone()))
            })
            .collect();
        let empty = toml::Table::new();
        for (id, hook) in self.checks_on(game) {
            let config = game.hook_config(hook.ext, hook.name).unwrap_or(&empty);
            let ctx = CheckContext::new(game, config, hook.ext, files, lists)
                .with_env(env)
                .with_not_needed(not_needed);
            self.learn_ids(&game.id, &*hook.hook, mods);
            issues.extend(hook.hook.check(&ctx, mods).into_iter().map(|p| {
                let mut fixes = match (&p.needs, p.clash) {
                    (Some(id), _) => vec![
                        Fix::AddNeeded {
                            id: id.clone(),
                            mods: p.mods.clone(),
                            found: None,
                        },
                        Fix::NotNeeded {
                            id: id.clone(),
                            mods: p.mods.clone(),
                        },
                    ],
                    (None, true) => clash_fixes(&p.mods),
                    (None, false) => Vec::new(),
                };
                let mut issue = Issue::check(hook.ext, id, p);
                if !fixes.is_empty() {
                    issue.fix = Some(fixes.remove(0));
                    issue.other_fixes = fixes;
                }
                issue
            }));
        }
        issues
    }

    /// What [`Patchwork::found_issues`] finds for `loaded`, from what's
    /// already in the store: if any of its mods would have to be unpacked
    /// first, nothing. Lists that can't be worked out are issues too, so
    /// a broken one doesn't stop the profile being shown.
    pub(super) fn known_found_issues(
        &self,
        loaded: &Profile,
        lock: &Lockfile,
    ) -> Result<Vec<Issue>> {
        let registry = self.registry();
        let game = &registry.game(&loaded.game)?.value;
        let lists = self.lists_on(game);
        if lists.is_empty() && self.checks_on(game).is_empty() {
            return Ok(Vec::new());
        }
        let order = deploy_order(loaded, lock);
        let ready = order.iter().all(|m| match m.format {
            ArtifactFormat::File => self.store.contains(&m.hash, m.format),
            _ => self.store.unpacked(&m.hash, m.format).is_some(),
        });
        if !ready {
            return Ok(Vec::new());
        }
        let target = self.deploy_target(loaded)?;
        let root = self.target_root(&target)?.unwrap_or_default();
        let state = self.deploy_state(&target)?;
        let files = GameFiles::new(&root, &state);
        let (config, _, _) = self.deploy_config(game)?;
        let ctx = DeployContext {
            game,
            config: &config,
            registry: &registry,
        };
        let (mods, _) = self.installed(loaded, game, Some(&files), &order)?;
        let env = self.env_of(loaded)?;
        let mut made = Vec::new();
        let mut issues = Vec::new();
        for (id, hook) in lists {
            match self.make_list(loaded, id, hook, &ctx, &files, &mods) {
                Ok(list) => made.push(list),
                Err(e) => issues.push(Issue::list(
                    id,
                    Problem::warning(format!("{} couldn't be worked out: {e}", hook.hook.title())),
                )),
            }
        }
        let brought_in = brought_in_by(loaded, lock);
        let clash_fixes = |names: &[String]| {
            let sides: Vec<&LockedMod> = names
                .iter()
                .filter_map(|name| order.iter().find(|m| m.name == *name).copied())
                .collect();
            super::clash_fixes(loaded, &brought_in, &sides)
        };
        issues.extend(self.found_issues(
            game,
            &loaded.not_needed,
            env.as_ref(),
            &files,
            &made,
            &mods,
            &clash_fixes,
        ));
        Ok(issues)
    }

    /// The mods (as `<source>:<id>`) to lock `profile` for ahead of a
    /// deploy, so its game's checks and lists see them in their files (see
    /// [`Patchwork::known_found_issues`]) once they've been changed: those
    /// it doesn't have locked as it asks. None for a game that isn't set up
    /// here (whose mods aren't downloaded) or has no checks or lists on, or
    /// while the lock is for another env, which only a change of the
    /// profile's version or loader locks again for, with its own preview.
    pub fn to_lock_ahead(&self, profile: &ProfileRef) -> Result<Vec<String>> {
        let loaded = self.load_profile(profile)?;
        let registry = self.registry();
        let game = &registry.game(&loaded.game)?.value;
        if self.game_install(&loaded.game)?.is_none()
            || (self.checks_on(game).is_empty() && self.lists_on(game).is_empty())
        {
            return Ok(Vec::new());
        }
        Ok(match self.load_lock(profile)? {
            Some(lock) if lock.game.env != game.env.picks(&loaded.env) => Vec::new(),
            Some(lock) => not_locked(&loaded, &lock),
            None => loaded
                .mods
                .iter()
                .filter(|m| m.enabled)
                .map(|m| crate::lock::mod_key(&m.source, &m.id))
                .collect(),
        })
    }

    /// Locks `profile` ahead of a deploy, downloading what it's missing,
    /// if [`Patchwork::to_lock_ahead`] has anything for it, so what its
    /// checks find in the mods' files is known straight away. Like
    /// [`Patchwork::update_mods`] with no keys: updates waiting on a
    /// download from the browser stay queued. A mod that hasn't been locked
    /// and has to be downloaded from the browser leaves it as it was
    /// (`None`), for deploying to ask for, as does nothing being to lock.
    pub async fn lock_ahead(&self, profile: &ProfileRef) -> Result<Option<Updated>> {
        if self.to_lock_ahead(profile)?.is_empty() {
            return Ok(None);
        }
        match self.update_mods(profile, &[]).await {
            Ok(updated) => Ok(Some(updated)),
            Err(Error::NeedsDownload(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// What `ext`'s checks say about its list `list`, for showing with
    /// it. They only see that list.
    pub(super) fn list_problems(
        &self,
        game: &GameDef,
        env: Option<&GameEnv>,
        ext: &str,
        files: &GameFiles<'_>,
        list: &List,
        mods: &[InstalledMod],
    ) -> Vec<Problem> {
        let empty = toml::Table::new();
        let lists = std::slice::from_ref(list);
        self.checks_on(game)
            .into_iter()
            .filter(|(_, hook)| hook.ext == ext)
            .flat_map(|(_, hook)| {
                let config = game.hook_config(hook.ext, hook.name).unwrap_or(&empty);
                let ctx = CheckContext::new(game, config, hook.ext, files, lists).with_env(env);
                hook.hook.check(&ctx, mods)
            })
            .filter(|p| {
                p.list
                    .as_deref()
                    .is_some_and(|name| hook_id(ext, name) == list.id)
            })
            .collect()
    }
}
