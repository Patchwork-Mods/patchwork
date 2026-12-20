//! Changing settings in config files; see [`crate::config`].

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::personal::personal_include;
use super::{Patchwork, deploy_order, not_installed};
use crate::config::{
    self, Beside, ConfigContext, ConfigDefs, ConfigFormat, Contents, Edits, FileEdits, answers,
    beside_of, checked_edits, edits_in, overlay, same_dest,
};
use crate::deploy::{
    self, DeployContext, DeployState, DeployTarget, Dest, GameFiles, Resolved, ResolvedRoots,
    Roots, changed_since_deployed,
};
use crate::error::IoContext;
use crate::event::Event;
use crate::ext::Hook;
use crate::game::GameDef;
use crate::hash::ContentHash;
use crate::lock::{LockedMod, Lockfile};
use crate::options::{Answer, FieldKind, Form, GroupKind, Page, Value};
use crate::personal::{PERSONAL_NAME, Personal};
use crate::profile::{Include, Profile, ProfileRef};
use crate::relpath::RelPath;
use crate::set::{merge_config, own_config, personal_config, sets_config};
use crate::synced::{self, Spot, SyncRule};
use crate::{Error, Result, fsutil, tr};

mod first_seen;
mod inbox;
mod send;

pub use inbox::Received;
pub use send::{SentFileView, SentSettingView, SentState, SentView};

/// A config file whose settings can be changed, from
/// [`Patchwork::config_files`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigFileInfo {
    /// Where it's deployed, which is how it's named.
    pub path: Dest,
    /// The [`ConfigFormat`] that reads it, as `<extension>.<name>`.
    pub format: String,
    /// What it says it's for, if it says.
    pub title: Option<String>,
    /// The mod whose copy it is, or `None` for one in the game's own
    /// folders (usually made by the game, or by a mod as it runs).
    #[serde(rename = "mod")]
    pub from: Option<String>,
    /// The profile's mod its settings are most likely for, so frontends
    /// can offer them from the mod: the one whose copy it is, or for one
    /// in the game's folders, the only mod named like its title or file
    /// name (BepInEx names them by plugin GUID, like `com.author.name`).
    pub owner: Option<String>,
    /// Whether the profile changes any of its settings, itself or
    /// through a set it includes.
    pub edited: bool,
    /// The shared sets the profile includes that change its settings, by
    /// name.
    pub sets: Vec<String>,
    /// The profile changes its settings, but it isn't there (yet), so
    /// they aren't applied.
    pub missing: bool,
}

/// Where changes to a profile's config file settings are saved: in the
/// profile, or in a shared set it includes, for every profile that does.
/// A synced profile's personal layer is the set whose id is the profile's
/// (see [`crate::personal`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SaveTo {
    Profile,
    Set(Uuid),
}

/// A shared set a config file's settings can be saved in, from
/// [`ConfigView::sets`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigSet {
    pub id: Uuid,
    pub name: String,
    /// Whether it changes any of the file's settings.
    pub edited: bool,
    /// Whether it's the profile's personal layer or a set it includes
    /// personally, so its settings are only on this person's computers,
    /// over the profile's own.
    pub personal: bool,
}

/// A setting a shared set changes, from [`ConfigView::shared`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedSetting {
    pub group: String,
    pub field: String,
    /// The set's id and name; the one whose value is used, if more than
    /// one changes it.
    pub id: Uuid,
    pub set: String,
    /// Whether it's the personal layer or a set included personally,
    /// whose settings win over the profile's own.
    pub personal: bool,
    /// The profile changes it too. For a shared set, the profile's own
    /// value is used; for a personal one, the personal value is, over the
    /// profile's.
    pub overridden: bool,
}

/// Where one setting of a config file stands, from
/// [`ConfigView::settings`].
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingState {
    pub group: String,
    pub field: String,
    /// Whether everyone has the profile's value for it (see
    /// [`crate::synced`]).
    pub synced: bool,
    /// The profile's own value for it: the value everyone has if it's
    /// synced, otherwise the profile's default, which everyone without a
    /// value of their own has.
    pub profile: Option<Value>,
    /// The person's own value for it, from the personal layer or a set
    /// included personally. Kept while it's synced, but not used.
    pub yours: Option<Value>,
    /// For a synced setting the game changed on this computer, what it
    /// has, until deploying puts the profile's value back (see
    /// [`Patchwork::changed_in_game`]).
    pub in_game: Option<Value>,
}

/// A config file's settings as a frontend shows them, from
/// [`Patchwork::config_form`].
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigView {
    pub path: Dest,
    pub format: String,
    #[serde(rename = "mod")]
    pub from: Option<String>,
    /// Whether the profile changes any of its settings, itself or through
    /// a set it includes.
    pub saved: bool,
    /// Whether the profile changes any of its settings itself.
    pub own: bool,
    /// The sets the profile includes, which its settings can be saved in
    /// instead of the profile, and a synced profile's personal layer.
    pub sets: Vec<ConfigSet>,
    /// Where saving puts them unless told otherwise: the set whose linked
    /// folder the file's mod is in, or else the profile.
    pub save_to: SaveTo,
    /// The settings that come from the sets.
    pub shared: Vec<SharedSetting>,
    /// What the profile syncs of the file: its rules for it (see
    /// [`crate::synced`]).
    pub synced: Vec<SyncRule>,
    /// Whether settings can be synced or stop being synced here: the
    /// profile's synced, and not only followed here.
    pub can_sync: bool,
    /// The settings that are synced, or that the profile or the person
    /// has a value of their own for, and which.
    pub settings: Vec<SettingState>,
    /// On a synced profile, the profile's defaults: each setting's value
    /// for whoever hasn't one of their own, the file's with the profile's
    /// changes (and its shared folders') over it. Resetting a setting to
    /// it drops the person's own. Empty on other profiles, where what's
    /// changed is the profile's.
    pub defaults: Edits,
    /// The settings whose default (`Field::default`) is what the mod first
    /// had, since the file doesn't name one: the mod's own copy of the
    /// file, or what patchwork first saw in the game's (see `first_seen`).
    /// So it may not be the mod's real default, and frontends say so.
    pub first_seen: Edits,
    /// One page of groups of fields. Its `answers` are only the settings
    /// that are changed.
    pub form: Form,
}

/// Where a config file's settings are read from before the profile's
/// changes are made to it.
struct Base {
    /// `None` for a file beside something that the game hasn't made yet,
    /// which is started empty.
    src: Option<PathBuf>,
    /// The mod it's from, if any.
    from: Option<String>,
    /// What it's beside, if it's a file beside something.
    beside: Option<Beside>,
    /// For a file in the game's folders, the copy patchwork hasn't changed
    /// (the game's, or what it was before patchwork deployed over it), if
    /// there is one, for seeing what a mod first wrote in it (see
    /// `first_seen`).
    untouched: Option<PathBuf>,
}

impl Base {
    /// The mod its settings are for, if it's from a mod or beside one's
    /// file.
    fn owner(&self) -> Option<String> {
        self.from
            .clone()
            .or_else(|| self.beside.as_ref().map(|b| b.mod_name().to_owned()))
    }

    /// What's in it, as `hook` would start it if it isn't there yet.
    fn bytes(&self, hook: &Hook<dyn ConfigFormat>, path: &Dest) -> Result<Vec<u8>> {
        start_from(hook, self.src.as_deref(), path)
    }
}

/// What the config files of a profile's game are worked out with.
struct Setup<'a> {
    defs: ConfigDefs,
    game: &'a GameDef,
}

impl Patchwork {
    /// Whether `profile`'s game has config files, or the profile changes
    /// settings in some; cheap enough for whenever a profile is shown,
    /// since it doesn't look for them.
    pub fn has_config_files(&self, profile: &ProfileRef) -> Result<bool> {
        let loaded = self.load_profile(profile)?;
        let registry = self.registry();
        let game = &registry.game(&loaded.game)?.value;
        Ok(!loaded.config.is_empty() || !self.config_setup(game)?.defs.is_empty())
    }

