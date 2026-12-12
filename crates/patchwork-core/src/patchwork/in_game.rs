//! Synced settings the game changed: kept aside until someone says what
//! to do with them, rather than taken up.
//!
//! [`Patchwork::read_back_config`] takes up what the game changed in a
//! config file as the person's own, except for settings that are synced
//! (see [`crate::synced`]): everyone has the profile's value for those.
//! What the game changed them to is kept in the profile's state
//! (`synced-in-game.json`), and until the profile's deployed again, which
//! puts the profile's values back, the settings are out of sync on this
//! computer: the profile shows as needing a deploy, the options dialog says
//! so on their rows, and there's an issue. Someone who can change the
//! profile is asked first, by deploying's [`Fix::ShareInGame`] /
//! [`Fix::PutBack`] blocker, since they may have meant everyone to have
//! them; for someone who only follows it, deploying just puts them back.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::Patchwork;
use super::config::add_edits;
use crate::config::{FileEdits, edits_in, same_dest};
use crate::deploy::Dest;
use crate::error::IoContext;
use crate::fix::{Blocker, Fix};
use crate::i18n::and_list_more;
use crate::issue::{Issue, IssueKind, Severity};
use crate::options::{GroupKind, Value};
use crate::profile::ProfileRef;
use crate::set::{merge_config, own_config};
use crate::synced::{self, Spot};
use crate::{Error, Result, fsutil, tr};

/// What `synced-in-game.json` keeps: what the game changed synced
/// settings to, by file.
#[derive(Debug, Default, Serialize, Deserialize)]
struct InGame {
    #[serde(default)]
    files: FileEdits,
}

/// A synced setting the game changed on this computer, to something other
/// than everyone's value, since the profile was last deployed here.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangedInGame {
    pub file: Dest,
    pub group: String,
    pub setting: String,
    /// What the game has.
    pub value: Value,
    /// What everyone has: the profile's value, if it has one (it does, once
    /// synced, unless the setting was added under a rule since).
    pub profile: Option<Value>,
}

impl ChangedInGame {
    fn at(&self) -> Spot {
        Spot::setting(self.group.clone(), self.setting.clone())
    }

    /// Whether it's the file `file`, and at `at` in it.
    fn is_in(&self, file: &Dest, at: &Spot) -> bool {
        same_dest(&self.file, file) && at.covers(&self.at())
    }
}

impl Patchwork {
    fn in_game_file(&self, profile: &ProfileRef) -> PathBuf {
        self.profile_state_dir(profile).join("synced-in-game.json")
    }

    /// Keeps `changes`, which the game made to synced settings in the
    /// config file deployed to `file`, over any it made before.
    pub(super) fn record_in_game(
        &self,
        profile: &ProfileRef,
        file: &Dest,
        changes: crate::config::Edits,
    ) -> Result<()> {
        let path = self.in_game_file(profile);
        let mut found: InGame = fsutil::read_json(&path)?.unwrap_or_default();
        add_edits(&mut found.files, file, changes);
        fsutil::write_json(&path, &found)
    }

    /// The synced settings of `profile` that the game changed on this
    /// computer since it was last deployed here, and that are still synced
    /// and still not what everyone has.
    pub fn changed_in_game(&self, profile: &ProfileRef) -> Result<Vec<ChangedInGame>> {
        let found: InGame = fsutil::read_json(&self.in_game_file(profile))?.unwrap_or_default();
        if found.files.is_empty() {
            return Ok(Vec::new());
        }
        let loaded = self.load_profile(profile)?;
        let mut changed = Vec::new();
        for (file, edits) in &found.files {
            // what's deployed: the profile's own and its sets', without the
            // person's own for synced settings
            let everyone = edits_in(&loaded.config, file);
            for (group, values) in edits {
                for (setting, value) in values {
                    if !synced::is_setting_synced(&loaded.synced, file, group, setting) {
                        continue;
                    }
                    let profile = everyone
                        .and_then(|e| e.get(group))
                        .and_then(|v| v.get(setting))
                        .cloned();
                    if profile.as_ref() == Some(value) {
                        continue;
                    }
                    changed.push(ChangedInGame {
                        file: file.clone(),
                        group: group.clone(),
                        setting: setting.clone(),
                        value: value.clone(),
                        profile,
                    });
                }
            }
        }
        Ok(changed)
    }

    /// Makes what the game changed `profile`'s synced settings to (see
    /// [`Patchwork::changed_in_game`]) everyone's: all of them, or those at
    /// `only` (a file and a place in it). Refused on a profile only
    /// followed here, whose synced settings are whoever shares it's.
    pub fn share_in_game(&self, profile: &ProfileRef, only: Option<(&Dest, &Spot)>) -> Result<()> {
        let changed: Vec<_> = self
            .changed_in_game(profile)?
            .into_iter()
            .filter(|c| only.is_none_or(|(file, at)| c.is_in(file, at)))
            .collect();
        if changed.is_empty() {
            return self.put_back_in_game(profile, only);
        }
        let mut loaded = self.load_profile(profile)?;
        if self.is_followed(profile)? {
            return Err(Error::invalid(tr!(
                "config-synced-followed",
                profile = loaded.label()
            )));
        }
        let mut own = own_config(&loaded);
        for c in changed {
            let value = BTreeMap::from([(c.setting, c.value)]);
            add_edits(&mut own, &c.file, BTreeMap::from([(c.group, value)]));
        }
        merge_config(&mut loaded, &own);
        self.save_profile(profile, &loaded)?;
        self.put_back_in_game(profile, only)
    }

