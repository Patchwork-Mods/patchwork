//! Sending settings to someone, and taking settings sent (see
//! [`crate::sent`]). What's sent is what the sender has; what's taken is
//! the taker's own, as if they'd changed each setting themselves.

use serde::Serialize;

use super::ConfigFileInfo;
use crate::config::{Edits, same_dest};
use crate::deploy::Dest;
use crate::lock::Lockfile;
use crate::options::{Field, FieldKind, GroupKind, Value};
use crate::patchwork::Patchwork;
use crate::profile::ProfileRef;
use crate::sent::{SentFile, SentSettings};
use crate::synced::{self, Spot};
use crate::{Error, Result, tr};

/// Sent settings as they'd be taken into a profile, from
/// [`Patchwork::look_at_sent`].
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SentView {
    pub from: Option<String>,
    pub note: Option<String>,
    pub files: Vec<SentFileView>,
}

/// One file of [`SentView`].
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SentFileView {
    pub path: Dest,
    /// What the file says it's for, or its name, as the options dialog
    /// titles it.
    pub title: String,
    /// The mod it's for, and its version, as sent.
    #[serde(rename = "mod")]
    pub from: Option<String>,
    pub version: Option<String>,
    /// The version of the mod the profile has, if it has it.
    pub version_here: Option<String>,
    /// The profile has no such file (its mod isn't in it, say), so none of
    /// its settings can be taken.
    pub missing: bool,
    pub settings: Vec<SentSettingView>,
}

/// One setting of [`SentFileView`].
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SentSettingView {
    pub group: String,
    pub setting: String,
    /// The group's title, where the profile's file has it.
    pub group_title: Option<String>,
    /// The setting as the profile has it now (its `value`), where its file
    /// has it, for showing both values the same way.
    pub field: Option<Field>,
    /// What was sent, as the field keeps it if it fits.
    pub value: Value,
    pub state: SentState,
}

/// Whether a [`SentSettingView`] can be taken.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum SentState {
    /// It's different from what the profile has: it can be taken.
    New,
    /// The profile has it like that already.
    Same,
    /// It's synced on the profile, so everyone has the profile's value.
    Synced,
    /// The profile's file doesn't have it (its version of the mod hasn't,
    /// say), or doesn't have the file.
    Missing,
    /// It doesn't fit the setting here, for `problem`.
    Unfit { problem: String },
}

impl Patchwork {
    /// Settings `profile` has now, to send: those at each of `picks` in the
    /// config file deployed to its path.
    pub fn send_settings(
        &self,
        profile: &ProfileRef,
        picks: &[(Dest, Spot)],
    ) -> Result<SentSettings> {
        let mut files: Vec<(Dest, Edits)> = Vec::new();
        for (path, at) in picks {
            let view = self.config_form(profile, path, None)?;
            let mut settings = Edits::new();
            for group in view.form.pages.iter().flat_map(|p| &p.groups) {
                for field in group.fields() {
                    if matches!(field.kind, FieldKind::Preset { .. }) {
                        continue;
                    }
                    if at.covers(&Spot::setting(group.id.clone(), field.id.clone())) {
                        settings
                            .entry(group.id.clone())
                            .or_default()
                            .insert(field.id.clone(), field.value.clone());
                    }
                }
            }
            files.push((view.path, settings));
        }
        self.sent_from(profile, files, None)
    }