    /// The config files `profile` can change settings in: those that its
    /// enabled, locked mods deploy, those in the game's folders, and any it
    /// changes settings in that aren't there now. Errors if the game isn't
    /// set up.
    pub fn config_files(&self, profile: &ProfileRef) -> Result<Vec<ConfigFileInfo>> {
        self.read_back_for(profile)?;
        let loaded = self.load_profile(profile)?;
        let registry = self.registry();
        let game = &registry.game(&loaded.game)?.value;
        let setup = self.config_setup(game)?;
        if setup.defs.is_empty() {
            return Ok(Vec::new());
        }
        let bases = self.config_bases(&loaded, &setup)?;
        let lock = self.load_lock(&loaded.reference())?;
        if let Err(e) = self.note_first_seen(&loaded, &setup, &bases) {
            eprintln!("couldn't note what config files first had: {e}");
        }
        let mut found = Vec::new();
        for (path, base) in &bases {
            let Some(def) = setup.defs.find(path) else {
                continue;
            };
            // Only to find its title, so a file that can't be read is
            // still listed; opening it says what's wrong.
            let title = self.config_format(&def.format).ok().and_then(|hook| {
                let bytes = base.bytes(hook, path).ok()?;
                let contents = read(hook, &setup, path, base.beside.as_ref(), &bytes).ok()?;
                contents.title
            });
            let owner = base
                .owner()
                .or_else(|| owner_by_name(&loaded, lock.as_ref(), path, title.as_deref()));
            found.push(ConfigFileInfo {
                path: path.clone(),
                format: def.format.clone(),
                title,
                from: base.from.clone(),
                owner,
                edited: edits_for(&loaded, path).is_some(),
                sets: sets_editing(&loaded, path),
                missing: false,
            });
        }
        for path in loaded.config.keys() {
            let listed = found.iter().any(|f| same_dest(&f.path, path));
            if !listed {
                found.push(ConfigFileInfo {
                    path: path.clone(),
                    format: setup
                        .defs
                        .find(path)
                        .map(|d| d.format.clone())
                        .unwrap_or_default(),
                    title: None,
                    from: None,
                    owner: owner_by_name(&loaded, lock.as_ref(), path, None),
                    edited: true,
                    sets: sets_editing(&loaded, path),
                    missing: true,
                });
            }
        }
        found.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(found)
    }

    /// The settings in the config file deployed to `path` for `profile`,
    /// with `answers` changing them, or with what the profile has saved if
    /// `None`. Values that don't fit their settings are left as the file
    /// has them, with a warning.
    pub fn config_form(
        &self,
        profile: &ProfileRef,
        path: &Dest,
        answers: Option<&[Answer]>,
    ) -> Result<ConfigView> {
        self.read_back_for(profile)?;
        let loaded = self.load_profile(profile)?;
        let registry = self.registry();
        let game = &registry.game(&loaded.game)?.value;
        let setup = self.config_setup(game)?;
        let (path, format, base, contents) = self.config_contents(&loaded, &setup, path)?;
        if let Err(e) = self.note_first_seen(&loaded, &setup, [(&path, &base)]) {
            eprintln!("couldn't note what {path} first had: {e}");
        }
        // what the mod first had, for settings the file names no default
        // for: its own copy, or what was first seen of the game's
        let first = match base.from {
            Some(_) => contents.values(),
            None => self.first_seen(&loaded.game, &path),
        };
        let synced_profile = self.is_synced(profile);
        let save_to = default_save_to(
            &loaded,
            &path,
            Some(&base),
            contents.title.as_deref(),
            synced_profile,
        );
        let saved = edits_for(&loaded, &path).cloned();
        let wanted = match answers {
            Some(answers) => edits_of(answers),
            None => saved.clone().unwrap_or_default(),
        };
        let (kept, problems) = checked_edits(&contents, &wanted);
        let file_values = contents.values();
        let file_name = path.path.as_str().rsplit('/').next().unwrap_or_default();
        let mut warnings = contents.warnings.clone();
        warnings.extend(
            problems
                .into_iter()
                .map(|p| format!("{p}, so it's left as it is")),
        );
        let mut groups: Vec<_> = contents
            .groups
            .into_iter()
            .map(|mut group| {
                let changes = kept.get(&group.id);
                group.defaulted = true;
                if let GroupKind::Fields { fields } = &mut group.kind {
                    for field in fields {
                        if let Some(value) = changes.and_then(|c| c.get(&field.id)) {
                            field.value = value.clone();
                            group.defaulted = false;
                        }
                    }
                }
                group
            })
            .collect();
        let mut first_seen = Edits::new();
        for group in &mut groups {
            let GroupKind::Fields { fields } = &mut group.kind else {
                continue;
            };
            for field in fields {
                if field.default.is_some() || matches!(field.kind, FieldKind::Preset { .. }) {
                    continue;
                }
                let Some(value) = first.get(&group.id).and_then(|g| g.get(&field.id)) else {
                    continue;
                };
                if let Ok(value) = field.check(value) {
                    field.default = Some(value.clone());
                    first_seen
                        .entry(group.id.clone())
                        .or_default()
                        .insert(field.id.clone(), value);
                }
            }
        }
        crate::options::match_presets(&mut groups);
        let changed = kept.values().map(BTreeMap::len).sum::<usize>();
        let own = own_config(&loaded);
        let own = edits_in(&own, &path);
        let all_personal = sets_config(&loaded, true);
        let personal = personal_config(&loaded);
        let has = |edits: Option<&Edits>, group: &str, field: &str| {
            edits.is_some_and(|o| o.get(group).is_some_and(|v| v.contains_key(field)))
        };
        let mut shared = Vec::new();
        for include in in_order(&loaded) {
            let Some(linked) = &include.linked else {
                continue;
            };
            for (group, values) in edits_in(&linked.config, &path).into_iter().flatten() {
                for field in values.keys() {
                    // a person's own value for a synced setting isn't used
                    if include.personal
                        && synced::is_setting_synced(&loaded.synced, &path, group, field)
                    {
                        continue;
                    }
                    // a later set's wins
                    shared.retain(|s: &SharedSetting| !(s.group == *group && s.field == *field));
                    shared.push(SharedSetting {
                        group: group.clone(),
                        field: field.clone(),
                        id: linked.folder.id,
                        set: linked.folder.name.clone(),
                        personal: include.personal,
                        overridden: has(own, group, field)
                            || !include.personal && has(edits_in(&personal, &path), group, field),
                    });
                }
            }
        }
        let mut settings: Vec<SettingState> = Vec::new();
        for (group, values) in own.into_iter().flatten() {
            for (field, value) in values {
                setting_state(&mut settings, &loaded.synced, &path, group, field).profile =
                    Some(value.clone());
            }
        }
        for (group, values) in edits_in(&all_personal, &path).into_iter().flatten() {
            for (field, value) in values {
                setting_state(&mut settings, &loaded.synced, &path, group, field).yours =
                    Some(value.clone());
            }
        }
        for c in self.changed_in_game(profile)? {
            if same_dest(&c.file, &path) {
                setting_state(&mut settings, &loaded.synced, &path, &c.group, &c.setting).in_game =
                    Some(c.value);
            }
        }
        // and synced settings nobody's pinned a value for
        for group in &groups {
            if let GroupKind::Fields { fields } = &group.kind {
                for field in fields {
                    if synced::is_setting_synced(&loaded.synced, &path, &group.id, &field.id) {
                        setting_state(&mut settings, &loaded.synced, &path, &group.id, &field.id);
                    }
                }
            }
        }
        let defaults = match synced_profile {
            true => {
                let mut under = FileEdits::from([(path.clone(), file_values)]);
                for include in in_order(&loaded).filter(|i| !i.personal) {
                    if let Some(linked) = &include.linked {
                        overlay(&mut under, &linked.config);
                    }
                }
                if let Some(own) = own {
                    overlay(&mut under, &FileEdits::from([(path.clone(), own.clone())]));
                }
                under.remove(&path).unwrap_or_default()
            }
            false => Edits::new(),
        };
        Ok(ConfigView {
            path: path.clone(),
            format,
            defaults,
            first_seen,
            from: base.from,
            saved: saved.is_some(),
            own: own.is_some(),
            sets: config_sets(&loaded, &path, synced_profile),
            save_to,
            shared,
            synced: synced::rules_for(&loaded.synced, &path).cloned().collect(),
            can_sync: synced_profile && !self.is_followed(profile)?,
            settings,
            form: Form {
                title: contents.title.unwrap_or_else(|| file_name.to_owned()),
                pages: vec![Page {
                    title: path.to_string(),
                    groups,
                }],
                summary: Some(tr!("config-changed", count = changed)),
                warnings,
                answers: config::answers(&wanted),
            },
        })
    }

