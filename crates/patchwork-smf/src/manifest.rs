//! Simple Mod Framework's `manifest.json`, parsed as JSON5 like SMF does.
//! Only what deploying needs is modelled; anything else is ignored.
//!
//! SMF 2's and SMF 3's manifests are both read into [`Manifest`], telling
//! them apart by `frameworkVersion`. What a mod contributes is the same
//! [`ModData`] for both; their options differ (see [`Options`]), SMF 3's
//! being in [`crate::manifest3`].

use std::collections::HashSet;

use serde::Deserialize;
use serde_json::{Map, Value};

use crate::condition;
use crate::env::Env;
use crate::manifest3::Options3;
use crate::options::Saved;

#[derive(Debug)]
pub struct Manifest {
    pub id: String,
    pub name: Option<Text>,
    /// Its version, as it gives it.
    pub version: Option<String>,
    pub data: ModData,
    pub options: Options,
}

/// A mod's options, which SMF 2 and SMF 3 lay out differently.
#[derive(Debug)]
pub enum Options {
    V2(Vec<ModOption>),
    V3(Box<Options3>),
}

/// SMF 2's manifest, as it's written.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ManifestV2 {
    id: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    version: Option<Value>,
    #[serde(default)]
    options: Vec<ModOption>,
    #[serde(flatten)]
    data: ModData,
}

/// Just enough of a manifest to know which SMF it's for.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Probe {
    #[serde(default)]
    framework_version: Option<Value>,
}

/// Text for the user, as SMF 3 has it: in English, or in any of SMF's
/// languages (named as [`crate::locr`] names them, `english` and so on).
/// SMF 2's is always the first.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum Text {
    Plain(String),
    /// A language given as null is the same as the first one given.
    Lines(Map<String, Value>),
}

impl Text {
    /// The text in the first of `locales` (language tags, best first) it
    /// has, or else in English, or else in the first language it's in.
    pub fn pick(&self, locales: &[String]) -> String {
        let lines = match self {
            Text::Plain(text) => return text.clone(),
            Text::Lines(lines) => lines,
        };
        let first = lines.values().find_map(Value::as_str).unwrap_or_default();
        let get = |language: &str| match lines.get(language)? {
            Value::String(text) => Some(text.as_str()),
            Value::Null => Some(first),
            _ => None,
        };
        locales
            .iter()
            .filter_map(|tag| smf_language(tag))
            .chain(["english"])
            .find_map(get)
            .unwrap_or(first)
            .to_owned()
    }
}

/// SMF's name for the language a language tag like `pt-BR` is.
fn smf_language(tag: &str) -> Option<&'static str> {
    let tag = tag.replace('_', "-").to_ascii_lowercase();
    let mut parts = tag.split('-');
    let language = parts.next()?;
    let rest: Vec<&str> = parts.collect();
    let has = |part: &str| rest.contains(&part);
    Some(match language {
        "en" => "english",
        "fr" => "french",
        "it" => "italian",
        "de" => "german",
        "es" if has("mx") || has("419") => "spanishMexico",
        "es" => "spanish",
        "pt" => "portugueseBrazil",
        "tr" => "turkish",
        "pl" => "polish",
        "ru" => "russian",
        "zh" if has("hant") || has("tw") || has("hk") || has("mo") => "chineseTraditional",
        "zh" => "chineseSimplified",
        "ja" => "japanese",
        "ko" => "korean",
        "uk" => "ukrainian",
        _ => return None,
    })
}

/// What a mod deploys, as [`Manifest::active`] works it out.
#[derive(Debug, Default)]
pub struct Active<'a> {
    pub data: Vec<&'a ModData>,
    /// Options that couldn't be decided, and what was done instead.
    pub warnings: Vec<String>,
    /// Why the mod can't be deployed (SMF 3's own conditions).
    pub blockers: Vec<String>,
    /// SMF 3 options' values, by id, for content to substitute (see
    /// [`crate::subst`]).
    pub values: Map<String, Value>,
}