    /// Forgets what the game changed `profile`'s synced settings to (see
    /// [`Patchwork::changed_in_game`]): all of them, or those at `only` (a
    /// file and a place in it). The next deploy puts the profile's values
    /// back, as it does anyway; this only stops it asking first.
    pub fn put_back_in_game(
        &self,
        profile: &ProfileRef,
        only: Option<(&Dest, &Spot)>,
    ) -> Result<()> {
        let path = self.in_game_file(profile);
        let Some((file, at)) = only else {
            return match std::fs::remove_file(&path) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                result => result.at(&path),
            };
        };
        let Some(mut found): Option<InGame> = fsutil::read_json(&path)? else {
            return Ok(());
        };
        for (f, edits) in found.files.iter_mut() {
            if !same_dest(f, file) {
                continue;
            }
            for (group, values) in edits.iter_mut() {
                values.retain(|setting, _| {
                    !at.covers(&Spot::setting(group.clone(), setting.clone()))
                });
            }
            edits.retain(|_, values| !values.is_empty());
        }
        found.files.retain(|_, edits| !edits.is_empty());
        fsutil::write_json(&path, &found)
    }

    /// The settings in `changed`, by their titles where their files can be
    /// read, to name them in a sentence.
    fn in_game_names(&self, profile: &ProfileRef, changed: &[ChangedInGame]) -> Vec<String> {
        let mut forms: Vec<(Dest, Option<crate::options::Form>)> = Vec::new();
        changed
            .iter()
            .map(|c| {
                if !forms.iter().any(|(f, _)| same_dest(f, &c.file)) {
                    let form = self
                        .config_form(profile, &c.file, None)
                        .ok()
                        .map(|v| v.form);
                    forms.push((c.file.clone(), form));
                }
                let (_, form) = forms.iter().find(|(f, _)| same_dest(f, &c.file)).unwrap();
                form.iter()
                    .flat_map(|f| &f.pages)
                    .flat_map(|p| &p.groups)
                    .filter(|g| g.id == c.group)
                    .find_map(|g| match &g.kind {
                        GroupKind::Fields { fields } => fields
                            .iter()
                            .find(|f| f.id == c.setting)
                            .map(|f| f.title.clone()),
                        _ => None,
                    })
                    .unwrap_or_else(|| c.setting.clone())
            })
            .collect()
    }

    /// Fails with a blocker if the game changed synced settings of
    /// `profile` here and the person can change the profile: deploying
    /// would put the profile's values back, and they might have meant
    /// everyone to have theirs.
    pub(super) fn check_in_game(&self, profile: &ProfileRef) -> Result<()> {
        if !self.is_synced(profile) || self.is_followed(profile)? {
            return Ok(());
        }
        let changed = self.changed_in_game(profile)?;
        if changed.is_empty() {
            return Ok(());
        }
        let count = changed.len();
        let names = and_list_more(&self.in_game_names(profile, &changed), 3);
        let label = self.load_profile(profile)?.label();
        Err(Error::blocked_by(
            tr!(
                "synced-in-game-message",
                count = count,
                profile = label.as_str()
            ),
            Blocker::with_fixes(
                tr!("synced-in-game-title", count = count),
                tr!("synced-in-game-detail", count = count, names = names),
                vec![Fix::ShareInGame, Fix::PutBack { deploy: false }],
            ),
        ))
    }

    /// The issue about synced settings of `profile` the game changed here,
    /// if it changed any.
    pub(super) fn in_game_issue(&self, profile: &ProfileRef) -> Result<Option<Issue>> {
        let changed = self.changed_in_game(profile)?;
        if changed.is_empty() {
            return Ok(None);
        }
        let count = changed.len();
        let names = and_list_more(&self.in_game_names(profile, &changed), 3);
        let followed = self.is_followed(profile)?;
        let (message, fix, other_fixes) = match followed {
            false => (
                tr!("issue-synced-in-game", count = count, names = names),
                Fix::ShareInGame,
                vec![Fix::PutBack { deploy: true }],
            ),
            true => (
                tr!(
                    "issue-synced-in-game-followed",
                    count = count,
                    names = names
                ),
                Fix::Deploy,
                Vec::new(),
            ),
        };
        Ok(Some(Issue {
            severity: Severity::Warning,
            mods: Vec::new(),
            message,
            kind: IssueKind::SyncedInGame { count },
            fix: Some(fix),
            other_fixes,
        }))
    }
}