    /// Saves `answers` as the settings `profile` changes in the config file
    /// deployed to `path`, or with `None` forgets them, so it's deployed as
    /// its sets (if any) have it. Only settings that differ from what the
    /// file (and its sets) have are kept. Values are checked against their
    /// settings first.
    ///
    /// `to` says where they're kept (by default, see [`ConfigView::save_to`]:
    /// on a synced profile, the person's own). Saved to a shared set,
    /// they're the set's for every profile that includes it, and the
    /// profile stops changing the file's settings itself, since `answers`
    /// are all of them, as the profile has them.
    ///
    /// Saved to the personal layer of a synced profile (or a set it
    /// includes personally), they're only on this person's computers, over
    /// the profile's own, which stay as they are, so nothing changes for
    /// anyone else; but the profile's settings that are synced (see
    /// [`crate::synced`]) are the profile's, so they're saved in it,
    /// pinned, or refused if they're changed on a profile only followed
    /// here. Saved anywhere else, settings that the personal layer
    /// changes are kept there as they were, since the form has the
    /// personal values for them and those mustn't go to everyone.
    pub fn set_config(
        &self,
        profile: &ProfileRef,
        path: &Dest,
        answers: Option<&[Answer]>,
        to: Option<SaveTo>,
    ) -> Result<()> {
        // So that settings changed in game don't come back afterwards.
        self.read_back_for(profile)?;
        let mut loaded = self.load_profile(profile)?;
        let registry = self.registry();
        let game = &registry.game(&loaded.game)?.value;
        let mut own = own_config(&loaded);
        let synced_profile = self.is_synced(profile);
        if to == Some(SaveTo::Set(loaded.id)) && loaded.personal().is_none() {
            if !synced_profile {
                return Err(not_synced(&loaded));
            }
            loaded.includes.push(personal_include(&loaded));
        }
        let Some(answers) = answers else {
            let to = match to {
                Some(to) => to,
                None => self
                    .config_setup(game)
                    .and_then(|setup| self.config_contents(&loaded, &setup, path))
                    .map(|(path, _, base, contents)| {
                        // where they are, not where new ones go
                        default_save_to(
                            &loaded,
                            &path,
                            Some(&base),
                            contents.title.as_deref(),
                            synced_profile,
                        )
                    })
                    // one that isn't there
                    .unwrap_or_else(|_| default_save_to(&loaded, path, None, None, synced_profile)),
            };
            match to {
                SaveTo::Profile => {
                    let before = own.len();
                    own.retain(|p, _| !same_dest(p, path));
                    if own.len() != before {
                        merge_config(&mut loaded, &own);
                        self.save_profile(profile, &loaded)?;
                    }
                }
                SaveTo::Set(id) => {
                    let mut set = self.included_set(&loaded, id)?;
                    let before = set.config.len();
                    set.config.retain(|p, _| !same_dest(p, path));
                    if set.config.len() != before {
                        self.save_set_config(&set)?;
                        if is_personal(&loaded, id) {
                            self.profile_changed(profile, false);
                        }
                    }
                }
            }
            return Ok(());
        };
        let setup = self.config_setup(game)?;
        let (path, _, base, contents) = self.config_contents(&loaded, &setup, path)?;
        let (kept, problems) = checked_edits(&contents, &edits_of(answers));
        if !problems.is_empty() {
            return Err(Error::invalid(problems.join("; ")));
        }
        let to = match to {
            Some(to) => to,
            None => {
                let to = default_save_to(
                    &loaded,
                    &path,
                    Some(&base),
                    contents.title.as_deref(),
                    synced_profile,
                );
                if to == SaveTo::Set(loaded.id) && loaded.personal().is_none() {
                    loaded.includes.push(personal_include(&loaded));
                }
                to
            }
        };
        let personal = match to {
            SaveTo::Set(id) => is_personal(&loaded, id),
            SaveTo::Profile => false,
        };
        // Saved as the person's own, synced settings are the profile's
        // all the same: everyone has its value for them, so a change to
        // one is everyone's (or refused, for someone who only follows
        // it), and the person's own value for it stays as it was.
        let rules = loaded.synced.clone();
        let kept = match personal {
            true => {
                let synced_kept = synced::filter_file(&rules, &path, &kept, true);
                if !synced_kept.is_empty() {
                    let mut theirs = FileEdits::from([(path.clone(), contents.values())]);
                    for include in in_order(&loaded).filter(|i| !i.personal) {
                        if let Some(linked) = &include.linked {
                            overlay(&mut theirs, &linked.config);
                        }
                    }
                    overlay(&mut theirs, &own);
                    let theirs = theirs.remove(&path).unwrap_or_default();
                    let changed = config::changed(&theirs, &synced_kept);
                    if !changed.is_empty() && self.is_followed(profile)? {
                        return Err(Error::invalid(tr!(
                            "config-synced-followed",
                            profile = loaded.label()
                        )));
                    }
                    // pinned, even where they're what the file has
                    add_edits(&mut own, &path, synced_kept);
                }
                synced::filter_file(&rules, &path, &kept, false)
            }
            false => kept,
        };
        // What it'd be without what's being saved: the file, with the sets'
        // changes (but the one saved to) over it, and the profile's own
        // under personal ones. The personal layer's are over everything
        // else, so where it changes a setting, nothing under it does.
        let mut under = FileEdits::from([(path.clone(), contents.values())]);
        for include in in_order(&loaded) {
            if include.personal && personal {
                overlay(&mut under, &own);
            }
            if let Some(linked) = &include.linked
                && to != SaveTo::Set(linked.folder.id)
            {
                overlay(&mut under, &linked.config);
            }
        }
        let changed = config::changed(&under[&path], &kept);
        // Where the personal layer changes a setting, the form has its
        // value, so anywhere else keeps what it had.
        // (A synced setting's isn't used, so the form has the profile's.)
        let cover = match personal {
            true => Edits::new(),
            false => synced::filter_file(
                &rules,
                &path,
                &edits_in(&personal_config(&loaded), &path)
                    .cloned()
                    .unwrap_or_default(),
                false,
            ),
        };
        if !personal {
            let before = edits_in(&own, &path).cloned();
            own.retain(|p, _| !same_dest(p, &path));
            let edits = match to {
                SaveTo::Profile => keep_covered(&changed, before.as_ref(), &cover),
                // the profile's own that are hidden stay
                SaveTo::Set(_) => keep_covered(&Edits::new(), before.as_ref(), &cover),
            };
            if !edits.is_empty() {
                own.insert(path.clone(), edits);
            }
        }
        match to {
            SaveTo::Profile => {}
            SaveTo::Set(id) => {
                let mut set = self.included_set(&loaded, id)?;
                // the person's own for synced settings are kept as they were
                let cover = match personal {
                    true => synced::filter_file(
                        &rules,
                        &path,
                        &edits_in(&set.config, &path).cloned().unwrap_or_default(),
                        true,
                    ),
                    false => cover,
                };
                let edits = keep_covered(&changed, edits_in(&set.config, &path), &cover);
                set.config.retain(|p, _| !same_dest(p, &path));
                if !edits.is_empty() {
                    set.config.insert(path, edits);
                }
                self.save_set_config(&set)?;
                if let Some(linked) = loaded
                    .includes
                    .iter_mut()
                    .find(|i| i.set == id)
                    .and_then(|i| i.linked.as_mut())
                {
                    linked.config = set.config;
                }
            }
        }
        merge_config(&mut loaded, &own);
        self.save_profile(profile, &loaded)
    }

