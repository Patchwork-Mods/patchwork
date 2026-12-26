//! SMF 3 mods' options as a form (see [`crate::manifest3`] for what they
//! are).
//!
//! Booleans, numbers, colours and strings are fields, all in the one group
//! [`FIELDS`] so they're answered by option id wherever they're shown; the
//! mod's top-level ones are shown as "Options", and an option group's as a
//! section of its own, nested in the groups it's in. Presets are a preset
//! field at the top of the group they're in. Each selection is a group of
//! its own (by its id), to pick one sub-option from, so its sub-options
//! keep their pictures and descriptions, and those that can't be picked
//! say why. Conditionals are shown on or off, as SMF 2 mods' are.
//!
//! Options that can't be set now (their conditions aren't met) are left
//! out with a warning saying why, and so are groups that aren't shown.

use std::collections::BTreeMap;

use patchwork_core::Result;
use patchwork_core::deploy::InstalledMod;
use patchwork_core::options::{
    Answer, Field, FieldKind, Form, Group, GroupKind, Item, ItemState, ModContext, Page, Pick,
    Preset as FormPreset, Section, Value,
};
use patchwork_core::relpath::RelPath;
use serde::Serialize;

use crate::condition3::Checker;
use crate::env::{Env, ModState};
use crate::manifest::Manifest;
use crate::manifest3::{Opt, Options3, Preset, Resolved, Settings, Shown};
use crate::options::{Saved, from_json, invalid, to_json};
use crate::version::parse_version;

/// The group every field is in.
pub const FIELDS: &str = "";
/// The group conditionals are shown in. Option ids are lowercase, so no
/// selection has it.
pub const AUTOMATIC: &str = "Automatic";
/// The preset field's id, with `:<group id>` for a group's. Option ids
/// have no capitals, so no option has it.
const PRESET: &str = "Preset";

/// What's saved for an SMF 3 mod.
#[derive(Serialize)]
struct SavedV3 {
    values: BTreeMap<String, Value>,
}

/// The settings `saved`, with `answers` replacing what they answer. An
/// answer that can't be taken is an error if `strict`, or left out.
fn settings(
    options: &Options3,
    saved: Option<&Settings>,
    answers: &[Answer],
    strict: bool,
) -> std::result::Result<(Settings, Vec<String>), String> {
    let (mut settings, problems) = options.settings(saved);
    for answer in answers {
        if let Err(e) = apply(options, &mut settings, answer)
            && strict
        {
            return Err(e);
        }
    }
    Ok((settings, problems))
}

fn apply(
    options: &Options3,
    settings: &mut Settings,
    answer: &Answer,
) -> std::result::Result<(), String> {
    if answer.group == AUTOMATIC {
        return Ok(());
    }
    if answer.group == FIELDS {
        for (id, value) in &answer.values {
            if id.starts_with(PRESET) {
                continue;
            }
            let option = options
                .find(id)
                .filter(|o| o.shown().is_some() && !matches!(o, Opt::Selection(_)))
                .ok_or_else(|| tr!("smf3-no-option", id = id.as_str()))?;
            let value = option
                .accept(&to_json(value))
                .map_err(|e| tr!("smf3-bad-value", id = id.as_str(), error = e))?;
            settings.insert(id.clone(), value);
        }
        return Ok(());
    }
    let Some(selection @ Opt::Selection(s)) = options.find(&answer.group) else {
        return Err(tr!("smf-no-group", group = answer.group.as_str()));
    };
    let [picked] = answer.items.as_slice() else {
        let names: Vec<String> = s
            .options
            .iter()
            .map(|o| tr!("smf-quoted", name = o.id.as_str()))
            .collect();
        return Err(tr!(
            "smf-pick-one",
            options = patchwork_core::i18n::or_list(&names),
            group = answer.group.as_str()
        ));
    };
    let value = selection
        .accept(&serde_json::Value::String(picked.clone()))
        .map_err(|_| {
            tr!(
                "smf-no-option",
                group = answer.group.as_str(),
                option = picked.as_str()
            )
        })?;
    settings.insert(answer.group.clone(), value);
    Ok(())
}