/// What a mod contributes. Both the manifest itself and each of its options
/// can have these, and an enabled option's add to the manifest's.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ModData {
    pub content_folders: Vec<String>,
    pub blobs_folders: Vec<String>,
    pub localisation: Option<Value>,
    pub localisation_overrides: Option<Value>,
    pub localised_lines: Option<Value>,
    pub packagedefinition: Vec<PackageDefinitionEntry>,
    pub thumbs: Vec<String>,
    pub dependencies: Vec<Dependency>,
    pub requirements: Vec<ModRef>,
    pub incompatibilities: Vec<ModRef>,
    pub peacock_plugins: Vec<String>,
    pub scripts: Vec<String>,
    /// SMF 3's: custom enum variants, as the manifest gives them.
    #[serde(skip)]
    pub enums: Option<Value>,
    /// SMF 3's: deleted resources to bring back.
    #[serde(skip)]
    pub restore_resources: Vec<String>,
    /// SMF 3's: DLLs for the ZHMModSDK to load.
    #[serde(skip)]
    pub sdk_mods: Vec<String>,
    /// SMF 3's: mods to deploy before and after, for sorting.
    #[serde(skip)]
    pub deploy_before: Vec<ModRef>,
    #[serde(skip)]
    pub deploy_after: Vec<ModRef>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModOption {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: OptionKind,
    #[serde(default)]
    pub enabled_by_default: bool,
    /// The group a `select` option is one of.
    #[serde(default)]
    pub group: Option<String>,
    /// When a `conditional` option is on.
    #[serde(default)]
    pub condition: Option<String>,
    #[serde(default)]
    pub tooltip: Option<String>,
    /// A picture of it, relative to the manifest.
    #[serde(default)]
    pub image: Option<String>,
    #[serde(flatten)]
    pub data: ModData,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OptionKind {
    Checkbox,
    Select,
    Conditional,
    /// Kinds from newer SMF versions.
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum PackageDefinitionEntry {
    #[serde(rename_all = "camelCase")]
    Partition {
        name: String,
        parent: String,
        partition_type: String,
    },
    Entity {
        partition: String,
        path: String,
    },
}

/// A resource whose dependencies are copied into a chunk, so a mod can use
/// something from one part of the game in another.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum Dependency {
    Hash(String),
    #[serde(rename_all = "camelCase")]
    Full {
        #[serde(rename = "runtimeID")]
        runtime_id: String,
        #[serde(default)]
        to_chunk: usize,
        #[serde(default)]
        port_from_chunk1: bool,
    },
}

impl Dependency {
    pub fn runtime_id(&self) -> &str {
        match self {
            Dependency::Hash(id) | Dependency::Full { runtime_id: id, .. } => id,
        }
    }

    pub fn to_chunk(&self) -> usize {
        match self {
            Dependency::Hash(_) => 0,
            Dependency::Full { to_chunk, .. } => *to_chunk,
        }
    }

    /// Whether resources in chunk1 are copied too, not just those outside
    /// chunks 0 and 1.
    pub fn includes_chunk1(&self) -> bool {
        match self {
            Dependency::Hash(_) => false,
            Dependency::Full {
                port_from_chunk1, ..
            } => *port_from_chunk1,
        }
    }
}

/// Another mod, by manifest id, optionally with a semver range.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum ModRef {
    Id(String),
    WithVersion(String, String),
    /// SMF 3's `Id@range`, as it's written.
    #[serde(skip)]
    V3(String),
}

impl ModRef {
    pub fn id(&self) -> &str {
        match self {
            ModRef::Id(id) | ModRef::WithVersion(id, _) => id,
            ModRef::V3(reference) => crate::version::split_ref(reference).0,
        }
    }
}

impl Manifest {
    pub fn parse(text: &str) -> Result<Self, String> {
        let text = text.trim_start_matches('\u{feff}');
        let probe: Probe = json5::from_str(text).map_err(|e| e.to_string())?;
        let major = match &probe.framework_version {
            Some(Value::String(v)) => v.trim().split('.').next().and_then(|m| m.parse().ok()),
            Some(Value::Number(n)) => n.as_f64().map(|n| n as u64),
            _ => None,
        };
        match major {
            Some(3) => crate::manifest3::parse(text),
            Some(major) if major > 3 => Err(format!(
                "it's made for SMF {major}, which patchwork doesn't know"
            )),
            _ => {
                let v2: ManifestV2 = json5::from_str(text).map_err(|e| e.to_string())?;
                Ok(Manifest {
                    id: v2.id,
                    name: v2.name.map(Text::Plain),
                    version: match v2.version {
                        Some(Value::String(v)) => Some(v),
                        Some(Value::Number(n)) => Some(n.to_string()),
                        _ => None,
                    },
                    data: v2.data,
                    options: Options::V2(v2.options),
                })
            }
        }
    }

