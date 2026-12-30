//! The GUI's preferences, declared once: every one is a [`PrefSpec`], so
//! Settings can draw them, `prefs.js` can read and change them, and
//! loadouts can save and apply them, without any of those knowing about a
//! single one. See docs/design/ui-settings.md.
//!
//! A pref's id is where it lives in `<config>/gui.toml`, as a dotted path
//! (`theme.density` is `density` in `[theme]`), so the typed views of the
//! file ([`crate::themes::GuiPrefs`]) read the same values. A pref at its
//! default isn't written, as those typed views don't write theirs either:
//! changing a default reaches everyone who never picked anything.

use std::path::Path;

use serde::{Deserialize, Serialize};

/// A pref's value as `gui.toml` and the frontend see it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PrefValue {
    Bool(bool),
    Text(String),
}

impl PrefValue {
    fn to_toml(&self) -> toml::Value {
        match self {
            PrefValue::Bool(b) => toml::Value::Boolean(*b),
            PrefValue::Text(s) => toml::Value::String(s.clone()),
        }
    }

    fn from_toml(value: &toml::Value) -> Option<Self> {
        match value {
            toml::Value::Boolean(b) => Some(PrefValue::Bool(*b)),
            toml::Value::String(s) => Some(PrefValue::Text(s.clone())),
            _ => None,
        }
    }
}

/// What values a pref takes.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum PrefKind {
    Bool,
    /// One of `choices`, as written in `gui.toml`.
    Choice {
        choices: &'static [&'static str],
    },
    /// Any text, such as a theme's id.
    Text,
}

/// Which part of a loadout a pref is saved in (see the design doc).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Group {
    /// Theme, mode, density and the like.
    Look,
    /// What shows where, and how lists are viewed and sorted.
    Layout,
    /// What things do.
    Behaviour,
}

/// Which section of Settings → Patchwork draws a pref.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Section {
    Appearance,
    Layout,
    Behaviour,
}

/// How Settings shows a pref (see prefsform.js): message ids, as in
/// `locales/*/gui.ftl`.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Shown {
    pub section: Section,
    /// Its label's message, `settings-<name>`; what a change to it is
    /// called (in undo and the status bar) is `autosave-label-<name>`.
    pub label: &'static str,
    /// Whether there's a note under it, message `<label>-note`.
    pub note: bool,
    /// What each choice's message starts with: choice `c` says message
    /// `<choices>-<c>`. A choice of `on` and `off` is a checkbox instead.
    pub choices: &'static str,
}

/// One preference.
#[derive(Debug, Clone, Serialize)]
pub struct PrefSpec {
    /// Its dotted path in `gui.toml`.
    pub id: &'static str,
    #[serde(flatten)]
    pub kind: PrefKind,
    pub default: DefaultValue,
    /// The loadout group it's saved in; `None` for one no loadout has.
    pub group: Option<Group>,
    /// Where Settings draws it, if it does; `None` for one with controls
    /// of its own (the theme picker, Advanced's checkbox).
    pub shown: Option<Shown>,
}