    /// Makes everything at `at` in the config file deployed to `path`
    /// synced for everyone `profile` is synced with (`sync`), or stops
    /// that (see [`crate::synced`]).
    ///
    /// Syncing pins what's synced: each of its settings gets the value
    /// it has here now (the person's own, if they have one) as the
    /// profile's, even where that's what the file has anyway, so everyone
    /// ends up with what was seen. Stopping leaves the profile's values as
    /// its defaults, and the person's own (kept all along) are used again.
    pub fn sync_settings(
        &self,
        profile: &ProfileRef,
        path: &Dest,
        at: &Spot,
        sync: bool,
    ) -> Result<()> {
        self.read_back_for(profile)?;
        let mut loaded = self.load_profile(profile)?;
        if !self.is_synced(profile) {
            return Err(Error::invalid(tr!(
                "config-sync-not-synced",
                profile = loaded.label()
            )));
        }
        if self.is_followed(profile)? {
            return Err(Error::invalid(tr!(
                "config-sync-followed",
                profile = loaded.label()
            )));
        }
        if !sync {
            // whether the file's there or not
            let file = synced::rules_for(&loaded.synced, path)
                .next()
                .map_or_else(|| path.clone(), |r| r.file.clone());
            let own = own_config(&loaded);
            synced::stop(&mut loaded.synced, &file, at);
            merge_config(&mut loaded, &own);
            return self.save_profile(profile, &loaded);
        }
        let registry = self.registry();
        let game = &registry.game(&loaded.game)?.value;
        let setup = self.config_setup(game)?;
        let (path, _, _, contents) = self.config_contents(&loaded, &setup, path)?;
        let mut seen = FileEdits::from([(path.clone(), contents.values())]);
        overlay(
            &mut seen,
            &FileEdits::from([(
                path.clone(),
                edits_in(&loaded.config, &path).cloned().unwrap_or_default(),
            )]),
        );
        let seen = seen.remove(&path).unwrap_or_default();
        if let Some(group) = &at.group {
            let Some(values) = seen.get(group) else {
                return Err(Error::invalid(tr!(
                    "config-no-such-group",
                    path = path.to_string(),
                    group = group.as_str()
                )));
            };
            if let Some(setting) = &at.setting
                && !values.contains_key(setting)
            {
                return Err(Error::invalid(tr!(
                    "config-no-such-setting",
                    path = path.to_string(),
                    group = group.as_str(),
                    setting = setting.as_str()
                )));
            }
        }
        let mut pinned = Edits::new();
        for (group, values) in seen {
            for (id, value) in values {
                if at.covers(&Spot::setting(group.clone(), id.clone())) {
                    pinned.entry(group.clone()).or_default().insert(id, value);
                }
            }
        }
        let (pinned, _) = checked_edits(&contents, &pinned);
        let mut own = own_config(&loaded);
        add_edits(&mut own, &path, pinned);
        // a rule for the file as it's spelled here, unless it has some
        let file = synced::rules_for(&loaded.synced, &path)
            .next()
            .map_or_else(|| path.clone(), |r| r.file.clone());
        synced::sync(&mut loaded.synced, &file, at);
        merge_config(&mut loaded, &own);
        self.save_profile(profile, &loaded)
    }

    /// Makes the person's own values for the settings at `at` in the
    /// config file deployed to `path` `profile`'s defaults: what everyone
    /// on it has unless they've changed it themselves (see
    /// [`ConfigView::defaults`]). Their own values are taken out of the
    /// personal layer, so they follow the profile's default like everyone
    /// else; those from a shared folder included personally stay there.
    /// A default that's what the file (with the shared folders the profile
    /// includes) has anyway is dropped, as it'd change nothing. Synced
    /// settings are left alone: theirs is the profile's already.
    pub fn make_settings_default(
        &self,
        profile: &ProfileRef,
        path: &Dest,
        at: &Spot,
    ) -> Result<()> {
        self.read_back_for(profile)?;
        let mut loaded = self.load_profile(profile)?;
        if !self.is_synced(profile) {
            return Err(Error::invalid(tr!(
                "config-default-not-synced",
                profile = loaded.label()
            )));
        }
        if self.is_followed(profile)? {
            return Err(Error::invalid(tr!(
                "config-default-followed",
                profile = loaded.label()
            )));
        }
        let registry = self.registry();
        let game = &registry.game(&loaded.game)?.value;
        let setup = self.config_setup(game)?;
        let (path, _, _, contents) = self.config_contents(&loaded, &setup, path)?;
        // the person's own, but for synced settings (personal_config
        // leaves those out)
        let mut taken = Edits::new();
        for (group, values) in edits_in(&personal_config(&loaded), &path)
            .into_iter()
            .flatten()
        {
            for (id, value) in values {
                if at.covers(&Spot::setting(group.clone(), id.clone())) {
                    taken
                        .entry(group.clone())
                        .or_default()
                        .insert(id.clone(), value.clone());
                }
            }
        }
        // only settings the file still has
        let (taken, _) = checked_edits(&contents, &taken);
        if taken.is_empty() {
            return Ok(());
        }
        let mut under = FileEdits::from([(path.clone(), contents.values())]);
        for include in in_order(&loaded).filter(|i| !i.personal) {
            if let Some(linked) = &include.linked {
                overlay(&mut under, &linked.config);
            }
        }
        let under = under.remove(&path).unwrap_or_default();
        let mut own = own_config(&loaded);
        let key = own
            .keys()
            .find(|p| same_dest(p, &path))
            .cloned()
            .unwrap_or_else(|| path.clone());
        let edits = own.entry(key.clone()).or_default();
        for (group, values) in &taken {
            let into = edits.entry(group.clone()).or_default();
            for (id, value) in values {
                match under.get(group).and_then(|v| v.get(id)) == Some(value) {
                    true => into.remove(id),
                    false => into.insert(id.clone(), value.clone()),
                };
            }
        }
        edits.retain(|_, v| !v.is_empty());
        if edits.is_empty() {
            own.remove(&key);
        }
        if loaded.personal().is_some() {
            let mut set = self.included_set(&loaded, loaded.id)?;
            for (_, edits) in set.config.iter_mut().filter(|(p, _)| same_dest(p, &path)) {
                for (group, values) in &taken {
                    if let Some(theirs) = edits.get_mut(group) {
                        for id in values.keys() {
                            theirs.remove(id);
                        }
                    }
                }
                edits.retain(|_, v| !v.is_empty());
            }
            set.config.retain(|_, edits| !edits.is_empty());
            self.save_set_config(&set)?;
            if let Some(linked) = loaded
                .includes
                .iter_mut()
                .find(|i| i.set == set.id)
                .and_then(|i| i.linked.as_mut())
            {
                linked.config = set.config;
            }
        }
        merge_config(&mut loaded, &own);
        self.save_profile(profile, &loaded)
    }

    /// The set `id`, if `loaded` includes it, or its personal layer
    /// (which may have nothing in it yet).
    pub(super) fn included_set(&self, loaded: &Profile, id: Uuid) -> Result<crate::set::Set> {
        if id == loaded.id {
            if loaded.personal().is_none() {
                return Err(not_synced(loaded));
            }
            return Ok(self
                .load_personal_set(id)?
                .unwrap_or_else(|| Personal::new(&loaded.game).set(id)));
        }
        if loaded.include(id).is_none_or(|i| i.linked.is_none()) {
            return Err(Error::invalid(tr!(
                "set-not-included",
                profile = loaded.label(),
                id = id.to_string()
            )));
        }
        self.load_set(id)?
            .ok_or_else(|| Error::invalid(tr!("set-no-id", id = id.to_string())))
    }