    /// Whether it's made for SMF 3.
    pub fn is_v3(&self) -> bool {
        matches!(self.options, Options::V3(_))
    }

    /// Its SMF 2 options; none if it's made for SMF 3.
    pub fn v2_options(&self) -> &[ModOption] {
        match &self.options {
            Options::V2(options) => options,
            Options::V3(_) => &[],
        }
    }

    /// Its name in the first of `locales` it has one in.
    pub fn title(&self, locales: &[String]) -> Option<String> {
        self.name.as_ref().map(|n| n.pick(locales))
    }

    /// What the mod deploys with what's `saved` for it, among `env`'s
    /// mods. Text for the user is in the first of `locales` it's in.
    pub fn active(&self, saved: Option<&Saved>, env: &Env, locales: &[String]) -> Active<'_> {
        match &self.options {
            Options::V2(_) => {
                let picked = saved.map(|s| s.options.as_slice());
                let (data, warnings) = self.active_v2(picked, &env.load_order);
                Active {
                    data,
                    warnings,
                    ..Active::default()
                }
            }
            Options::V3(options) => {
                let (settings, problems) = options.settings(saved.map(Saved::values).as_ref());
                let resolved = crate::options3::resolve(self, options, &settings, env, locales);
                let mut warnings: Vec<String> = problems
                    .into_iter()
                    .map(|p| tr!("smf3-saved-value-unusable", problem = p))
                    .collect();
                warnings.extend(resolved.warnings);
                Active {
                    data: resolved.data,
                    warnings,
                    blockers: resolved.blockers,
                    values: resolved.values,
                }
            }
        }
    }

    /// SMF 2's: the manifest's data and that of the options in effect: the
    /// checkboxes and selects `picked` (as [`ModOption::key`]s), or those
    /// enabled by default if nothing's been picked, and the conditionals
    /// whose condition holds for mods `load_order`. Returns warnings for
    /// options that couldn't be decided.
    pub fn active_v2(
        &self,
        picked: Option<&[String]>,
        load_order: &HashSet<String>,
    ) -> (Vec<&ModData>, Vec<String>) {
        let mut data = vec![&self.data];
        let mut warnings = Vec::new();
        for option in self.v2_options() {
            match option.on(picked, load_order) {
                Ok(true) => data.push(&option.data),
                Ok(false) => {}
                Err(e) => warnings.push(tr!(
                    "smf-option-off",
                    name = option.name.as_str(),
                    why = e.to_string()
                )),
            }
        }
        (data, warnings)
    }

    /// Whether any options are for the user to pick.
    pub fn has_choices(&self) -> bool {
        match &self.options {
            Options::V2(options) => options.iter().any(ModOption::pickable),
            Options::V3(options) => options.has_choices(),
        }
    }
}

impl ModOption {
    /// What SMF saves to say the option's picked: its name, or for a
    /// select, `group:name`.
    pub fn key(&self) -> String {
        match self.kind {
            OptionKind::Select => format!(
                "{}:{}",
                self.group.as_deref().unwrap_or_default(),
                self.name
            ),
            _ => self.name.clone(),
        }
    }

    /// Whether it's for the user to pick.
    pub fn pickable(&self) -> bool {
        matches!(self.kind, OptionKind::Checkbox | OptionKind::Select)
    }