/// A spec's default, which has to be `const`.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(untagged)]
pub enum DefaultValue {
    Bool(bool),
    Text(&'static str),
}

impl DefaultValue {
    pub fn value(self) -> PrefValue {
        match self {
            DefaultValue::Bool(b) => PrefValue::Bool(b),
            DefaultValue::Text(s) => PrefValue::Text(s.to_owned()),
        }
    }
}

impl PrefSpec {
    const fn choice(id: &'static str, choices: &'static [&'static str], group: Group) -> Self {
        PrefSpec {
            id,
            kind: PrefKind::Choice { choices },
            default: DefaultValue::Text(choices[0]),
            group: Some(group),
            shown: None,
        }
    }

    const fn bool(id: &'static str, default: bool, group: Option<Group>) -> Self {
        PrefSpec {
            id,
            kind: PrefKind::Bool,
            default: DefaultValue::Bool(default),
            group,
            shown: None,
        }
    }

    /// Drawn in `section` of Settings, labelled by message `label` (with a
    /// note, `<label>-note`, if `note`), its choices' messages starting
    /// with `label` too.
    const fn shown(self, section: Section, label: &'static str, note: bool) -> Self {
        self.shown_with(section, label, note, label)
    }

    /// As [`Self::shown`], with the choices' messages starting `choices`.
    const fn shown_with(
        self,
        section: Section,
        label: &'static str,
        note: bool,
        choices: &'static str,
    ) -> Self {
        PrefSpec {
            shown: Some(Shown {
                section,
                label,
                note,
                choices,
            }),
            ..self
        }
    }

    /// Whether `value` is one this pref takes.
    fn takes(&self, value: &PrefValue) -> bool {
        match (self.kind, value) {
            (PrefKind::Bool, PrefValue::Bool(_)) => true,
            (PrefKind::Choice { choices }, PrefValue::Text(s)) => choices.contains(&s.as_str()),
            (PrefKind::Text, PrefValue::Text(_)) => true,
            _ => false,
        }
    }
}

/// Every pref, a choice's default first among its choices, in the order
/// Settings draws them. The `theme.*` ones are
/// [`crate::themes::ThemePrefs`]' fields, which theme.js saves through
/// here too, but for the theme's options and the games' themes (not prefs).
pub const PREFS: &[PrefSpec] = &[
    // Look
    PrefSpec {
        id: "theme.theme",
        kind: PrefKind::Text,
        default: DefaultValue::Text("default"),
        group: Some(Group::Look),
        shown: None,
    },
    PrefSpec::choice("theme.mode", &["system", "light", "dark"], Group::Look).shown(
        Section::Appearance,
        "settings-mode",
        false,
    ),
    PrefSpec::choice("theme.density", &["normal", "compact"], Group::Look).shown(
        Section::Appearance,
        "settings-density",
        true,
    ),
    PrefSpec::choice(
        "look.zoom",
        &["100", "90", "110", "125", "150"],
        Group::Look,
    )
    .shown(Section::Appearance, "settings-zoom", true),
    PrefSpec::choice("theme.sidebar_picture", &["on", "off"], Group::Look).shown(
        Section::Appearance,
        "settings-sidebar-picture",
        true,
    ),
    PrefSpec::bool("theme.reduce_motion", false, Some(Group::Look)).shown(
        Section::Appearance,
        "settings-reduce-motion",
        true,
    ),
    PrefSpec::choice("theme.game_themes", &["on", "accent", "off"], Group::Look).shown(
        Section::Appearance,
        "settings-game-themes",
        false,
    ),
    // Layout
    PrefSpec::choice("mods.view", &["list", "cards"], Group::Layout).shown_with(
        Section::Layout,
        "settings-mods-view",
        true,
        "mods-view",
    ),
    PrefSpec::choice("mods.order", &["arranged", "load"], Group::Layout).shown_with(
        Section::Layout,
        "settings-mods-order",
        true,
        "mods-order",
    ),
    PrefSpec::bool("browse.show_hidden", false, Some(Group::Layout)).shown(
        Section::Layout,
        "settings-show-hidden",
        true,
    ),
    PrefSpec::choice(
        "games.sort",
        &["name", "mods", "profiles", "updates"],
        Group::Layout,
    )
    .shown_with(Section::Layout, "settings-games-sort", false, "games-sort"),
    PrefSpec::choice(
        "sidebar.start",
        &["last", "open", "collapsed"],
        Group::Layout,
    )
    .shown(Section::Layout, "settings-sidebar-start", false),
    // Behaviour
    PrefSpec::bool("mods.confirm_remove", true, Some(Group::Behaviour)).shown(
        Section::Behaviour,
        "settings-confirm-remove",
        true,
    ),
    PrefSpec::bool("games.search_enter", true, Some(Group::Behaviour)).shown(
        Section::Behaviour,
        "settings-search-enter",
        true,
    ),
    PrefSpec::choice("theme.swipe", &["natural", "reversed"], Group::Behaviour).shown(
        Section::Behaviour,
        "settings-swipe",
        true,
    ),
    // which settings show is about the person, not the setup
    PrefSpec::bool("advanced", false, None),
];

/// The spec of pref `id`.
pub fn spec(id: &str) -> Option<&'static PrefSpec> {
    PREFS.iter().find(|spec| spec.id == id)
}

/// The prefs and the values picked for them, for `prefs.js`.
#[derive(Debug, Serialize)]
pub struct Prefs {
    pub specs: &'static [PrefSpec],
    /// The value of each pref that's set to something it takes; the rest
    /// are at their defaults.
    pub values: toml::Table,
}

fn gui_toml(config: &Path) -> std::path::PathBuf {
    config.join("gui.toml")
}

fn read(config: &Path) -> Result<toml::Table, String> {
    patchwork_core::fsutil::read_toml(&gui_toml(config))
        .map(Option::unwrap_or_default)
        .map_err(|e| e.to_string())
}

/// The value at dotted `path` in `table`.
fn lookup<'a>(table: &'a toml::Table, path: &str) -> Option<&'a toml::Value> {
    let (parents, key) = match path.rsplit_once('.') {
        Some((parents, key)) => (Some(parents), key),
        None => (None, path),
    };
    let mut table = table;
    for part in parents.into_iter().flat_map(|p| p.split('.')) {
        table = table.get(part)?.as_table()?;
    }
    table.get(key)
}