    /// Reads settings the game changed in config files deployed to
    /// `target` back into the profile that's deployed there, before
    /// they're replaced or removed. Problems are reported as warnings.
    pub(super) fn read_back_config(&self, target: &DeployTarget) -> Result<()> {
        let mut state = self.deploy_state(target)?;
        let Some(profile) = state.profile.as_deref().and_then(|p| p.parse().ok()) else {
            return Ok(());
        };
        // A profile that's gone has nowhere to keep them.
        let Ok(mut loaded) = self.load_profile(&profile) else {
            return Ok(());
        };
        let registry = self.registry();
        let game = &registry.game(&loaded.game)?.value;
        let setup = self.config_setup(game)?;
        if setup.defs.is_empty() {
            return Ok(());
        }
        let roots = state.roots();
        let besides = setup.defs.besides(
            state
                .files
                .iter()
                .map(|(dst, f)| (dst, f.src.as_path(), f.mod_name.as_str())),
        );
        let snapshots = self.paths.generated().join(target.key()).join("config");
        let synced_profile = self.is_synced(&profile);
        let warn = |message: String| self.reporter.report(Event::Warning(message));
        let mut changed_profile = false;
        let mut changed_state = false;
        for (dest, entry) in &mut state.files {
            let Some(def) = setup.defs.find(dest).filter(|_| entry.rewritten) else {
                continue;
            };
            let path = roots.path(dest)?;
            let Ok(hash) = ContentHash::of_file(&path) else {
                continue;
            };
            if hash == entry.hash {
                continue;
            }
            let beside = beside_of(&besides, dest);
            let read_both = || -> Result<Edits> {
                let hook = self.config_format(&def.format)?;
                let before = fs::read(&entry.src).at(&entry.src)?;
                let before = read(hook, &setup, dest, beside, &before)?;
                let now = read(hook, &setup, dest, beside, &fs::read(&path).at(&path)?)?;
                let (now_edits, _) = checked_edits(&now, &now.values());
                Ok(config::changed(&before.values(), &now_edits))
            };
            let changes = match read_both() {
                Ok(changes) => changes,
                Err(e) => {
                    warn(format!(
                        "settings changed in game in {dest} couldn't be kept, since {e}"
                    ));
                    continue;
                }
            };
            // Synced ones aren't taken up: everyone has the profile's
            // value. They're kept aside (see in_game.rs) until deploying
            // puts it back.
            let synced_changes = synced::filter_file(&loaded.synced, dest, &changes, true);
            let changes = match synced_changes.is_empty() {
                true => changes,
                false => {
                    if self.is_followed(&profile)? {
                        let count: usize = synced_changes.values().map(BTreeMap::len).sum();
                        warn(tr!(
                            "config-synced-in-game",
                            count = count,
                            path = dest.to_string()
                        ));
                    }
                    self.record_in_game(&profile, dest, synced_changes)?;
                    synced::filter_file(&loaded.synced, dest, &changes, false)
                }
            };
            if !changes.is_empty() {
                // what the personal layer gives goes back to it, since
                // it'd win over the profile's own anyway
                let (personal, own) = split_personal(&loaded, dest, changes);
                for (id, changes) in personal {
                    if let Some(mut set) = self.load_set(id)? {
                        add_edits(&mut set.config, dest, changes);
                        self.save_set_config(&set)?;
                        changed_profile = true;
                    }
                }
                if !own.is_empty() && synced_profile {
                    // the person's own, since they aren't synced; the
                    // profile's own that they come to hide stay its own
                    let profiles_own = own_config(&loaded);
                    if loaded.personal().is_none() {
                        loaded.includes.push(personal_include(&loaded));
                    }
                    let mut set = self.included_set(&loaded, loaded.id)?;
                    add_edits(&mut set.config, dest, own);
                    self.save_set_config(&set)?;
                    if let Some(linked) = loaded
                        .includes
                        .iter_mut()
                        .find(|i| i.set == set.id)
                        .and_then(|i| i.linked.as_mut())
                    {
                        linked.config = set.config;
                    }
                    merge_config(&mut loaded, &profiles_own);
                    changed_profile = true;
                } else if !own.is_empty() {
                    add_edits(&mut loaded.config, dest, own);
                    changed_profile = true;
                }
            }
            // What the game made of it is now what's deployed, so the same
            // changes aren't read back again, and deploying puts the
            // profile's version back.
            let snapshot = dest.path.under(
                &snapshots
                    .join(format!("read-back-{hash}"))
                    .join(dest.root.as_str()),
            );
            if let Some(dir) = snapshot.parent() {
                fs::create_dir_all(dir).at(dir)?;
            }
            fs::copy(&path, &snapshot).at(&snapshot)?;
            entry.src = snapshot;
            entry.hash = hash;
            changed_state = true;
        }
        if changed_profile {
            self.save_profile(&profile, &loaded)?;
        }
        if changed_state {
            fsutil::write_json(&self.deploy_state_file(target), &state)?;
        }
        Ok(())
    }