fn saved(ctx: &ModContext<'_>) -> Result<Option<Settings>> {
    Ok(ctx
        .saved()
        .then(|| ctx.state::<Saved>())
        .transpose()?
        .map(|s| s.values()))
}

/// What the options come to with `settings`, among `env`'s mods.
pub fn resolve<'a>(
    manifest: &'a Manifest,
    options: &'a Options3,
    settings: &Settings,
    env: &Env,
    locales: &[String],
) -> Resolved<'a> {
    let own = ModState {
        version: manifest.version.as_deref().and_then(parse_version),
        values: options.stored_values(settings),
    };
    let checker = Checker::new(env, Some((&manifest.id, &own)));
    options.resolve(&manifest.data, settings, &checker, locales)
}

pub fn form(
    ctx: &ModContext<'_>,
    m: &InstalledMod,
    root: Option<&RelPath>,
    manifest: &Manifest,
    options: &Options3,
    answers: Option<&[Answer]>,
) -> Result<Form> {
    let saved = saved(ctx)?;
    let answers = answers.unwrap_or(&[]);
    let (settings, problems) = settings(options, saved.as_ref(), answers, false)
        .expect("answers that can't be taken are left out");
    let env = Env::of(ctx.mods(), ctx.files().map(|f| f.root()));
    let locales = ctx.locales();
    let resolved = resolve(manifest, options, &settings, &env, locales);

    let mut builder = Builder {
        locales,
        root,
        resolved: &resolved,
        defaulted: |group: &str| saved.is_none() && !answers.iter().any(|a| a.group == group),
        groups: Vec::new(),
        automatic: Vec::new(),
        warnings: Vec::new(),
    };
    builder.warnings.extend(
        problems
            .into_iter()
            .map(|p| tr!("smf3-saved-value-unusable", problem = p)),
    );
    builder.options(
        &options.options,
        &options.presets,
        &tr!("smf-options"),
        None,
        &[],
    );
    let Builder {
        mut groups,
        automatic,
        mut warnings,
        ..
    } = builder;
    if !automatic.is_empty() {
        groups.push(Group {
            id: AUTOMATIC.to_owned(),
            title: {
                let name = tr!("smf3-automatic");
                tr!("smf-automatic", name = name.as_str())
            },
            kind: GroupKind::Pick {
                pick: Pick::Any,
                items: automatic,
            },
            defaulted: false,
            within: Vec::new(),
            section: None,
        });
    }
    patchwork_core::options::match_presets(&mut groups);
    warnings.extend(resolved.warnings.iter().cloned());
    warnings.extend(
        resolved
            .blockers
            .iter()
            .map(|b| tr!("smf3-cant-deploy", why = b.as_str())),
    );

    // Every option's answer, shown or not, so what's set in a group that's
    // hidden for now is kept.
    let mut values = BTreeMap::new();
    let mut answers = Vec::new();
    for option in crate::manifest3::all(&options.options) {
        let (Some(id), Some(setting)) = (option.id(), settings.get(option.id().unwrap_or("")))
        else {
            continue;
        };
        match option {
            Opt::Selection(_) => answers.push(Answer::picks(
                id,
                setting.as_str().map(str::to_owned).into_iter().collect(),
            )),
            _ => {
                if let Some(value) = from_json(setting) {
                    values.insert(id.to_owned(), value);
                }
            }
        }
    }
    answers.insert(0, Answer::values(FIELDS, values));
    for group in &groups {
        if group.id == AUTOMATIC {
            let on = group.items().iter().filter(|i| i.picked);
            answers.push(Answer::picks(AUTOMATIC, on.map(|i| i.id.clone()).collect()));
        }
    }

    Ok(Form {
        title: manifest.title(locales).unwrap_or_else(|| m.name.clone()),
        pages: vec![Page {
            title: tr!("smf-options"),
            groups,
        }],
        summary: None,
        warnings,
        answers,
    })
}

pub fn save(
    ctx: &ModContext<'_>,
    m: &InstalledMod,
    options: &Options3,
    answers: &[Answer],
) -> Result<toml::Table> {
    let saved = saved(ctx)?;
    let (settings, _) =
        settings(options, saved.as_ref(), answers, true).map_err(|e| invalid(m, e))?;
    let values = settings
        .iter()
        .filter_map(|(id, v)| Some((id.clone(), from_json(v)?)))
        .collect();
    match toml::Value::try_from(SavedV3 { values }) {
        Ok(toml::Value::Table(table)) => Ok(table),
        _ => unreachable!("SavedV3 is a table"),
    }
}