    /// The settings of mod `name`'s in `profile` that are changed, to send:
    /// on a synced profile, the person's own that aren't the profile's
    /// default (synced ones are everyone's, not theirs); otherwise, those
    /// the profile changes or that aren't at the mod's default. Sending
    /// defaults would change nothing.
    pub fn my_settings(&self, profile: &ProfileRef, name: &str) -> Result<SentSettings> {
        let synced_profile = self.is_synced(profile);
        let mut files = Vec::new();
        for info in self.config_files(profile)? {
            if info.missing || info.owner.as_deref() != Some(name) {
                continue;
            }
            let view = self.config_form(profile, &info.path, None)?;
            let rules = &view.synced;
            let mut settings = Edits::new();
            for group in view.form.pages.iter().flat_map(|p| &p.groups) {
                for field in group.fields() {
                    if matches!(field.kind, FieldKind::Preset { .. }) {
                        continue;
                    }
                    let state = view
                        .settings
                        .iter()
                        .find(|s| s.group == group.id && s.field == field.id);
                    let changed = match synced_profile {
                        true => {
                            !synced::is_setting_synced(rules, &view.path, &group.id, &field.id)
                                && match view.defaults.get(&group.id).and_then(|g| g.get(&field.id))
                                {
                                    Some(default) => *default != field.value,
                                    None => state.is_some_and(|s| s.yours.is_some()),
                                }
                        }
                        false => {
                            field.default.as_ref().is_some_and(|d| *d != field.value)
                                || state.is_some_and(|s| s.yours.is_some() || s.profile.is_some())
                        }
                    };
                    if changed {
                        settings
                            .entry(group.id.clone())
                            .or_default()
                            .insert(field.id.clone(), field.value.clone());
                    }
                }
            }
            files.push((view.path, settings));
        }
        self.sent_from(profile, files, None)
    }

    /// `files`' settings, as sent from `profile`, with `note`: each with
    /// the mod it's for and the version the profile has.
    pub fn sent_from(
        &self,
        profile: &ProfileRef,
        files: Vec<(Dest, Edits)>,
        note: Option<String>,
    ) -> Result<SentSettings> {
        let loaded = self.load_profile(profile)?;
        let infos = self.config_files(profile)?;
        let lock = self.load_lock(profile)?;
        let mut sent = SentSettings::new(&loaded.game);
        sent.note = note.filter(|n| !n.trim().is_empty());
        for (path, settings) in files {
            let from = owner_of(&infos, &path);
            sent.add(SentFile {
                version: locked_version(lock.as_ref(), from.as_deref()),
                path,
                from,
                settings,
            });
        }
        Ok(sent)
    }

    /// What `sent` would change in `profile`: each setting beside what the
    /// profile has, and whether it can be taken. Errors if they're for
    /// another game.
    pub fn look_at_sent(&self, profile: &ProfileRef, sent: &SentSettings) -> Result<SentView> {
        let loaded = self.load_profile(profile)?;
        if loaded.game != sent.game {
            let registry = self.registry();
            let game = registry
                .game(&sent.game)
                .map_or_else(|_| sent.game.clone(), |g| g.value.name.clone());
            return Err(Error::invalid(tr!(
                "sent-other-game",
                game = game,
                profile = loaded.label()
            )));
        }
        let synced_profile = self.is_synced(profile);
        let infos = self.config_files(profile)?;
        let lock = self.load_lock(profile)?;
        let mut files = Vec::new();
        for file in &sent.files {
            let info = infos
                .iter()
                .find(|f| !f.missing && same_dest(&f.path, &file.path));
            let view = info
                .map(|info| self.config_form(profile, &info.path, None))
                .transpose()?;
            let mut settings = Vec::new();
            for (group, values) in &file.settings {
                for (setting, value) in values {
                    let found = view.as_ref().and_then(|v| {
                        v.form
                            .pages
                            .iter()
                            .flat_map(|p| &p.groups)
                            .filter(|g| g.id == *group)
                            .find_map(|g| {
                                let GroupKind::Fields { fields } = &g.kind else {
                                    return None;
                                };
                                let f = fields.iter().find(|f| f.id == *setting)?;
                                Some((g.title.clone(), f.clone()))
                            })
                    });
                    let (group_title, field) = found.unzip();
                    let mut value = value.clone();
                    let state = match (&view, &field) {
                        (Some(view), Some(field)) => {
                            if synced_profile
                                && synced::is_setting_synced(
                                    &loaded.synced,
                                    &view.path,
                                    group,
                                    setting,
                                )
                            {
                                SentState::Synced
                            } else if matches!(field.kind, FieldKind::Preset { .. }) {
                                SentState::Missing
                            } else {
                                match field.check(&value) {
                                    Ok(checked) => {
                                        value = checked;
                                        match value == field.value {
                                            true => SentState::Same,
                                            false => SentState::New,
                                        }
                                    }
                                    Err(problem) => SentState::Unfit { problem },
                                }
                            }
                        }
                        _ => SentState::Missing,
                    };
                    settings.push(SentSettingView {
                        group: group.clone(),
                        setting: setting.clone(),
                        group_title,
                        field,
                        value,
                        state,
                    });
                }
            }
            let name = file
                .path
                .path
                .as_str()
                .rsplit('/')
                .next()
                .unwrap_or_default();
            let here = info.and_then(|i| i.owner.clone()).or(file.from.clone());
            files.push(SentFileView {
                path: view
                    .as_ref()
                    .map_or_else(|| file.path.clone(), |v| v.path.clone()),
                title: view
                    .as_ref()
                    .map_or_else(|| name.to_owned(), |v| v.form.title.clone()),
                from: file.from.clone(),
                version: file.version.clone(),
                version_here: locked_version(lock.as_ref(), here.as_deref()),
                missing: view.is_none(),
                settings,
            });
        }
        Ok(SentView {
            from: sent.from.clone(),
            note: sent.note.clone(),
            files,
        })
    }