    /// Makes deploying apply the settings `loaded` changes in config files:
    /// marks placements of config files as ones the game rewrites (so
    /// they're copied, and read back before they're replaced), and adds a
    /// placement of each changed file, written into patchwork's own folder,
    /// over the mod's or the game's own copy.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn place_config(
        &self,
        loaded: &Profile,
        ctx: &DeployContext<'_>,
        target: &DeployTarget,
        inputs: ContentHash,
        prev: &DeployState,
        roots: &ResolvedRoots,
        placements: &mut Vec<Resolved>,
        warnings: &mut Vec<String>,
    ) -> Result<()> {
        let setup = self.config_setup_with(ctx)?;
        if setup.defs.is_empty() {
            if !loaded.config.is_empty() {
                warnings.push(tr!("config-none", game = ctx.game.name.as_str()));
            }
            return Ok(());
        }
        for p in placements.iter_mut() {
            if setup.defs.find(&p.dst).is_some() {
                p.rewritten = true;
            }
        }
        // What the game definition sets, with the profile's own changes
        // over it.
        let defined = setup.defs.set();
        let mut wanted = defined.clone();
        config::overlay(&mut wanted, &loaded.config);
        if wanted.is_empty() {
            return Ok(());
        }
        let out = self
            .paths
            .generated()
            .join(target.key())
            .join("config")
            .join(inputs.to_string());
        let all_roots = roots.roots();
        let own = own_config(loaded);
        let besides = setup.defs.besides(
            placements
                .iter()
                .map(|p| (&p.dst, p.src.as_path(), p.mod_name.as_str())),
        );
        let mut added = Vec::new();
        for (path, edits) in &wanted {
            let Some(def) = setup.defs.find(path) else {
                warnings.push(tr!(
                    "config-not-config",
                    path = path.to_string(),
                    game = ctx.game.name.as_str()
                ));
                continue;
            };
            let defaults = edits_in(&defined, path);
            let beside = beside_of(&besides, path);
            // Nothing to apply them to when what it's beside isn't
            // deployed, like a mod that's off.
            if !def.beside.is_empty() && beside.is_none() {
                continue;
            }
            let winner = placements.iter().rev().find(|p| same_dest(&p.dst, path));
            let (dst, src, mod_name) = match winner {
                Some(p) => (p.dst.clone(), Some(p.src.clone()), p.mod_name.clone()),
                None => match original(&all_roots, prev, path)? {
                    Some(src) => (path.clone(), Some(src), String::new()),
                    // One patchwork started (below) is what's deployed,
                    // as the game has since rewritten it.
                    // One beside something is started afresh: what it was
                    // deployed with is all in the profile's settings, and
                    // whatever the game changed in it has been read back.
                    None if beside.is_some() => (path.clone(), None, String::new()),
                    None if defaults.is_some() => {
                        let deployed = prev
                            .files
                            .iter()
                            .find(|(d, _)| same_dest(d, path))
                            .map(|(_, f)| f.src.clone())
                            .filter(|src| src.is_file());
                        (path.clone(), deployed, String::new())
                    }
                    // Only the profile's own: a set's can be for a mod
                    // that's off in this profile.
                    None if edits_in(&own, path).is_none() => continue,
                    None => {
                        warnings.push(tr!("config-not-there", path = path.to_string()));
                        continue;
                    }
                },
            };
            let made = (|| -> Result<(Option<Vec<u8>>, Vec<String>)> {
                let hook = self.config_format(&def.format)?;
                let bytes = match &src {
                    Some(src) => fs::read(src).at(src)?,
                    // The game hasn't made it yet, so it's started with
                    // what the game definition sets, or for one beside
                    // something, with the profile's settings.
                    None => hook.hook.new_file().ok_or_else(|| {
                        Error::invalid(tr!("config-cant-start", format = def.format.as_str()))
                    })?,
                };
                let contents = read(hook, &setup, path, beside, &bytes)?;
                let (mut kept, mut problems) = match defaults {
                    Some(defaults) => config::checked_or_new(&contents, defaults),
                    None => (Edits::new(), Vec::new()),
                };
                let (own_kept, own_problems) =
                    checked_edits(&contents, &beyond_defaults(edits, defaults));
                for (group, values) in own_kept {
                    kept.entry(group).or_default().extend(values);
                }
                problems.extend(own_problems);
                if kept.is_empty() {
                    return Ok((None, problems));
                }
                let config = setup.config_for(&def.format);
                let ctx = ConfigContext::new(path, config).with_beside(beside);
                Ok((
                    Some(hook.hook.write(&ctx, &bytes, &answers(&kept))?),
                    problems,
                ))
            })();
            let bytes = match made {
                Ok((bytes, problems)) => {
                    warnings.extend(
                        problems
                            .into_iter()
                            .map(|p| tr!("config-problem", path = path.to_string(), problem = p)),
                    );
                    match bytes {
                        Some(bytes) => bytes,
                        None => continue,
                    }
                }
                Err(e) => {
                    warnings.push(tr!(
                        "config-failed",
                        path = path.to_string(),
                        error = e.to_string()
                    ));
                    continue;
                }
            };
            let file = dst.path.under(&out.join(dst.root.as_str()));
            // Written again each time, since the game's own copy can
            // change without the deploy's inputs changing; but only if it
            // has, since it might be deployed already.
            if fs::read(&file).ok().as_deref() != Some(&bytes[..]) {
                if let Some(dir) = file.parent() {
                    fs::create_dir_all(dir).at(dir)?;
                }
                fs::write(&file, &bytes).at(&file)?;
            }
            if let Err((_, message)) = roots.check(&dst) {
                warnings.push(message);
                continue;
            }
            added.push(Resolved {
                dst,
                src: file,
                mod_name,
                rewritten: true,
            });
        }
        placements.extend(added);
        Ok(())
    }

    /// Reads settings changed in game back into `profile`, if it's the one
    /// deployed to its target: the person's own, and synced ones kept aside
    /// (see [`Patchwork::changed_in_game`]). Done before anything reads
    /// its settings or deploys it, and worth doing once its game exits,
    /// so what changed shows straight away.
    pub fn read_back_for(&self, profile: &ProfileRef) -> Result<()> {
        let loaded = self.load_profile(profile)?;
        let target = self.deploy_target(&loaded)?;
        let deployed = self.deploy_state(&target)?.profile;
        if deployed.as_deref() == Some(&profile.to_string()) {
            self.read_back_config(&target)?;
        }
        Ok(())
    }

    /// The config files of `game`, and what's needed to read them.
    fn config_setup<'a>(&self, game: &'a GameDef) -> Result<Setup<'a>> {
        let registry = self.registry();
        let (config, _, _) = self.deploy_config(game)?;
        let ctx = DeployContext {
            game,
            config: &config,
            registry: &registry,
        };
        let mut defs = game.config.clone();
        defs.extend(self.deployer(&game.deployer.kind)?.config_files(&ctx)?);
        Ok(Setup {
            defs: ConfigDefs::new(defs)?,
            game,
        })
    }

    fn config_setup_with<'a>(&self, ctx: &DeployContext<'a>) -> Result<Setup<'a>> {
        let mut defs = ctx.game.config.clone();
        defs.extend(self.deployer(&ctx.game.deployer.kind)?.config_files(ctx)?);
        Ok(Setup {
            defs: ConfigDefs::new(defs)?,
            game: ctx.game,
        })
    }

    fn config_format(&self, id: &str) -> Result<&Hook<dyn ConfigFormat>> {
        self.config_formats
            .get(id)
            .ok_or_else(|| Error::invalid(format!("this build can't read `{id}` config files")))
    }

    /// The file deployed to `path` (in the spelling it has), its format's
    /// id, where it's read from, and what it has.
    fn config_contents(
        &self,
        loaded: &Profile,
        setup: &Setup<'_>,
        path: &Dest,
    ) -> Result<(Dest, String, Base, Contents)> {
        let def = setup.defs.find(path).ok_or_else(|| {
            Error::invalid(tr!(
                "config-not-a-config",
                path = path.to_string(),
                game = setup.game.name.as_str()
            ))
        })?;
        let bases = self.config_bases(loaded, setup)?;
        let (path, base) = bases
            .into_iter()
            .find(|(p, _)| same_dest(p, path))
            .ok_or_else(|| match def.beside.is_empty() {
                true => Error::invalid(tr!("config-missing", path = path.to_string())),
                false => Error::invalid(tr!("config-beside-off", path = path.to_string())),
            })?;
        let hook = self.config_format(&def.format)?;
        let bytes = base.bytes(hook, &path)?;
        let contents = read(hook, setup, &path, base.beside.as_ref(), &bytes)?;
        Ok((path, def.format.clone(), base, contents))
    }

    /// Every config file `loaded` could deploy, and where its settings
    /// are read from: the copy of the last of its enabled, locked mods to
    /// deploy it, or else the game's own.
    fn config_bases(&self, loaded: &Profile, setup: &Setup<'_>) -> Result<BTreeMap<Dest, Base>> {
        let target = self.deploy_target(loaded)?;
        let Some(resolved) = self.resolve_roots(&target)? else {
            return Err(not_installed(setup.game));
        };
        let roots = resolved.roots();
        let state = self.deploy_state(&target)?;
        let mut bases: BTreeMap<Dest, Base> = BTreeMap::new();

        if let Some(lock) = self.load_lock(&loaded.reference())? {
            let game = setup.game;
            let deployer = self.deployer(&game.deployer.kind)?;
            let (config, _, _) = self.deploy_config(game)?;
            let registry = self.registry();
            let ctx = DeployContext {
                game,
                config: &config,
                registry: &registry,
            };
            let files = GameFiles::new(roots.game_path(), &state);
            let order = deploy_order(loaded, &lock);
            let (mods, _) = self.installed(loaded, game, Some(&files), &order)?;
            let desired = deployer.plan(&ctx, &mods)?;
            let placements =
                deploy::resolve(deployer.kind(), desired.placements, &mods, None, &resolved)?;
            let besides = setup.defs.besides(
                placements
                    .iter()
                    .map(|p| (&p.dst, p.src.as_path(), p.mod_name.as_str())),
            );
            for p in placements {
                if setup.defs.find(&p.dst).is_none() {
                    continue;
                }
                let key = bases
                    .keys()
                    .find(|k| same_dest(k, &p.dst))
                    .cloned()
                    .unwrap_or(p.dst);
                let from = (!p.mod_name.is_empty()).then_some(p.mod_name);
                let base = Base {
                    src: Some(p.src),
                    from,
                    beside: None,
                    untouched: None,
                };
                bases.insert(key, base);
            }
            // One for each thing that has a file beside it: the copy a mod
            // ships, if one does, or else the game's own, or none yet.
            for (path, beside) in besides {
                match bases.iter_mut().find(|(k, _)| same_dest(k, &path)) {
                    Some((_, base)) => base.beside = Some(beside),
                    None => {
                        let src = original(&roots, &state, &path)?;
                        let untouched = untouched(&roots, &state, &path);
                        let beside = Some(beside);
                        bases.insert(
                            path,
                            Base {
                                src,
                                from: None,
                                beside,
                                untouched,
                            },
                        );
                    }
                }
            }
        }

        let defined = setup.defs.set();
        for (root, folder) in setup.defs.folders() {
            let Some(root_path) = roots.get(&root) else {
                continue;
            };
            let dir = if folder.is_empty() {
                root_path.to_owned()
            } else {
                root_path.join(&folder)
            };
            for entry in walkdir::WalkDir::new(&dir)
                .sort_by_file_name()
                .into_iter()
                .flatten()
            {
                if !entry.file_type().is_file() {
                    continue;
                }
                let Some(rel) = entry
                    .path()
                    .strip_prefix(root_path)
                    .ok()
                    .and_then(|rel| RelPath::new(&rel.to_string_lossy()).ok())
                else {
                    continue;
                };
                let dest = Dest::new(root.clone(), rel);
                // files beside something were found above, from that
                let found = setup.defs.find(&dest);
                if found.is_none_or(|def| !def.beside.is_empty())
                    || bases.keys().any(|k| same_dest(k, &dest))
                {
                    continue;
                }
                let src = match original(&roots, &state, &dest)? {
                    Some(src) => Some(src),
                    // One patchwork started for what the game definition
                    // sets: what's deployed, as the game has left it.
                    None if state.files.get(&dest).is_some_and(|f| f.backup.is_none())
                        && edits_in(&defined, &dest).is_some() =>
                    {
                        Some(entry.path().to_owned())
                    }
                    None => None,
                };
                if let Some(src) = src {
                    let base = Base {
                        src: Some(src),
                        from: None,
                        beside: None,
                        untouched: untouched(&roots, &state, &dest),
                    };
                    bases.insert(dest, base);
                }
            }
        }
        Ok(bases)
    }
}