struct Builder<'a, D> {
    locales: &'a [String],
    /// The folder the manifest's in, which its paths are from.
    root: Option<&'a RelPath>,
    resolved: &'a Resolved<'a>,
    /// Whether nothing's been set in a group.
    defaulted: D,
    groups: Vec<Group>,
    automatic: Vec<Item>,
    warnings: Vec<String>,
}

impl<D: Fn(&str) -> bool> Builder<'_, D> {
    fn image(&self, image: Option<&str>) -> Option<RelPath> {
        let image = image?.replace('\\', "/");
        let image = image.trim_start_matches("./");
        let path = match self.root {
            Some(root) => format!("{root}/{image}"),
            None => image.to_owned(),
        };
        RelPath::new(&path).ok()
    }

    /// Shows `options` (with `presets` for them) as a group titled `title`,
    /// with the sections `within`; `section` is the option group they're
    /// in, if they're in one.
    fn options(
        &mut self,
        options: &[Opt],
        presets: &[Preset],
        title: &str,
        section: Option<Section>,
        within: &[Section],
    ) {
        let inside: Vec<Section> = within.iter().cloned().chain(section.clone()).collect();
        let mut fields = Vec::new();
        let mut after: Vec<&Opt> = Vec::new();
        for option in options {
            let Some(id) = option.id() else { continue };
            if let Some(shown) = option.shown()
                && let Some(why) = self.resolved.locked.get(id)
            {
                self.warnings.push(tr!(
                    "smf3-option-locked",
                    name = shown.name.pick(self.locales),
                    why = why.as_str()
                ));
                continue;
            }
            match option {
                Opt::Conditional(c) => {
                    let on = self.resolved.values.get(id) == Some(&serde_json::Value::Bool(true));
                    self.automatic.push(Item {
                        id: id.to_owned(),
                        title: id.to_owned(),
                        description: Some(tr!(
                            "smf-option-condition",
                            condition = c.condition.as_str()
                        )),
                        image: None,
                        state: if on {
                            ItemState::Required
                        } else {
                            ItemState::NotUsable
                        },
                        picked: on,
                    });
                }
                Opt::Selection(_) | Opt::OptionGroup(_) => after.push(option),
                _ => fields.extend(self.field(option)),
            }
        }
        if !presets.is_empty() {
            let id = match &section {
                Some(s) => format!("{PRESET}:{}", s.id),
                None => PRESET.to_owned(),
            };
            let preset = self.presets(id, presets, options);
            fields.insert(0, preset);
        }
        if !fields.is_empty() {
            self.groups.push(Group {
                id: FIELDS.to_owned(),
                title: title.to_owned(),
                kind: GroupKind::Fields { fields },
                defaulted: (self.defaulted)(FIELDS),
                within: within.to_vec(),
                section: section.as_ref().map(|s| s.id.clone()),
            });
        }
        for option in after {
            match option {
                Opt::Selection(s) => {
                    let items = s.options.iter().map(|sub| {
                        let locked = self.resolved.locked.get(&sub.id);
                        let description = sub.description.as_ref().map(|d| d.pick(self.locales));
                        Item {
                            id: sub.id.clone(),
                            title: sub.name.pick(self.locales),
                            description: match (description, locked) {
                                (d, None) => d,
                                (None, Some(why)) => {
                                    Some(tr!("smf3-cant-pick", why = why.as_str()))
                                }
                                (Some(d), Some(why)) => Some(format!(
                                    "{d}\n\n{}",
                                    tr!("smf3-cant-pick", why = why.as_str())
                                )),
                            },
                            image: self.image(sub.image.as_deref()),
                            state: if locked.is_some() {
                                ItemState::NotUsable
                            } else if sub.id == s.default_value {
                                ItemState::Recommended
                            } else {
                                ItemState::Optional
                            },
                            picked: self
                                .resolved
                                .settings
                                .get(&s.shown.id)
                                .and_then(|v| v.as_str())
                                == Some(sub.id.as_str()),
                        }
                    });
                    let items = items.collect();
                    self.groups.push(Group {
                        id: s.shown.id.clone(),
                        title: s.shown.name.pick(self.locales),
                        kind: GroupKind::Pick {
                            pick: Pick::ExactlyOne,
                            items,
                        },
                        defaulted: (self.defaulted)(&s.shown.id),
                        within: inside.clone(),
                        section: None,
                    });
                }
                Opt::OptionGroup(g) => {
                    if self.resolved.hidden.contains(&g.id) {
                        if let Some(text) = &g.hidden_description {
                            self.warnings.push(format!(
                                "{}: {}",
                                g.name.pick(self.locales),
                                text.pick(self.locales)
                            ));
                        }
                        continue;
                    }
                    let name = g.name.pick(self.locales);
                    let section = Section::new(g.id.clone(), name.clone());
                    self.options(&g.options, &g.presets, &name, Some(section), &inside);
                }
                _ => unreachable!("only selections and groups are put after"),
            }
        }
    }

    fn field(&self, option: &Opt) -> Option<Field> {
        let shown: &Shown = option.shown()?;
        let id = &shown.id;
        let kind = match option {
            Opt::Boolean(_) => FieldKind::Toggle,
            Opt::Number(n) if n.validation.integer => FieldKind::Int {
                min: n.validation.minimum.map(|v| v.ceil() as i64),
                max: n.validation.maximum.map(|v| v.floor() as i64),
                step: None,
            },
            Opt::Number(n) => FieldKind::Float {
                min: n.validation.minimum,
                max: n.validation.maximum,
                step: None,
            },
            Opt::Color(c) => FieldKind::Color { alpha: c.alpha },
            Opt::String(_) => FieldKind::Text { multiline: false },
            _ => return None,
        };
        let value = |v: Option<serde_json::Value>| {
            let v = from_json(&v?)?;
            Some(match (&kind, v) {
                (FieldKind::Float { .. }, Value::Int(i)) => Value::Float(i as f64),
                (_, v) => v,
            })
        };
        let default = value(option.default_setting());
        Some(Field {
            id: id.clone(),
            title: shown.name.pick(self.locales),
            description: shown.description.as_ref().map(|d| d.pick(self.locales)),
            value: value(self.resolved.settings.get(id).cloned()).or_else(|| default.clone())?,
            default,
            kind,
        })
    }

    /// The field that picks one of `presets`, which set `options`.
    fn presets(&self, id: String, presets: &[Preset], options: &[Opt]) -> Field {
        let mut fields: Vec<&Opt> = crate::manifest3::all(options).collect();
        fields.retain(|o| o.shown().is_some());
        let presets = presets
            .iter()
            .map(|preset| {
                let mut values = BTreeMap::new();
                let mut picks = Vec::new();
                for (option_id, value) in &preset.values {
                    let Some(option) = fields.iter().find(|o| o.id() == Some(option_id)) else {
                        continue;
                    };
                    let Ok(value) = option.accept(value) else {
                        continue;
                    };
                    match option {
                        Opt::Selection(s) => {
                            let sub = s
                                .options
                                .iter()
                                .find(|o| value.as_str() == Some(o.id.as_str()));
                            if let Some(sub) = sub {
                                picks.push(format!(
                                    "{} → {}",
                                    s.shown.name.pick(self.locales),
                                    sub.name.pick(self.locales)
                                ));
                            }
                        }
                        Opt::Number(n) if !n.validation.integer => {
                            if let Some(v) = value.as_f64() {
                                values.insert(option_id.clone(), Value::Float(v));
                            }
                        }
                        _ => {
                            if let Some(v) = from_json(&value) {
                                values.insert(option_id.clone(), v);
                            }
                        }
                    }
                }
                FormPreset {
                    id: preset.id.clone(),
                    title: preset.name.pick(self.locales),
                    description: (!picks.is_empty())
                        .then(|| tr!("smf3-preset-picks", picks = picks.join(", "))),
                    values,
                }
            })
            .collect();
        Field {
            id,
            title: tr!("smf3-preset"),
            description: None,
            kind: FieldKind::Preset { presets },
            value: Value::Text(String::new()),
            default: None,
        }
    }
}
