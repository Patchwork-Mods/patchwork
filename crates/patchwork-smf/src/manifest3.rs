//! SMF 3's manifest (`frameworkVersion` 3.x), from its documentation and
//! `manifest-schema.json`. It's read into the same [`Manifest`] and
//! [`ModData`] as SMF 2's; what's its own is its options ([`Options3`]).
//!
//! Options have ids, unique in the mod, and values:
//!
//! - `boolean`, `number`, `color` and `string` options are set to a value,
//!   and `selection`s to one of their sub-options. Each has a default,
//!   which is also what it is while it can't be set: while its
//!   `conditions` aren't met, or it's in an `optionGroup` that isn't shown.
//! - `conditional`s are on while their condition holds, and aren't shown.
//! - `optionGroup`s hold other options, and are shown while their
//!   `displayCondition` holds.
//!
//! Which data is deployed follows from that: a boolean's while it's true; a
//! selection's sub-option's while it's the one picked; a conditional's
//! while it's on; a group's while it's shown; and the rest's (selections'
//! own included) while they can be set.
//!
//! Each option also has a value for content to substitute
//! (`#{option:id}`), which [`Resolved::values`] has: what it's set to; for
//! a selection, the picked sub-option's `value` (its id if it has none),
//! with each sub-option `true` or `false`; and for conditionals and groups,
//! whether they're on.

use std::collections::{BTreeMap, HashSet};

use serde::Deserialize;
use serde_json::{Map, Value};

use crate::condition3::Checker;
use crate::locr;
use crate::manifest::{Manifest, ModData, ModRef, Options, Text};

/// What each option is set to, by id: a boolean, number or string, and
/// for a selection, its sub-option's id.
pub type Settings = BTreeMap<String, Value>;