    /// Whether it's on, as [`Manifest::active`] says.
    pub fn on(
        &self,
        picked: Option<&[String]>,
        load_order: &HashSet<String>,
    ) -> Result<bool, String> {
        match self.kind {
            OptionKind::Checkbox | OptionKind::Select => Ok(match picked {
                Some(picked) => picked.contains(&self.key()),
                None => self.enabled_by_default,
            }),
            OptionKind::Conditional => {
                let condition = self
                    .condition
                    .as_deref()
                    .ok_or_else(|| "it has no condition".to_owned())?;
                condition::evaluate(condition, load_order)
                    .map_err(|e| format!("its condition `{condition}` can't be worked out: {e}"))
            }
            OptionKind::Unknown => Err("it's of a kind patchwork doesn't know".to_owned()),
        }
    }
}

impl ModData {
    /// Features this data uses that patchwork can't deploy yet.
    pub fn unsupported(&self) -> Vec<&'static str> {
        let mut found = Vec::new();
        if !self.scripts.is_empty() {
            found.push("scripts");
        }
        if self
            .enums
            .as_ref()
            .is_some_and(|e| e.as_object().is_none_or(|e| !e.is_empty()))
        {
            found.push("enums");
        }
        if !self.sdk_mods.is_empty() {
            found.push("sdkMods");
        }
        found
    }
}

/// A new string from a mod's `localisation`, named `key`, for `language`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalisedString {
    pub language: String,
    pub key: String,
    pub text: String,
}

/// A value that should be an object, with null as an empty one.
fn object(
    value: &Value,
    feature: &str,
    what: &str,
) -> Result<serde_json::Map<String, Value>, String> {
    match value {
        Value::Object(o) => Ok(o.clone()),
        Value::Null => Ok(Default::default()),
        _ => Err(format!("`{feature}`: {what} isn't an object")),
    }
}

/// A string a mod's `localisationOverrides` changes: in the LOCR `locr`
/// (a runtime ID or path), for `language`, the string named `key`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalisationOverride {
    pub locr: String,
    pub language: String,
    pub key: String,
    pub text: String,
}

impl ModData {
    /// The strings `localisation` adds, in order. It's an object of
    /// languages, each an object of strings.
    pub fn localisation(&self) -> Result<Vec<LocalisedString>, String> {
        const FEATURE: &str = "localisation";
        let mut found = Vec::new();
        let Some(localisation) = &self.localisation else {
            return Ok(found);
        };
        for (language, strings) in object(localisation, FEATURE, "it")? {
            for (key, text) in object(&strings, FEATURE, &format!("`{language}`"))? {
                let Value::String(text) = text else {
                    return Err(format!("`{FEATURE}`: `{language}`.`{key}` isn't a string"));
                };
                found.push(LocalisedString {
                    language: language.clone(),
                    key,
                    text,
                });
            }
        }
        Ok(found)
    }

    /// `localisedLines`: runtime IDs (or paths), and the name of the string
    /// each is a line for.
    pub fn localised_lines(&self) -> Result<Vec<(String, String)>, String> {
        const FEATURE: &str = "localisedLines";
        let mut found = Vec::new();
        let Some(lines) = &self.localised_lines else {
            return Ok(found);
        };
        for (line, name) in object(lines, FEATURE, "it")? {
            let Value::String(name) = name else {
                return Err(format!("`{FEATURE}`: `{line}` isn't a string"));
            };
            found.push((line, name));
        }
        Ok(found)
    }

    /// The strings `localisationOverrides` changes, in order. It's an object
    /// of LOCRs, each an object of languages, each an object of strings.
    pub fn localisation_overrides(&self) -> Result<Vec<LocalisationOverride>, String> {
        let mut found = Vec::new();
        let Some(overrides) = &self.localisation_overrides else {
            return Ok(found);
        };
        const FEATURE: &str = "localisationOverrides";
        for (locr, languages) in object(overrides, FEATURE, "it")? {
            for (language, strings) in object(&languages, FEATURE, &format!("`{locr}`"))? {
                for (key, text) in object(&strings, FEATURE, &format!("`{locr}`.`{language}`"))? {
                    let Value::String(text) = text else {
                        return Err(format!(
                            "`localisationOverrides`: `{locr}`.`{language}`.`{key}` isn't a string"
                        ));
                    };
                    found.push(LocalisationOverride {
                        locr: locr.clone(),
                        language: language.clone(),
                        key,
                        text,
                    });
                }
            }
        }
        Ok(found)
    }
}