/// Puts `value` at dotted `path` in `table`, or takes what's there away
/// (with any table that leaves empty) for `None`.
fn put(table: &mut toml::Table, path: &str, value: Option<toml::Value>) -> Result<(), String> {
    match path.split_once('.') {
        None => {
            match value {
                Some(value) => table.insert(path.to_owned(), value),
                None => table.remove(path),
            };
            Ok(())
        }
        Some((head, rest)) => {
            if value.is_none() && !table.contains_key(head) {
                return Ok(());
            }
            let child = table
                .entry(head)
                .or_insert_with(|| toml::Value::Table(toml::Table::new()))
                .as_table_mut()
                .ok_or_else(|| format!("{head} in gui.toml isn't a table"))?;
            put(child, rest, value)?;
            if child.is_empty() {
                table.remove(head);
            }
            Ok(())
        }
    }
}

/// Reads the prefs from `<config>/gui.toml`.
pub fn load(config: &Path) -> Result<Prefs, String> {
    let file = read(config)?;
    let values = PREFS
        .iter()
        .filter_map(|spec| {
            let value = PrefValue::from_toml(lookup(&file, spec.id)?)?;
            spec.takes(&value)
                .then(|| (spec.id.to_owned(), value.to_toml()))
        })
        .collect();
    Ok(Prefs {
        specs: PREFS,
        values,
    })
}