    /// Takes the settings in `sent` that can be taken (see
    /// [`SentState::New`]) into `profile` as its own, as if they'd been
    /// changed in its options dialog: on a synced profile, the person's
    /// own. Returns how many were taken.
    ///
    /// With `everyone` (a follower's suggestion, taken by someone who can
    /// change the profile), they're synced for everyone instead, pinned to
    /// what was sent, and so are those that were synced already, with
    /// another value.
    pub fn take_sent(
        &self,
        profile: &ProfileRef,
        sent: &SentSettings,
        everyone: bool,
    ) -> Result<usize> {
        let everyone = everyone && self.is_synced(profile);
        if everyone && self.is_followed(profile)? {
            let loaded = self.load_profile(profile)?;
            return Err(Error::invalid(tr!(
                "sent-take-followed",
                profile = loaded.label()
            )));
        }
        let view = self.look_at_sent(profile, sent)?;
        let mut taken = 0;
        for file in view.files.iter().filter(|f| !f.missing) {
            let new: Vec<_> = file
                .settings
                .iter()
                .filter(|s| match &s.state {
                    SentState::New => true,
                    SentState::Synced => {
                        everyone
                            && s.field
                                .as_ref()
                                .is_some_and(|f| f.check(&s.value).is_ok_and(|v| v != f.value))
                    }
                    _ => false,
                })
                .collect();
            if new.is_empty() {
                continue;
            }
            let mut answers = self.config_form(profile, &file.path, None)?.form.answers;
            for s in &new {
                match answers.iter_mut().find(|a| a.group == s.group) {
                    Some(a) => {
                        a.values.insert(s.setting.clone(), s.value.clone());
                    }
                    None => answers.push(crate::options::Answer::values(
                        s.group.clone(),
                        [(s.setting.clone(), s.value.clone())].into(),
                    )),
                }
            }
            self.set_config(profile, &file.path, Some(&answers), None)?;
            // the person's own now, so syncing pins them as they are
            if everyone {
                for s in new.iter().filter(|s| s.state == SentState::New) {
                    self.sync_settings(
                        profile,
                        &file.path,
                        &Spot::setting(s.group.clone(), s.setting.clone()),
                        true,
                    )?;
                }
            }
            taken += new.len();
        }
        Ok(taken)
    }
}

/// The mod the config file at `path` is for, from the profile's files.
fn owner_of(infos: &[ConfigFileInfo], path: &Dest) -> Option<String> {
    infos
        .iter()
        .find(|f| same_dest(&f.path, path))
        .and_then(|f| f.owner.clone())
}

/// The version of mod `name` that's locked, if it is.
fn locked_version(lock: Option<&Lockfile>, name: Option<&str>) -> Option<String> {
    let name = name?;
    lock?
        .mods
        .iter()
        .find(|m| m.name == name)
        .and_then(|m| m.version.clone())
}