impl Setup<'_> {
    /// Format `id`'s `[ext.<extension>.<name>]` table, or an empty one.
    fn config_for(&self, id: &str) -> &toml::Table {
        static EMPTY: std::sync::LazyLock<toml::Table> = std::sync::LazyLock::new(toml::Table::new);
        id.split_once('.')
            .and_then(|(ext, name)| self.game.hook_config(ext, name))
            .unwrap_or(&EMPTY)
    }
}

/// `bytes`, the file deployed to `path`, as `hook` reads it.
fn read(
    hook: &Hook<dyn ConfigFormat>,
    setup: &Setup<'_>,
    path: &Dest,
    beside: Option<&Beside>,
    bytes: &[u8],
) -> Result<Contents> {
    let config = setup.config_for(&crate::ext::hook_id(hook.ext, hook.name));
    let ctx = ConfigContext::new(path, config).with_beside(beside);
    hook.hook.read(&ctx, bytes)
}

/// What's in `src`, or with `None`, a file `hook` starts for `path`, which
/// isn't there yet.
fn start_from(hook: &Hook<dyn ConfigFormat>, src: Option<&Path>, path: &Dest) -> Result<Vec<u8>> {
    match src {
        Some(src) => fs::read(src).at(src),
        None => hook.hook.new_file().ok_or_else(|| {
            Error::invalid(tr!(
                "config-cant-start-path",
                path = path.to_string(),
                format = crate::ext::hook_id(hook.ext, hook.name)
            ))
        }),
    }
}

/// The settings in `edits` that aren't just what the game definition
/// sets (`defaults`): the profile's own changes, which have to be
/// settings the file has.
fn beyond_defaults(edits: &Edits, defaults: Option<&Edits>) -> Edits {
    let mut left = Edits::new();
    for (group, values) in edits {
        for (id, value) in values {
            if defaults.and_then(|d| d.get(group)?.get(id)) != Some(value) {
                left.entry(group.clone())
                    .or_default()
                    .insert(id.clone(), value.clone());
            }
        }
    }
    left
}

/// The game's own copy of `dest`, as it is without what patchwork
/// deployed, like [`GameFiles::original`] for any root.
fn original(roots: &Roots, state: &DeployState, dest: &Dest) -> Result<Option<PathBuf>> {
    let Ok(path) = roots.path(dest) else {
        return Ok(None);
    };
    Ok(match state.files.get(dest) {
        Some(deployed) if !changed_since_deployed(&path, deployed) => deployed.backup.clone(),
        _ => path.is_file().then_some(path),
    })
}

/// The game's own copy of `dest` as patchwork hasn't changed it: what it
/// was before patchwork deployed over it, or the file itself where
/// patchwork hasn't. `None` for one patchwork started.
fn untouched(roots: &Roots, state: &DeployState, dest: &Dest) -> Option<PathBuf> {
    let path = roots.path(dest).ok()?;
    match state.files.get(dest) {
        Some(deployed) => deployed.backup.clone(),
        None => path.is_file().then_some(path),
    }
}

/// What `loaded` changes in the file deployed to `path`, matched ignoring
/// case, since mods rarely agree on it.
fn edits_for<'a>(loaded: &'a Profile, path: &Dest) -> Option<&'a Edits> {
    edits_in(&loaded.config, path)
}

/// The names of the sets `loaded` includes that change settings in `path`.
fn sets_editing(loaded: &Profile, path: &Dest) -> Vec<String> {
    loaded
        .includes
        .iter()
        .filter_map(|i| i.linked.as_ref())
        .filter(|l| edits_in(&l.config, path).is_some())
        .map(|l| l.folder.name.clone())
        .collect()
}

/// The sets `loaded` includes, for saving `path`'s settings in, in the
/// order their settings go over each other. If it's `synced`, its personal
/// layer is among them even while there's nothing in it.
fn config_sets(loaded: &Profile, path: &Dest, synced: bool) -> Vec<ConfigSet> {
    let mut sets: Vec<ConfigSet> = in_order(loaded)
        .filter_map(|i| Some((i, i.linked.as_ref()?)))
        .map(|(i, l)| ConfigSet {
            id: l.folder.id,
            name: l.folder.name.clone(),
            edited: edits_in(&l.config, path).is_some(),
            personal: i.personal,
        })
        .collect();
    if synced && loaded.personal().is_none() {
        sets.push(ConfigSet {
            id: loaded.id,
            name: PERSONAL_NAME.to_owned(),
            edited: false,
            personal: true,
        });
    }
    sets
}

/// Where changes to `path`'s settings go unless said otherwise. On a
/// `synced` profile, they're the person's own: in a set included
/// personally that changes them, or the one whose linked folder the
/// file's mod is in, or else its personal layer. Otherwise, the set whose
/// linked folder its mod is in (the one whose copy it is, or that it's
/// named like), as editing the folder's mods changes the set, or else the
/// profile, unless only a shared set changes them.
fn default_save_to(
    loaded: &Profile,
    path: &Dest,
    base: Option<&Base>,
    title: Option<&str>,
    synced: bool,
) -> SaveTo {
    let owner = base
        .and_then(Base::owner)
        .or_else(|| owner_by_name(loaded, None, path, title));
    if let Some(m) = owner.as_deref().and_then(|name| loaded.find(name))
        && loaded.is_linked(m)
        && let Some(id) = m.folder
        && (!synced || is_personal(loaded, id))
    {
        return SaveTo::Set(id);
    }
    let sets: Vec<&Include> = in_order(loaded).collect();
    let last = |personal: bool| {
        sets.iter()
            .rev()
            .filter(|i| i.personal == personal)
            .filter_map(|i| i.linked.as_ref())
            .find(|l| edits_in(&l.config, path).is_some())
            .map(|l| SaveTo::Set(l.folder.id))
    };
    // the personal layer's win over the profile's, which win over the
    // shared sets'
    if let Some(to) = last(true) {
        return to;
    }
    if synced {
        return SaveTo::Set(loaded.id);
    }
    if edits_in(&own_config(loaded), path).is_none()
        && let Some(to) = last(false)
    {
        return to;
    }
    SaveTo::Profile
}

/// The one mod in `profile` named like the config file at `path` or its
/// `title`, ignoring case and anything but letters and digits: by the
/// file's name, the last `.`-separated part of it (for a name like
/// `com.author.name`), or its title. A mod goes by its name or the last
/// `-`-separated part of its id (for a Thunderstore-style `Author-Name`).
/// Names under three letters are too likely to match by chance. With no
/// profile mod named like it, the one dependency in `lock` that is, so a
/// dependency's settings can be offered from it too.
pub(super) fn owner_by_name(
    profile: &Profile,
    lock: Option<&Lockfile>,
    path: &Dest,
    title: Option<&str>,
) -> Option<String> {
    fn key(s: &str) -> Option<String> {
        let key: String = s
            .chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect();
        (key.chars().count() >= 3).then_some(key)
    }
    let file = path.path.as_str().rsplit('/').next().unwrap_or_default();
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    let last = stem.rsplit('.').next().unwrap_or(stem);
    let names: Vec<String> = [Some(stem), Some(last), title]
        .into_iter()
        .flatten()
        .filter_map(key)
        .collect();
    let named_like = |name: &str, id: &str| {
        let id = id.rsplit(['-', '/']).next().unwrap_or(id);
        [name, id]
            .into_iter()
            .filter_map(key)
            .any(|k| names.contains(&k))
    };
    let only =
        |mut matching: Vec<&str>| (matching.len() == 1).then(|| matching.remove(0).to_owned());
    let own: Vec<&str> = profile
        .mods
        .iter()
        .filter(|m| named_like(&m.name, &m.id))
        .map(|m| m.name.as_str())
        .collect();
    if !own.is_empty() {
        return only(own);
    }
    let in_profile = |m: &LockedMod| {
        profile
            .mods
            .iter()
            .any(|p| p.source == m.source && p.id == m.id)
    };
    only(
        lock.into_iter()
            .flat_map(|l| &l.mods)
            .filter(|m| !in_profile(m) && named_like(&m.name, &m.id))
            .map(|m| m.name.as_str())
            .collect(),
    )
}