/// Sets pref `id` to `value`, or back to its default for `None`, and gives
/// back the value it has now.
pub fn set(config: &Path, id: &str, value: Option<PrefValue>) -> Result<PrefValue, String> {
    let spec = spec(id).ok_or_else(|| format!("there's no setting {id}"))?;
    let default = spec.default.value();
    let value = value.unwrap_or_else(|| default.clone());
    if !spec.takes(&value) {
        return Err(format!("{id} can't be {value:?}"));
    }
    let mut file = read(config)?;
    let stored = (value != default).then(|| value.to_toml());
    put(&mut file, id, stored)?;
    patchwork_core::fsutil::write_toml(&gui_toml(config), &file).map_err(|e| e.to_string())?;
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::themes::GuiPrefs;

    fn scratch() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    #[test]
    fn ids_are_unique() {
        let mut ids: Vec<_> = PREFS.iter().map(|s| s.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), PREFS.len());
    }

    /// Every value a `theme.*` or `advanced` pref takes is one the typed
    /// view of gui.toml reads back as the same thing.
    #[test]
    fn typed_view_reads_every_choice() {
        let dir = scratch();
        for spec in PREFS {
            let values = match spec.kind {
                PrefKind::Bool => vec![PrefValue::Bool(true), PrefValue::Bool(false)],
                PrefKind::Choice { choices } => choices
                    .iter()
                    .map(|c| PrefValue::Text((*c).to_owned()))
                    .collect(),
                PrefKind::Text => vec![PrefValue::Text("some-theme".into())],
            };
            for value in values {
                set(dir.path(), spec.id, Some(value.clone())).unwrap();
                let typed = GuiPrefs::load(dir.path()).unwrap();
                assert!(
                    !typed
                        .theme
                        .rest
                        .contains_key(spec.id.trim_start_matches("theme.")),
                    "{} = {value:?} wasn't read by ThemePrefs",
                    spec.id
                );
                // what the typed view writes back is what was set
                typed.save(dir.path()).unwrap();
                let back = load(dir.path()).unwrap();
                let read = back
                    .values
                    .get(spec.id)
                    .map(|v| PrefValue::from_toml(v).unwrap())
                    .unwrap_or_else(|| spec.default.value());
                assert_eq!(read, value, "{}", spec.id);
            }
            set(dir.path(), spec.id, None).unwrap();
        }
        // all back at their defaults (ThemePrefs writes some of its own
        // defaults, which read the same)
        for (id, value) in load(dir.path()).unwrap().values {
            let default = spec(&id).unwrap().default.value();
            assert_eq!(PrefValue::from_toml(&value).unwrap(), default, "{id}");
        }
    }

    /// Settings has words for every pref it draws.
    #[test]
    fn shown_prefs_have_messages() {
        let ftl = include_str!("../locales/en-US/gui.ftl");
        let has = |id: &str| ftl.lines().any(|line| line.starts_with(&format!("{id} =")));
        for spec in PREFS {
            let Some(shown) = spec.shown else { continue };
            let name = shown
                .label
                .strip_prefix("settings-")
                .expect("settings-<name>");
            let mut ids = vec![shown.label.to_owned(), format!("autosave-label-{name}")];
            if shown.note {
                ids.push(format!("{}-note", shown.label));
            }
            if let PrefKind::Choice { choices } = spec.kind
                && choices != ["on", "off"]
            {
                ids.extend(choices.iter().map(|c| format!("{}-{c}", shown.choices)));
            }
            for id in ids {
                assert!(has(&id), "{}: no message {id}", spec.id);
            }
        }
    }

    #[test]
    fn keeps_what_it_doesnt_know() {
        let dir = scratch();
        std::fs::write(
            dir.path().join("gui.toml"),
            "favorites = [\"ror2\"]\nlater = 1\n[theme]\nsoon = \"x\"\n",
        )
        .unwrap();
        set(
            dir.path(),
            "theme.density",
            Some(PrefValue::Text("compact".into())),
        )
        .unwrap();
        set(
            dir.path(),
            "mods.view",
            Some(PrefValue::Text("cards".into())),
        )
        .unwrap();
        let file = read(dir.path()).unwrap();
        assert_eq!(lookup(&file, "later").unwrap().as_integer(), Some(1));
        assert_eq!(lookup(&file, "theme.soon").unwrap().as_str(), Some("x"));
        assert_eq!(
            lookup(&file, "theme.density").unwrap().as_str(),
            Some("compact")
        );
        assert_eq!(lookup(&file, "mods.view").unwrap().as_str(), Some("cards"));
        assert!(
            GuiPrefs::load(dir.path())
                .unwrap()
                .favorites
                .contains("ror2")
        );
        // back to the default: [mods] goes, [theme] stays for soon
        set(dir.path(), "mods.view", None).unwrap();
        set(dir.path(), "theme.density", None).unwrap();
        let file = read(dir.path()).unwrap();
        assert!(!file.contains_key("mods"));
        assert_eq!(lookup(&file, "theme.soon").unwrap().as_str(), Some("x"));
    }

    #[test]
    fn refuses_what_a_pref_doesnt_take() {
        let dir = scratch();
        assert!(
            set(
                dir.path(),
                "mods.view",
                Some(PrefValue::Text("grid".into()))
            )
            .is_err()
        );
        assert!(set(dir.path(), "advanced", Some(PrefValue::Text("yes".into()))).is_err());
        assert!(set(dir.path(), "no.such", Some(PrefValue::Bool(true))).is_err());
        assert!(!dir.path().join("gui.toml").exists());
    }

    #[test]
    fn ignores_bad_values_in_the_file() {
        let dir = scratch();
        std::fs::write(
            dir.path().join("gui.toml"),
            "advanced = \"yes\"\n[mods]\nview = \"grid\"\norder = \"load\"\n",
        )
        .unwrap();
        let prefs = load(dir.path()).unwrap();
        assert!(!prefs.values.contains_key("advanced"));
        assert!(!prefs.values.contains_key("mods.view"));
        assert_eq!(prefs.values["mods.order"].as_str(), Some("load"));
    }
}