pub fn parse(text: &str) -> Result<Manifest, String> {
    let raw: Raw = json5::from_str(text).map_err(|e| e.to_string())?;
    let mut data = raw.data.0;
    data.requirements.extend(
        raw.conditions
            .required_mods
            .iter()
            .map(|r| ModRef::V3(r.clone())),
    );
    data.incompatibilities.extend(
        raw.conditions
            .incompatible_mods
            .iter()
            .map(|r| ModRef::V3(r.clone())),
    );
    let mut ids = HashSet::new();
    for id in all(&raw.options).flat_map(Opt::ids) {
        if !ids.insert(id) {
            return Err(format!("it has more than one option `{id}`"));
        }
    }
    Ok(Manifest {
        id: raw.id,
        name: raw.name,
        version: raw.version,
        data,
        options: Options::V3(Box::new(Options3 {
            conditions: raw.conditions,
            options: raw.options,
            presets: raw.presets,
        })),
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Raw {
    id: String,
    #[serde(default)]
    name: Option<Text>,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    conditions: Conditions,
    #[serde(default)]
    data: Data,
    #[serde(default)]
    options: Vec<Opt>,
    #[serde(default)]
    presets: Vec<Preset>,
}

#[derive(Debug, Default)]
pub struct Options3 {
    /// The mod's own: what games it's for, and what it needs.
    pub conditions: Conditions,
    pub options: Vec<Opt>,
    pub presets: Vec<Preset>,
}

/// What has to hold for a mod to be deployed, or an option to be set.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Conditions {
    /// `h1`, `h2`, `h3` or `fl`, or one for a platform like `h3-epic`.
    pub supported_games: Vec<String>,
    /// `Id@range`s.
    pub required_mods: Vec<String>,
    pub required_conditions: Vec<Explained>,
    pub incompatible_mods: Vec<String>,
    pub incompatible_conditions: Vec<Explained>,
}

#[derive(Debug, Deserialize)]
pub struct Explained {
    pub condition: String,
    pub explanation: Text,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preset {
    pub id: String,
    pub name: Text,
    /// What it sets, by option id.
    #[serde(default)]
    pub values: Map<String, Value>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Opt {
    Boolean(Boolean),
    Selection(Selection),
    Conditional(Conditional),
    Number(Number),
    Color(Color),
    String(Str),
    OptionGroup(Group),
    /// A kind from a newer SMF.
    #[serde(other)]
    Unknown,
}

/// What options the user sees have.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Shown {
    pub id: String,
    pub name: Text,
    #[serde(default)]
    pub description: Option<Text>,
    #[serde(default)]
    pub conditions: Conditions,
    #[serde(default)]
    pub data: Data,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Boolean {
    #[serde(flatten)]
    pub shown: Shown,
    pub default_value: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Selection {
    #[serde(flatten)]
    pub shown: Shown,
    /// A sub-option's id.
    pub default_value: String,
    pub options: Vec<SubOption>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubOption {
    pub id: String,
    pub name: Text,
    #[serde(default)]
    pub description: Option<Text>,
    #[serde(default)]
    pub image: Option<String>,
    /// What content gets for the selection while this is picked; its id
    /// if it has none.
    #[serde(default)]
    pub value: Option<Value>,
    /// What has to hold for it to be picked.
    #[serde(default)]
    pub conditions: Conditions,
    #[serde(default)]
    pub data: Data,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Conditional {
    pub id: String,
    pub condition: String,
    #[serde(default)]
    pub data: Data,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Number {
    #[serde(flatten)]
    pub shown: Shown,
    pub default_value: f64,
    #[serde(default)]
    pub validation: NumberValidation,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NumberValidation {
    pub minimum: Option<f64>,
    pub maximum: Option<f64>,
    pub integer: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Color {
    #[serde(flatten)]
    pub shown: Shown,
    pub default_value: String,
    #[serde(default)]
    pub alpha: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Str {
    #[serde(flatten)]
    pub shown: Shown,
    pub default_value: String,
    #[serde(default)]
    pub validation: StringValidation,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StringValidation {
    pub pattern: Option<String>,
    pub min_length: Option<usize>,
    pub max_length: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    pub id: String,
    pub name: Text,
    /// When it's shown; always, if it has none.
    #[serde(default)]
    pub display_condition: Option<String>,
    /// What to say while it isn't shown.
    #[serde(default)]
    pub hidden_description: Option<Text>,
    pub options: Vec<Opt>,
    #[serde(default)]
    pub presets: Vec<Preset>,
    #[serde(default)]
    pub data: Data,
}

/// SMF 3's data, read into SMF 2's shape.
#[derive(Debug, Default, Deserialize)]
#[serde(from = "RawData")]
pub struct Data(pub ModData);

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct RawData {
    content_folders: Vec<String>,
    blob_folders: Vec<String>,
    /// String names, each with its text by language.
    localisation: Map<String, Value>,
    localised_lines: Map<String, Value>,
    enums: Map<String, Value>,
    restore_resources: Vec<String>,
    deploy_before: Vec<String>,
    deploy_after: Vec<String>,
    peacock_plugins: Vec<String>,
    sdk_mods: BTreeMap<String, Vec<String>>,
    scripts: Vec<String>,
}

impl From<RawData> for Data {
    fn from(raw: RawData) -> Self {
        let refs = |refs: Vec<String>| refs.into_iter().map(ModRef::V3).collect();
        Data(ModData {
            content_folders: raw.content_folders,
            blobs_folders: raw.blob_folders,
            localisation: (!raw.localisation.is_empty()).then(|| by_language(&raw.localisation)),
            localised_lines: (!raw.localised_lines.is_empty())
                .then_some(Value::Object(raw.localised_lines)),
            peacock_plugins: raw.peacock_plugins,
            scripts: raw.scripts,
            enums: (!raw.enums.is_empty()).then_some(Value::Object(raw.enums)),
            restore_resources: raw.restore_resources,
            sdk_mods: raw.sdk_mods.get("h3").cloned().unwrap_or_default(),
            deploy_before: refs(raw.deploy_before),
            deploy_after: refs(raw.deploy_after),
            ..ModData::default()
        })
    }
}

/// SMF 3's `localisation` (each string's text by language) as SMF 2's
/// (each language's strings). A language given as null has the first
/// one's text, and languages the game hasn't are left out, as SMF 3 leaves
/// them out.
fn by_language(localisation: &Map<String, Value>) -> Value {
    let mut languages: Map<String, Value> = Map::new();
    for (key, texts) in localisation {
        let Value::Object(texts) = texts else {
            // Left for ModData::localisation to complain about.
            languages
                .entry("english")
                .or_insert_with(|| Value::Object(Map::new()))
                .as_object_mut()
                .expect("an object")
                .insert(key.clone(), texts.clone());
            continue;
        };
        let first = texts.values().find(|t| !t.is_null()).cloned();
        for (language, text) in texts {
            if locr::language(language).is_none() {
                continue;
            }
            let text = match text {
                Value::Null => match &first {
                    Some(first) => first.clone(),
                    None => continue,
                },
                text => text.clone(),
            };
            languages
                .entry(language.clone())
                .or_insert_with(|| Value::Object(Map::new()))
                .as_object_mut()
                .expect("an object")
                .insert(key.clone(), text);
        }
    }
    Value::Object(languages)
}

/// Every option in `options`, those in groups included, in order.
pub fn all(options: &[Opt]) -> Box<dyn Iterator<Item = &Opt> + '_> {
    Box::new(options.iter().flat_map(|o| {
        let inner: Box<dyn Iterator<Item = &Opt>> = match o {
            Opt::OptionGroup(g) => all(&g.options),
            _ => Box::new(std::iter::empty()),
        };
        std::iter::once(o).chain(inner)
    }))
}

impl Opt {
    pub fn id(&self) -> Option<&str> {
        Some(match self {
            Opt::Boolean(o) => &o.shown.id,
            Opt::Selection(o) => &o.shown.id,
            Opt::Conditional(o) => &o.id,
            Opt::Number(o) => &o.shown.id,
            Opt::Color(o) => &o.shown.id,
            Opt::String(o) => &o.shown.id,
            Opt::OptionGroup(o) => &o.id,
            Opt::Unknown => return None,
        })
    }

    /// Its id, and its sub-options'.
    fn ids(&self) -> Vec<&str> {
        let mut ids: Vec<&str> = self.id().into_iter().collect();
        if let Opt::Selection(s) = self {
            ids.extend(s.options.iter().map(|o| o.id.as_str()));
        }
        ids
    }

    /// What it has for the user to see, if it's one they set.
    pub fn shown(&self) -> Option<&Shown> {
        match self {
            Opt::Boolean(o) => Some(&o.shown),
            Opt::Selection(o) => Some(&o.shown),
            Opt::Number(o) => Some(&o.shown),
            Opt::Color(o) => Some(&o.shown),
            Opt::String(o) => Some(&o.shown),
            Opt::Conditional(_) | Opt::OptionGroup(_) | Opt::Unknown => None,
        }
    }

    /// What it is while nothing's set.
    pub fn default_setting(&self) -> Option<Value> {
        Some(match self {
            Opt::Boolean(o) => Value::Bool(o.default_value),
            Opt::Selection(o) => Value::String(o.default_value.clone()),
            Opt::Number(o) => number(o.default_value, o.validation.integer),
            Opt::Color(o) => Value::String(o.default_value.to_ascii_lowercase()),
            Opt::String(o) => Value::String(o.default_value.clone()),
            Opt::Conditional(_) | Opt::OptionGroup(_) | Opt::Unknown => return None,
        })
    }

    /// `value` as this option keeps it, or why it can't be set to it.
    pub fn accept(&self, value: &Value) -> Result<Value, String> {
        let wrong = |what: &str| Err(format!("{value} isn't {what}"));
        match (self, value) {
            (Opt::Boolean(_), Value::Bool(_)) => Ok(value.clone()),
            (Opt::Boolean(_), _) => wrong("true or false"),
            (Opt::Selection(s), Value::String(id)) if s.options.iter().any(|o| o.id == *id) => {
                Ok(value.clone())
            }
            (Opt::Selection(_), _) => wrong("one of its choices"),
            (Opt::Number(n), Value::Number(v)) => {
                let v = v.as_f64().unwrap_or(f64::NAN);
                let rules = &n.validation;
                if !v.is_finite() || (rules.integer && v.fract() != 0.0) {
                    return wrong(if rules.integer {
                        "a whole number"
                    } else {
                        "a number"
                    });
                }
                if rules.minimum.is_some_and(|min| v < min) {
                    return Err(format!(
                        "{v} is less than {}",
                        rules.minimum.unwrap_or_default()
                    ));
                }
                if rules.maximum.is_some_and(|max| v > max) {
                    return Err(format!(
                        "{v} is more than {}",
                        rules.maximum.unwrap_or_default()
                    ));
                }
                Ok(number(v, rules.integer))
            }
            (Opt::Number(_), _) => wrong("a number"),
            (Opt::Color(c), Value::String(text)) => {
                let digits = text.strip_prefix('#').unwrap_or("");
                let len_ok = digits.len() == 6 || (c.alpha && digits.len() == 8);
                if !len_ok || !digits.chars().all(|d| d.is_ascii_hexdigit()) {
                    return wrong(if c.alpha {
                        "a colour like #rrggbbaa"
                    } else {
                        "a colour like #rrggbb"
                    });
                }
                Ok(Value::String(text.to_ascii_lowercase()))
            }
            (Opt::Color(_), _) => wrong("a colour"),
            (Opt::String(s), Value::String(text)) => {
                let rules = &s.validation;
                let len = text.chars().count();
                if let Some(min) = rules.min_length.filter(|min| len < *min) {
                    return Err(format!("{value} is shorter than {min} characters"));
                }
                if let Some(max) = rules.max_length.filter(|max| len > *max) {
                    return Err(format!("{value} is longer than {max} characters"));
                }
                if let Some(pattern) = &rules.pattern {
                    let regex = regex::Regex::new(pattern)
                        .map_err(|e| format!("its pattern `{pattern}` isn't valid: {e}"))?;
                    if !regex.is_match(text) {
                        return Err(format!("{value} doesn't match `{pattern}`"));
                    }
                }
                Ok(value.clone())
            }
            (Opt::String(_), _) => wrong("text"),
            (Opt::Conditional(_) | Opt::OptionGroup(_) | Opt::Unknown, _) => {
                Err("it isn't set by the user".to_owned())
            }
        }
    }
}

/// `v` as JSON, as a whole number if it's meant to be one.
fn number(v: f64, integer: bool) -> Value {
    if integer && v.fract() == 0.0 && v.abs() < 9.0e15 {
        Value::from(v as i64)
    } else {
        serde_json::Number::from_f64(v).map_or(Value::Null, Value::Number)
    }
}

/// What a mod's options come to.
#[derive(Debug, Default)]
pub struct Resolved<'a> {
    /// The data to deploy, the manifest's first.
    pub data: Vec<&'a ModData>,
    /// Each option's value, by id, for content to substitute.
    pub values: Map<String, Value>,
    /// What each option's set to, by id; its default while it can't be
    /// set.
    pub settings: Settings,
    /// Why options (and sub-options) can't be set, by id.
    pub locked: BTreeMap<String, String>,
    /// The option groups that aren't shown.
    pub hidden: HashSet<String>,
    /// Problems with the mod's own conditions, which stop it being
    /// deployed.
    pub blockers: Vec<String>,
    /// Conditions that couldn't be worked out, and what was done instead.
    pub warnings: Vec<String>,
}

impl Options3 {
    pub fn has_choices(&self) -> bool {
        all(&self.options).any(|o| o.shown().is_some())
    }

    pub fn find(&self, id: &str) -> Option<&Opt> {
        all(&self.options).find(|o| o.id() == Some(id))
    }

    /// What each option's set to: as `saved` has it, or its default where
    /// that hasn't it or has something it can't be. Also returns what's
    /// wrong with what's saved.
    pub fn settings(&self, saved: Option<&Settings>) -> (Settings, Vec<String>) {
        let mut settings = Settings::new();
        let mut problems = Vec::new();
        for option in all(&self.options) {
            let (Some(id), Some(default)) = (option.id(), option.default_setting()) else {
                continue;
            };
            let value = match saved.and_then(|s| s.get(id)) {
                Some(value) => option.accept(value).unwrap_or_else(|e| {
                    problems.push(format!("`{id}`: {e}"));
                    default
                }),
                None => default,
            };
            settings.insert(id.to_owned(), value);
        }
        (settings, problems)
    }

    /// Options' settings as SMF 3 keeps them in its config, which is what
    /// other mods' conditions get from `mod_option`: selections as the
    /// picked sub-option's id, and numbers as floats. Conditionals and
    /// groups aren't kept, so they have none.
    pub fn stored_values(&self, settings: &Settings) -> Map<String, Value> {
        settings
            .iter()
            .map(|(id, value)| {
                let value = match value.as_f64() {
                    Some(n) if value.is_number() => {
                        serde_json::Number::from_f64(n).map_or(Value::Null, Value::Number)
                    }
                    _ => value.clone(),
                };
                (id.clone(), value)
            })
            .collect()
    }

    /// What the options come to, set to `settings`, deciding conditions
    /// with `checker`. Text for the user is in the first of `locales` it
    /// has.
    pub fn resolve<'a>(
        &'a self,
        manifest: &'a ModData,
        settings: &Settings,
        checker: &Checker<'_>,
        locales: &[String],
    ) -> Resolved<'a> {
        let mut resolved = Resolved {
            data: vec![manifest],
            ..Resolved::default()
        };
        if let Err(why) = unmet(&self.conditions, checker, locales, &mut resolved.warnings) {
            resolved.blockers.push(why);
        }
        let mut walk = Walk {
            settings,
            checker,
            locales,
            out: resolved,
        };
        walk.options(&self.options, true);
        walk.out
    }
}

fn add_value(values: &mut Map<String, Value>, option: &Opt, id: &str, setting: &Value) {
    match option {
        Opt::Selection(s) => {
            let picked = s
                .options
                .iter()
                .find(|o| setting.as_str() == Some(o.id.as_str()));
            let value = picked
                .map(|o| {
                    o.value
                        .clone()
                        .unwrap_or_else(|| Value::String(o.id.clone()))
                })
                .unwrap_or(Value::Null);
            values.insert(id.to_owned(), value);
            for o in &s.options {
                values.insert(
                    o.id.clone(),
                    Value::Bool(setting.as_str() == Some(o.id.as_str())),
                );
            }
        }
        _ => {
            values.insert(id.to_owned(), setting.clone());
        }
    }
}

/// Whether `conditions` hold, or why not.
fn unmet(
    conditions: &Conditions,
    checker: &Checker<'_>,
    locales: &[String],
    warnings: &mut Vec<String>,
) -> Result<(), String> {
    if !conditions.supported_games.is_empty() {
        let platform = checker.env.platform.name();
        let supported = conditions.supported_games.iter().any(|game| {
            let game = game.to_ascii_lowercase();
            game == "h3"
                || game
                    .strip_prefix("h3-")
                    .is_some_and(|p| platform.is_none_or(|platform| p == platform))
        });
        if !supported {
            return Err(tr!(
                "smf3-not-for-game",
                games = conditions.supported_games.join(", ")
            ));
        }
    }
    for reference in &conditions.required_mods {
        if !checker.mod_enabled(reference) {
            return Err(tr!("smf3-needs-mod", reference = reference.as_str()));
        }
    }
    for reference in &conditions.incompatible_mods {
        if checker.mod_enabled(reference) {
            return Err(tr!("smf3-incompatible-mod", reference = reference.as_str()));
        }
    }
    let explain = |e: &Explained| e.explanation.pick(locales);
    for required in &conditions.required_conditions {
        match checker.check(&required.condition) {
            Ok(true) => {}
            Ok(false) => return Err(explain(required)),
            Err(e) => {
                warnings.push(bad_condition(&required.condition, &e));
                return Err(explain(required));
            }
        }
    }
    for incompatible in &conditions.incompatible_conditions {
        match checker.check(&incompatible.condition) {
            Ok(false) => {}
            Ok(true) => return Err(explain(incompatible)),
            Err(e) => {
                warnings.push(bad_condition(&incompatible.condition, &e));
                return Err(explain(incompatible));
            }
        }
    }
    Ok(())
}

fn bad_condition(condition: &str, error: &str) -> String {
    tr!("smf3-bad-condition", condition = condition, error = error)
}

struct Walk<'a, 'c> {
    settings: &'c Settings,
    checker: &'c Checker<'c>,
    locales: &'c [String],
    out: Resolved<'a>,
}

impl<'a> Walk<'a, '_> {
    /// Works out `options`, which can be set if `enabled` (they're in no
    /// group, or a shown one).
    fn options(&mut self, options: &'a [Opt], enabled: bool) {
        for option in options {
            self.option(option, enabled);
        }
    }

    fn option(&mut self, option: &'a Opt, enabled: bool) {
        let Some(id) = option.id() else { return };
        match option {
            Opt::Conditional(c) => {
                let on = enabled
                    && self.checker.check(&c.condition).unwrap_or_else(|e| {
                        self.out.warnings.push(tr!(
                            "smf3-option-off",
                            id = id,
                            why = bad_condition(&c.condition, &e)
                        ));
                        false
                    });
                if on {
                    self.out.data.push(&c.data.0);
                }
                self.out.values.insert(id.to_owned(), Value::Bool(on));
            }
            Opt::OptionGroup(g) => {
                let shown = enabled
                    && match &g.display_condition {
                        None => true,
                        Some(condition) => self.checker.check(condition).unwrap_or_else(|e| {
                            self.out.warnings.push(bad_condition(condition, &e));
                            false
                        }),
                    };
                if shown {
                    self.out.data.push(&g.data.0);
                } else {
                    self.out.hidden.insert(id.to_owned());
                }
                self.out.values.insert(id.to_owned(), Value::Bool(shown));
                self.options(&g.options, shown);
            }
            Opt::Unknown => {}
            _ => {
                let shown = option.shown().expect("options with settings are shown");
                let mut warnings = Vec::new();
                let settable = if enabled {
                    unmet(&shown.conditions, self.checker, self.locales, &mut warnings)
                } else {
                    Err(String::new())
                };
                self.out.warnings.extend(warnings);
                let default = option
                    .default_setting()
                    .expect("options with settings have defaults");
                let mut setting = match &settable {
                    Ok(()) => self.settings.get(id).cloned().unwrap_or(default.clone()),
                    Err(_) => default.clone(),
                };
                if let Err(why) = settable
                    && !why.is_empty()
                {
                    self.out.locked.insert(id.to_owned(), why);
                }
                if let Opt::Selection(s) = option {
                    setting = self.selection(s, setting, &default);
                }
                let on = match option {
                    Opt::Boolean(_) => setting == Value::Bool(true),
                    _ => !self.out.locked.contains_key(id) && enabled,
                };
                if on {
                    self.out.data.push(&shown.data.0);
                }
                // A selection's picked sub-option's data comes after its own.
                if let Opt::Selection(s) = option
                    && let Some(sub) = s
                        .options
                        .iter()
                        .find(|o| setting.as_str() == Some(o.id.as_str()))
                {
                    self.out.data.push(&sub.data.0);
                }
                add_value(&mut self.out.values, option, id, &setting);
                self.out.settings.insert(id.to_owned(), setting);
            }
        }
    }

    /// Notes which of `s`'s sub-options can't be picked, and gives the one
    /// to use for `setting`: it, if it can be, or else the default.
    fn selection(&mut self, s: &Selection, setting: Value, default: &Value) -> Value {
        for sub in &s.options {
            let mut warnings = Vec::new();
            if let Err(why) = unmet(&sub.conditions, self.checker, self.locales, &mut warnings) {
                self.out.locked.insert(sub.id.clone(), why);
            }
            self.out.warnings.extend(warnings);
        }
        let usable = |v: &Value| {
            v.as_str()
                .is_some_and(|id| !self.out.locked.contains_key(id))
        };
        if usable(&setting) {
            setting
        } else {
            default.clone()
        }
    }
}