/// Splits settings changed in game in the file at `path` into those that
/// go back to the personal layer or a set included personally (the last
/// that changes each, by its id), and the rest, which are the profile's.
fn split_personal(loaded: &Profile, path: &Dest, changes: Edits) -> (Vec<(Uuid, Edits)>, Edits) {
    let mut personal: Vec<(Uuid, Edits)> = Vec::new();
    let mut own = Edits::new();
    for (group, values) in changes {
        for (field, value) in values {
            let owner = loaded
                .includes
                .iter()
                .rev()
                .filter(|i| i.personal)
                .filter_map(|i| i.linked.as_ref())
                .find(|l| {
                    edits_in(&l.config, path)
                        .is_some_and(|e| e.get(&group).is_some_and(|v| v.contains_key(&field)))
                })
                .map(|l| l.folder.id);
            let into = match owner {
                Some(id) => match personal.iter().position(|(p, _)| *p == id) {
                    Some(at) => &mut personal[at].1,
                    None => {
                        personal.push((id, Edits::new()));
                        &mut personal.last_mut().expect("just pushed").1
                    }
                },
                None => &mut own,
            };
            into.entry(group.clone()).or_default().insert(field, value);
        }
    }
    (personal, own)
}

/// Adds `changes` to what `config` changes in the file at `path`.
pub(super) fn add_edits(config: &mut FileEdits, path: &Dest, changes: Edits) {
    let key = config
        .keys()
        .find(|p| same_dest(p, path))
        .cloned()
        .unwrap_or_else(|| path.clone());
    let edits = config.entry(key).or_default();
    for (group, values) in changes {
        edits.entry(group).or_default().extend(values);
    }
}

/// `edits` for a file, but with the settings `cover` changes as `before`
/// has them, if it has them.
fn keep_covered(edits: &Edits, before: Option<&Edits>, cover: &Edits) -> Edits {
    let covers = |group: &str, id: &str| cover.get(group).is_some_and(|v| v.contains_key(id));
    let mut kept = Edits::new();
    let changed = edits.iter().map(|e| (e, false));
    let had = before.into_iter().flatten().map(|e| (e, true));
    for ((group, values), from_before) in changed.chain(had) {
        for (id, value) in values {
            if covers(group, id) == from_before {
                kept.entry(group.clone())
                    .or_default()
                    .insert(id.clone(), value.clone());
            }
        }
    }
    kept
}

/// Whether the set `id` is `loaded`'s personal layer or one it includes
/// personally.
fn is_personal(loaded: &Profile, id: Uuid) -> bool {
    loaded.include(id).is_some_and(|i| i.personal)
}

/// `loaded`'s includes in the order their settings go over each other:
/// shared sets', then the personal ones', which go over the profile's own.
fn in_order(loaded: &Profile) -> impl Iterator<Item = &Include> {
    let (personal, shared): (Vec<&Include>, Vec<&Include>) =
        loaded.includes.iter().partition(|i| i.personal);
    shared.into_iter().chain(personal)
}

fn not_synced(loaded: &Profile) -> Error {
    Error::invalid(tr!("config-not-synced", profile = loaded.label()))
}

/// The state of the setting `field` in `group` in `settings`, added if
/// it's not there yet.
fn setting_state<'a>(
    settings: &'a mut Vec<SettingState>,
    rules: &[SyncRule],
    path: &Dest,
    group: &str,
    field: &str,
) -> &'a mut SettingState {
    let at = match settings
        .iter()
        .position(|s| s.group == group && s.field == field)
    {
        Some(at) => at,
        None => {
            settings.push(SettingState {
                group: group.to_owned(),
                field: field.to_owned(),
                synced: synced::is_setting_synced(rules, path, group, field),
                profile: None,
                yours: None,
                in_game: None,
            });
            settings.len() - 1
        }
    };
    &mut settings[at]
}

/// `answers`' values as edits; their picks mean nothing for config files.
fn edits_of(answers: &[Answer]) -> Edits {
    let mut edits = Edits::new();
    for answer in answers {
        if !answer.values.is_empty() {
            edits
                .entry(answer.group.clone())
                .or_default()
                .extend(answer.values.clone());
        }
    }
    edits
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(mods: &[(&str, &str)]) -> Profile {
        let mut p = Profile::new("game", "default");
        p.mods = mods
            .iter()
            .map(|(name, id)| {
                toml::from_str(&format!("name = {name:?}\nsource = \"ts\"\nid = {id:?}")).unwrap()
            })
            .collect();
        p
    }

    #[test]
    fn config_files_go_to_the_mod_named_like_them() {
        let p = profile(&[
            ("R2API", "RiskofThunder-R2API"),
            ("Better UI", "XoXFaby-BetterUI"),
            ("UI", "Someone-UI"),
            ("Fast", "One-Fast"),
            ("Fast Two", "Two-Fast"),
        ]);
        let owner = |path: &str, title| owner_by_name(&p, None, &path.parse().unwrap(), title);
        // by the last part of a GUID-like name, by title, and by id
        assert_eq!(
            owner("BepInEx/config/com.bepis.r2api.cfg", None).as_deref(),
            Some("R2API")
        );
        assert_eq!(
            owner("BepInEx/config/x.y.cfg", Some("Better UI")).as_deref(),
            Some("Better UI")
        );
        assert_eq!(
            owner("BepInEx/config/BetterUI.cfg", None).as_deref(),
            Some("Better UI")
        );
        // too short to tell, matching two mods, or none
        assert_eq!(owner("BepInEx/config/ui.cfg", None), None);
        assert_eq!(owner("BepInEx/config/fast.cfg", None), None);
        assert_eq!(owner("BepInEx/config/BepInEx.cfg", None), None);
    }

    #[test]
    fn config_files_go_to_a_dependency_named_like_them() {
        use crate::hash::ContentHash;
        use crate::lock::{LOCK_SCHEMA, LockedGame};
        use crate::source::{ArtifactFormat, ArtifactLocation};
        let locked = |name: &str, id: &str| LockedMod {
            name: name.to_owned(),
            source: "ts".to_owned(),
            id: id.to_owned(),
            requested: None,
            version: None,
            hash: ContentHash::of(id.as_bytes()),
            format: ArtifactFormat::File,
            artifact: ArtifactLocation::Url {
                url: format!("https://example.com/{id}"),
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
        };
        let p = profile(&[("Better UI", "XoXFaby-BetterUI")]);
        let lock = Lockfile {
            schema: LOCK_SCHEMA,
            game: LockedGame {
                id: "g".to_owned(),
                env: Default::default(),
            },
            mods: vec![
                locked("Better UI", "XoXFaby-BetterUI"),
                locked("R2API", "RiskofThunder-R2API"),
                locked("Hook Lib", "One-HookLib"),
                locked("Hook Lib 2", "Two-HookLib"),
                locked("BetterUI", "Someone-BetterUI"),
            ],
        };
        let owner = |path: &str| owner_by_name(&p, Some(&lock), &path.parse().unwrap(), None);
        // a dependency when no profile mod is named like it
        assert_eq!(
            owner("BepInEx/config/com.bepis.r2api.cfg").as_deref(),
            Some("R2API")
        );
        // the profile's mod first, even with a dependency named like it too
        assert_eq!(
            owner("BepInEx/config/BetterUI.cfg").as_deref(),
            Some("Better UI")
        );
        // two dependencies named like it
        assert_eq!(owner("BepInEx/config/HookLib.cfg"), None);
    }
}
