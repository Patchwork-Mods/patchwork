//! Shader packs' settings, as Iris and OptiFine keep them: a pack's
//! settings are in `shaderpacks/<pack>.txt` beside it (`<pack>` being the
//! zip's or folder's name, `.zip` and all), as `NAME=value` lines for the
//! options that aren't at their defaults.
//!
//! What the options are comes from the pack itself (see [`Pack`]):
//!
//! - its shaders declare them. `#define NAME value // [a b c]` is one of
//!   several values, `#define NAME` a toggle that's on and `//#define NAME`
//!   one that's off (as long as the pack checks it with `#ifdef` or
//!   `defined`, or lists it in its menus, so include guards aren't taken
//!   for options), and `const int name = 2; // [1 2 4]` is one too. The
//!   first place an option's declared is what counts.
//! - `shaders/shaders.properties` lays them out on pages (`screen=`, and
//!   `screen.<page>=` for the pages `[page]` links to). As in game, options
//!   on no page aren't shown, unless a page has the rest (`*`) or there
//!   are no pages.
//! - `shaders/lang/en_US.lang` names them (`option.NAME=`), describes them
//!   (`option.NAME.comment=`), names their values (`value.NAME.<value>=`,
//!   `suffix.NAME=`) and their pages (`screen.<page>=`). Other languages'
//!   files beside it (`de_de.lang`, any case) say the same in them, and
//!   whatever the user's languages ([`ConfigContext::locales`]) have comes
//!   from them instead, one key at a time (see [`lang_files`]).
//! - `sliders=` in `shaders.properties` lists the options shown as
//!   sliders, which frontends are told of ([`FieldKind::Choice`]'s
//!   `slider`).
//! - `profile.<NAME>=` in `shaders.properties` is a preset of option
//!   values (`OPT:value`, `OPT=value`, `TOGGLE`, `!TOGGLE`, and
//!   `profile.<OTHER>` for another preset's), named by `profile.<NAME>=`
//!   in the lang file. They're a [`FieldKind::Preset`] where `<profile>`
//!   is on a page (or at the top of the first, if it's on none), which
//!   is the one whose values the options all have, as in game. Which
//!   programs a preset turns off (`!program.<name>`) isn't something
//!   patchwork can set, so it's left out.
//!
//! The settings are all in the one group, `""`, shown as a group for each
//! page, so they're saved by option name alone, wherever they're shown.
//! A page a link leads to is [`Group::within`] the pages leading there
//! (other than the main one), so frontends can nest them as the menus are.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{Cursor, Read};
use std::sync::{Arc, Mutex};

use patchwork_core::config::{Beside, ConfigContext, ConfigFormat, Contents};
use patchwork_core::options::{
    Answer, Choice, Field, FieldKind, Group, GroupKind, Preset, Section, Value,
};
use patchwork_core::{Error, Result};

/// Reads and writes shader packs' settings files, as the
/// `minecraft.shaderpack` config format.
///
/// Finding a pack's options means reading all its shaders, and core reads
/// a config file several times over (to list it, show it, and deploy it),
/// so it keeps the last it found for each pack until the pack changes.
#[derive(Default)]
pub struct ShaderPackConfig {
    /// Each pack's options, by where it's deployed, with its
    /// [`Beside::fingerprint`] and the languages they're named in.
    packs: Mutex<HashMap<String, Cached>>,
}

/// A pack's options, and what they were found for.
type Cached = ((u64, Vec<String>), Arc<Pack>);

impl ShaderPackConfig {
    fn pack(&self, beside: &Beside, locales: &[String]) -> Result<Arc<Pack>> {
        let key = beside.dest().to_string();
        let seen = (beside.fingerprint()?, locales.to_vec());
        let cached = self
            .packs
            .lock()
            .expect("never poisoned")
            .get(&key)
            .cloned();
        if let Some((_, pack)) = cached.filter(|(was, _)| *was == seen) {
            return Ok(pack);
        }
        let pack = Arc::new(Pack::read(beside, locales)?);
        self.packs
            .lock()
            .expect("never poisoned")
            .insert(key, (seen, pack.clone()));
        Ok(pack)
    }
}

impl ConfigFormat for ShaderPackConfig {
    fn new_file(&self) -> Option<Vec<u8>> {
        Some(Vec::new())
    }

    fn read(&self, ctx: &ConfigContext<'_>, file: &[u8]) -> Result<Contents> {
        let beside = ctx
            .beside()
            .ok_or_else(|| Error::invalid("it isn't beside a shader pack"))?;
        let pack = self.pack(beside, ctx.locales())?;
        Ok(pack.contents(&Settings::parse(file)))
    }

    fn write(&self, _ctx: &ConfigContext<'_>, file: &[u8], values: &[Answer]) -> Result<Vec<u8>> {
        let mut settings = Settings::parse(file);
        for (name, value) in values.iter().flat_map(|a| &a.values) {
            let text = match value {
                Value::Bool(b) => b.to_string(),
                Value::Int(n) => n.to_string(),
                Value::Float(n) => n.to_string(),
                Value::Text(t) => t.clone(),
            };
            settings.set(name, &text);
        }
        Ok(settings.to_bytes())
    }
}

/// What a page's list of options has where the presets go, and the id
/// of their field.
const PROFILE: &str = "<profile>";

/// What the files that declare options are called.
const SOURCES: &[&str] = &["fsh", "vsh", "gsh", "csh", "tcs", "tes", "glsl"];

/// A shader pack's options, and how it lays them out.
#[derive(Debug, Default)]
pub(crate) struct Pack {
    /// In the order they're declared in, by sorted file path.
    options: Vec<Opt>,
    /// Each page (by its `screen.` name, the main one's `""`), after the
    /// pages that lead to it (the main page aside), and the options on
    /// it, in the order they're shown, each option on the first page it's
    /// on.
    pages: Vec<(Vec<Section>, Vec<String>)>,
    /// The page (in `pages`) that the options on no other page go on, if
    /// the pack says (with `*`). Otherwise they aren't shown, unless the
    /// pack has no pages at all.
    rest: Option<usize>,
    /// The lang files' names and descriptions, each from the best of the
    /// user's languages that has it.
    lang: HashMap<String, String>,
    /// The options the pack shows as sliders (`sliders=`).
    sliders: BTreeSet<String>,
    /// Its presets (`profile.<NAME>=`), by name, with what they say, in
    /// the order the pack has them.
    profiles: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq)]
struct Opt {
    name: String,
    kind: OptKind,
    /// What its declaration's comment says, apart from its values.
    comment: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
enum OptKind {
    /// On or off, and which it is unless the user says.
    Toggle(bool),
    /// One of `values`, `default` unless the user says.
    Values {
        default: String,
        values: Vec<String>,
    },
}

impl Pack {
    /// The options of the pack `beside` (a zip, or a folder), named in
    /// `locales` (as [`ConfigContext::locales`] gives them).
    pub(crate) fn read(beside: &Beside, locales: &[String]) -> Result<Self> {
        let files = match beside.is_folder() {
            true => folder_files(beside)?,
            false => zip_files(&beside.read("")?)?,
        };
        Ok(Self::from_files(&files, locales))
    }

    /// The options in a pack's files, by their paths inside its
    /// `shaders/` folder, named in `locales`.
    fn from_files(files: &BTreeMap<String, Vec<u8>>, locales: &[String]) -> Self {
        let find = |path: &str| {
            files
                .iter()
                .find(|(p, _)| p.eq_ignore_ascii_case(path))
                .map(|(_, bytes)| text(bytes))
        };
        let props = find("shaders.properties")
            .map(|t| properties(&t))
            .unwrap_or_default();
        let mut lang: HashMap<String, String> = HashMap::new();
        for path in lang_files(files.keys().map(String::as_str), locales) {
            for (key, value) in properties(&text(&files[path])) {
                lang.entry(key).or_insert(value);
            }
        }
        // Toggles the menus or presets name are options even if nothing
        // checks them, like `const bool`s.
        let listed: BTreeSet<&str> = props
            .iter()
            .filter(|(k, _)| k == "screen" || k.starts_with("screen.") || k.starts_with("profile."))
            .flat_map(|(_, v)| v.split_whitespace())
            .map(|t| t.trim_start_matches('!'))
            .map(|t| {
                t.split_once(':')
                    .or(t.split_once('='))
                    .map_or(t, |(n, _)| n)
            })
            .collect();
        let mut declared = Vec::new();
        let mut checked = BTreeSet::new();
        for (path, bytes) in files {
            let ext = path.rsplit_once('.').map_or("", |(_, e)| e);
            if SOURCES.iter().any(|e| e.eq_ignore_ascii_case(ext)) {
                scan(&text(bytes), &mut declared, &mut checked);
            }
        }
        let mut options: Vec<Opt> = Vec::new();
        for (opt, needs_check) in declared {
            let wanted =
                !needs_check || checked.contains(&opt.name) || listed.contains(opt.name.as_str());
            if wanted && !options.iter().any(|o| o.name == opt.name) {
                options.push(opt);
            }
        }
        let sliders = props
            .iter()
            .filter(|(k, _)| k == "sliders")
            .flat_map(|(_, v)| v.split_whitespace())
            .map(str::to_owned)
            .collect();
        let profiles = props
            .iter()
            .filter_map(|(k, v)| {
                let name = k.strip_prefix("profile.").filter(|n| !n.contains('.'))?;
                Some((name.to_owned(), v.clone()))
            })
            .collect();
        let mut pack = Self {
            options,
            lang,
            sliders,
            profiles,
            ..Self::default()
        };
        pack.lay_out(&props);
        pack
    }

    /// Fills in `pages` from the menus `properties` describes.
    fn lay_out(&mut self, properties: &[(String, String)]) {
        let screens: HashMap<&str, &str> = properties
            .iter()
            .filter_map(|(k, v)| {
                let name = match k.as_str() {
                    "screen" => "",
                    k => k.strip_prefix("screen.").filter(|n| !n.contains('.'))?,
                };
                Some((name, v.as_str()))
            })
            .collect();
        let known: BTreeSet<&str> = self.options.iter().map(|o| o.name.as_str()).collect();
        let mut placed: BTreeSet<String> = BTreeSet::new();
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        // From the main page, each page followed by those it links to.
        let mut todo: Vec<(&str, Vec<Section>)> = vec![("", Vec::new())];
        while let Some((screen, path)) = todo.pop() {
            if !seen.insert(screen) {
                continue;
            }
            let Some(layout) = screens.get(screen) else {
                continue;
            };
            let mut on_page = Vec::new();
            let mut links = Vec::new();
            for token in layout.split_whitespace() {
                if token == "*" {
                    self.rest = Some(self.pages.len());
                } else if let Some(link) = token.strip_prefix('[').and_then(|t| t.strip_suffix(']'))
                {
                    // Packs often end a page's name with `>`, as a link.
                    let name = self
                        .label(&format!("screen.{link}"))
                        .map(|n| n.trim_end_matches(['>', ' ']).to_owned())
                        .filter(|n| !n.is_empty())
                        .unwrap_or_else(|| link.to_owned());
                    let mut path = path.clone();
                    path.push(Section::new(link, name));
                    links.push((link, path));
                } else if (known.contains(token) || token == PROFILE && !self.profiles.is_empty())
                    && placed.insert(token.to_owned())
                {
                    on_page.push(token.to_owned());
                }
            }
            let path = match path.is_empty() {
                true => vec![Section::new("", tr!("shaders-main"))],
                false => path,
            };
            self.pages.push((path, on_page));
            todo.extend(links.into_iter().rev());
        }
        let rest: Vec<String> = self
            .options
            .iter()
            .filter(|o| !placed.contains(&o.name))
            .map(|o| o.name.clone())
            .collect();
        // Options on no page aren't shown in game, and are often
        // something a pack sets for itself, like which world it's in.
        match self.rest {
            Some(page) => self.pages[page].1.extend(rest),
            None if screens.is_empty() => {
                let page = Section::new("", tr!("shaders-options"));
                self.pages.push((vec![page], rest));
            }
            None => {}
        }
        if !self.profiles.is_empty()
            && !placed.contains(PROFILE)
            && let Some((_, opts)) = self.pages.iter_mut().find(|(_, opts)| !opts.is_empty())
        {
            opts.insert(0, PROFILE.to_owned());
        }
        self.pages.retain(|(_, opts)| !opts.is_empty());
    }

    /// What the preset `name` sets, by option name, with the presets it
    /// includes (`profile.<OTHER>`) where it includes them and a later
    /// value for an option winning. Options and values the pack hasn't
    /// got are left out, as are the presets `seen` (being worked out
    /// already, which would go round in circles).
    fn profile_values(&self, name: &str, seen: &mut Vec<String>) -> BTreeMap<String, Value> {
        let mut values = BTreeMap::new();
        let Some((_, says)) = self.profiles.iter().find(|(n, _)| n == name) else {
            return values;
        };
        if seen.iter().any(|s| s == name) {
            return values;
        }
        seen.push(name.to_owned());
        for token in says.split_whitespace() {
            if let Some(other) = token.strip_prefix("profile.") {
                values.extend(self.profile_values(other, seen));
                continue;
            }
            let (name, value) = match token.split_once([':', '=']) {
                Some((name, value)) => (name, value),
                None => match token.strip_prefix('!') {
                    Some(name) => (name, "false"),
                    None => (token, "true"),
                },
            };
            let parsed = self
                .options
                .iter()
                .find(|o| o.name == name)
                .and_then(|o| o.parse(value));
            if let Some(value) = parsed {
                values.insert(name.to_owned(), value);
            }
        }
        seen.pop();
        values
    }

    /// The field that picks one of the pack's presets, each setting only
    /// options that are `shown`.
    fn presets(&self, shown: &BTreeSet<&str>) -> Field {
        let presets = self
            .profiles
            .iter()
            .map(|(name, _)| {
                let mut values = self.profile_values(name, &mut Vec::new());
                values.retain(|n, _| shown.contains(n.as_str()));
                Preset {
                    id: name.clone(),
                    title: self
                        .label(&format!("profile.{name}"))
                        .unwrap_or_else(|| name.clone()),
                    description: self.label(&format!("profile.{name}.comment")),
                    values,
                }
            })
            .filter(|p| !p.values.is_empty())
            .collect();
        Field {
            id: PROFILE.to_owned(),
            title: tr!("shaders-preset"),
            description: Some(tr!("shaders-preset-detail")),
            kind: FieldKind::Preset { presets },
            // core works out which matches
            value: Value::Text(String::new()),
            default: None,
        }
    }

    /// What the lang file says for `key`, without formatting codes.
    fn label(&self, key: &str) -> Option<String> {
        let text = plain(self.lang.get(key)?);
        (!text.is_empty()).then_some(text)
    }

    /// The pack's settings, set to what `settings` has.
    fn contents(&self, settings: &Settings) -> Contents {
        let mut contents = Contents::default();
        let by_name: HashMap<&str, &Opt> =
            self.options.iter().map(|o| (o.name.as_str(), o)).collect();
        for (name, value) in settings.values() {
            let Some(opt) = by_name.get(name) else {
                contents
                    .warnings
                    .push(tr!("shaders-unknown-option", name = name));
                continue;
            };
            if opt.parse(value).is_none() {
                contents
                    .warnings
                    .push(tr!("shaders-bad-value", name = name, value = value));
            }
        }
        let shown: BTreeSet<&str> = self
            .pages
            .iter()
            .flat_map(|(_, names)| names)
            .map(String::as_str)
            .collect();
        for (path, names) in &self.pages {
            let fields: Vec<Field> = names
                .iter()
                .filter_map(|n| match by_name.get(n.as_str()) {
                    Some(opt) => Some(self.field(opt, settings.get(&opt.name))),
                    None => (n == PROFILE).then(|| self.presets(&shown)).filter(
                        |f| !matches!(&f.kind, FieldKind::Preset { presets } if presets.is_empty()),
                    ),
                })
                .collect();
            let defaulted = fields
                .iter()
                .filter(|f| f.default.is_some())
                .all(|f| f.default.as_ref() == Some(&f.value));
            let (page, within) = path.split_last().expect("a page is in its path");
            contents.groups.push(Group {
                id: String::new(),
                title: page.title.clone(),
                kind: GroupKind::Fields { fields },
                defaulted,
                within: within.to_vec(),
                section: Some(page.id.clone()),
            });
        }
        patchwork_core::options::match_presets(&mut contents.groups);
        contents
    }

    fn field(&self, opt: &Opt, set: Option<&str>) -> Field {
        let default = opt.default();
        let value = set.and_then(|v| opt.parse(v)).unwrap_or(default.clone());
        let kind = match &opt.kind {
            OptKind::Toggle(_) => FieldKind::Toggle,
            OptKind::Values { values, .. } => {
                let prefix = self.label(&format!("prefix.{}", opt.name));
                let suffix = self.label(&format!("suffix.{}", opt.name));
                let choices = values
                    .iter()
                    .map(|v| Choice {
                        id: v.clone(),
                        title: match self.label(&format!("value.{}.{v}", opt.name)) {
                            Some(title) => title,
                            None => format!(
                                "{}{v}{}",
                                prefix.as_deref().unwrap_or(""),
                                suffix.as_deref().unwrap_or("")
                            ),
                        },
                    })
                    .collect();
                FieldKind::Choice {
                    choices,
                    slider: self.sliders.contains(&opt.name),
                }
            }
        };
        Field {
            id: opt.name.clone(),
            title: self
                .label(&format!("option.{}", opt.name))
                .unwrap_or_else(|| opt.name.clone()),
            description: self
                .label(&format!("option.{}.comment", opt.name))
                .or_else(|| opt.comment.clone()),
            kind,
            value,
            default: Some(default),
        }
    }
}

impl Opt {
    fn default(&self) -> Value {
        match &self.kind {
            OptKind::Toggle(on) => Value::Bool(*on),
            OptKind::Values { default, .. } => Value::Text(default.clone()),
        }
    }

    /// `text`, a value from a settings file, if it's one this option can
    /// have.
    fn parse(&self, text: &str) -> Option<Value> {
        match &self.kind {
            OptKind::Toggle(_) => match text {
                "true" => Some(Value::Bool(true)),
                "false" => Some(Value::Bool(false)),
                _ => None,
            },
            OptKind::Values { values, .. } => values
                .iter()
                .any(|v| v == text)
                .then(|| Value::Text(text.to_owned())),
        }
    }
}

/// Adds the options `source` declares to `declared`, each with whether it
/// only counts if something checks it (a toggle), and the names it
/// checks with `#ifdef`, `#ifndef` or `defined` to `checked`.
///
/// Toggles defined inside `#if` blocks are worked out from other
/// settings, not chosen, so they aren't options; include guards (`#ifndef
/// X` or `#if !defined X`, then `#define X`) don't count as blocks for
/// that, as packs keep their settings inside them.
fn scan(source: &str, declared: &mut Vec<(Opt, bool)>, checked: &mut BTreeSet<String>) {
    let mut in_comment = false;
    // Whether each `#if` block the line is in is an include guard.
    let mut blocks: Vec<bool> = Vec::new();
    // What the line before checks isn't defined, if that's all it checks.
    let mut guard: Option<&str> = None;
    for line in source.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let guarded = guard.take();
        if in_comment {
            match line.find("*/") {
                Some(_) => in_comment = false,
                None => continue,
            }
        }
        if line.starts_with("/*") && !line.contains("*/") {
            in_comment = true;
            continue;
        }
        if let Some(rest) = line.strip_prefix('#') {
            let rest = rest.trim_start();
            let directive = identifier(rest);
            let args = rest[directive.len()..].trim();
            match directive {
                "ifdef" | "ifndef" => {
                    let name = identifier(args);
                    checked.insert(name.to_owned());
                    blocks.push(false);
                    if directive == "ifndef" {
                        guard = Some(name);
                    }
                }
                "if" => {
                    blocks.push(false);
                    guard = not_defined(args);
                }
                "endif" => {
                    blocks.pop();
                }
                _ => {}
            }
            let mut after = rest;
            while let Some(at) = after.find("defined") {
                after = &after[at + "defined".len()..];
                let name = identifier(after.trim_start().trim_start_matches('(').trim_start());
                if !name.is_empty() {
                    checked.insert(name.to_owned());
                }
            }
        }
        let nested = blocks.iter().any(|guard| !guard);
        match define(line).or_else(|| constant(line)) {
            Some((opt, _)) if guarded == Some(opt.name.as_str()) => {
                if let Some(block) = blocks.last_mut() {
                    *block = true;
                }
            }
            Some((_, true)) if nested => {}
            Some(opt) => declared.push(opt),
            None => {}
        }
    }
}

/// The name `condition`, an `#if`'s, checks isn't defined, if that's all
/// it checks: `!defined X` or `!defined(X)`.
fn not_defined(condition: &str) -> Option<&str> {
    let rest = condition.strip_prefix('!')?.trim_start();
    let rest = rest.strip_prefix("defined")?.trim_start();
    let (rest, parens) = match rest.strip_prefix('(') {
        Some(rest) => (rest.trim_start(), true),
        None => (rest, false),
    };
    let name = identifier(rest);
    let left = rest[name.len()..].trim();
    let closed = match parens {
        true => left == ")",
        false => left.is_empty(),
    };
    (!name.is_empty() && closed).then_some(name)
}

/// The `[A-Za-z0-9_]` name `text` starts with.
fn identifier(text: &str) -> &str {
    let end = text
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(text.len());
    &text[..end]
}

/// The option `line` declares with `#define`, if it does, and whether it
/// only counts if something checks it.
fn define(line: &str) -> Option<(Opt, bool)> {
    let (commented, rest) = match line.strip_prefix("//") {
        Some(rest) => (true, rest.trim_start()),
        None => (false, line),
    };
    let rest = rest
        .strip_prefix('#')?
        .trim_start()
        .strip_prefix("define")?;
    if !rest.starts_with([' ', '\t']) {
        return None;
    }
    let rest = rest.trim_start();
    let name = identifier(rest);
    if name.is_empty() {
        return None;
    }
    let rest = rest[name.len()..].trim_start();
    if rest.is_empty() || rest.starts_with("//") {
        let comment = rest.strip_prefix("//").map(str::trim);
        return Some((
            Opt {
                name: name.to_owned(),
                kind: OptKind::Toggle(!commented),
                comment: comment.filter(|c| !c.is_empty()).map(str::to_owned),
            },
            true,
        ));
    }
    if commented {
        return None;
    }
    let (value, comment) = rest.split_once("//")?;
    let value = value.trim();
    if value.is_empty() || value.contains(char::is_whitespace) {
        return None;
    }
    Some((with_values(name, value, comment)?, false))
}

/// The option `line` declares with `const`, if it does, and whether it
/// only counts if something checks it.
fn constant(line: &str) -> Option<(Opt, bool)> {
    let rest = line.strip_prefix("const")?;
    if !rest.starts_with([' ', '\t']) {
        return None;
    }
    let rest = rest.trim_start();
    let ty = identifier(rest);
    if !matches!(ty, "int" | "float" | "bool") {
        return None;
    }
    let rest = rest[ty.len()..].trim_start();
    let name = identifier(rest);
    if name.is_empty() {
        return None;
    }
    let rest = rest[name.len()..].trim_start().strip_prefix('=')?;
    let (value, rest) = rest.split_once(';')?;
    let value = value.trim();
    let comment = rest.trim_start().strip_prefix("//");
    if ty == "bool" {
        let on = match value {
            "true" => true,
            "false" => false,
            _ => return None,
        };
        let opt = Opt {
            name: name.to_owned(),
            kind: OptKind::Toggle(on),
            comment: comment
                .map(str::trim)
                .filter(|c| !c.is_empty())
                .map(str::to_owned),
        };
        // `const bool`s are only options if the menus name them, as
        // nothing checks them with `#ifdef`.
        return Some((opt, true));
    }
    Some((with_values(name, value, comment?)?, false))
}

/// An option `name` of one of the values in `comment`'s brackets, if it
/// has them, `default` unless the user says.
fn with_values(name: &str, default: &str, comment: &str) -> Option<Opt> {
    let open = comment.find('[')?;
    let close = open + comment[open..].find(']')?;
    let mut values: Vec<String> = comment[open + 1..close]
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    if !values.iter().any(|v| v == default) {
        values.insert(0, default.to_owned());
    }
    let described = format!("{} {}", &comment[..open], &comment[close + 1..]);
    let described = described.trim();
    Some(Opt {
        name: name.to_owned(),
        kind: OptKind::Values {
            default: default.to_owned(),
            values,
        },
        comment: (!described.is_empty()).then(|| described.to_owned()),
    })
}

/// The files of the pack in `zip` that say what its options are, by
/// their paths inside its `shaders/` folder.
fn zip_files(zip: &[u8]) -> Result<BTreeMap<String, Vec<u8>>> {
    let bad =
        |e: zip::result::ZipError| Error::invalid(tr!("shaders-not-zip", error = e.to_string()));
    let mut zip = zip::ZipArchive::new(Cursor::new(zip)).map_err(bad)?;
    let names: Vec<String> = zip
        .file_names()
        .filter_map(|n| n.ok().map(|n| n.into_owned()))
        .collect();
    let prefix = shaders_folder(names.iter().map(String::as_str))?;
    let mut files = BTreeMap::new();
    for name in &names {
        let Some(inside) = wanted(name, &prefix) else {
            continue;
        };
        let mut file = zip.by_name(name).map_err(bad)?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).map_err(|e| {
            Error::invalid(tr!(
                "shaders-unreadable",
                name = name,
                error = e.to_string()
            ))
        })?;
        files.insert(inside, bytes);
    }
    Ok(files)
}

/// The files of the folder pack `beside` that say what its options are,
/// by their paths inside its `shaders/` folder.
fn folder_files(beside: &Beside) -> Result<BTreeMap<String, Vec<u8>>> {
    let prefix = shaders_folder(beside.files())?;
    let mut files = BTreeMap::new();
    for name in beside.files() {
        if let Some(inside) = wanted(name, &prefix) {
            files.insert(inside, beside.read(name)?);
        }
    }
    Ok(files)
}

/// The path of the `shaders/` folder that a pack with files at `paths`
/// keeps its shaders in, ending in `/`: at the top, or in one folder.
fn shaders_folder<'a>(paths: impl Iterator<Item = &'a str>) -> Result<String> {
    let mut found: Option<String> = None;
    for path in paths {
        let path = path.replace('\\', "/");
        let parts: Vec<&str> = path.split('/').collect();
        let at = parts
            .iter()
            .take(2)
            .position(|p| p.eq_ignore_ascii_case("shaders"));
        if let Some(at) = at.filter(|at| at + 1 < parts.len()) {
            let prefix = format!("{}/", parts[..=at].join("/"));
            if found.as_ref().is_none_or(|f| prefix.len() < f.len()) {
                found = Some(prefix);
            }
        }
    }
    found.ok_or_else(|| Error::invalid(tr!("shaders-no-folder")))
}

/// The path inside the `shaders/` folder at `prefix` of the pack's file
/// `path`, if it's one that says what the options are.
fn wanted(path: &str, prefix: &str) -> Option<String> {
    let path = path.replace('\\', "/");
    let head = path.get(..prefix.len())?;
    if !head.eq_ignore_ascii_case(prefix) {
        return None;
    }
    let inside = &path[prefix.len()..];
    let ext = inside.rsplit_once('.').map_or("", |(_, e)| e);
    let keep = SOURCES.iter().any(|e| e.eq_ignore_ascii_case(ext))
        || inside.eq_ignore_ascii_case("shaders.properties")
        || lang_code(inside).is_some();
    keep.then(|| inside.to_owned())
}

/// The language of the lang file at `path` inside the `shaders/` folder,
/// in lower case (`de_de`), if it is one.
fn lang_code(path: &str) -> Option<String> {
    let name = path.get(..5).filter(|p| p.eq_ignore_ascii_case("lang/"))?;
    let code = path[name.len()..].strip_suffix(".lang")?;
    (!code.is_empty() && !code.contains('/')).then(|| code.to_ascii_lowercase())
}

/// The lang files among `paths` to name options from, best first: one
/// for each of `locales` the pack has. Minecraft's languages are a
/// language and a region (`de_de`, `pt_br`), so a language on its own
/// (`de`) is that language's main region (`de_de`) if the pack has it, or
/// else its first.
fn lang_files<'a>(paths: impl Iterator<Item = &'a str>, locales: &[String]) -> Vec<&'a str> {
    let langs: Vec<(String, &str)> = paths
        .filter_map(|p| Some((lang_code(p)?, p)))
        .collect::<BTreeMap<_, _>>()
        .into_iter()
        .collect();
    let mut found: Vec<&str> = Vec::new();
    for locale in locales {
        let code = locale.replace('-', "_").to_ascii_lowercase();
        let path = match code.contains('_') {
            true => langs.iter().find(|(c, _)| *c == code),
            false => langs
                .iter()
                .find(|(c, _)| *c == format!("{code}_{code}"))
                .or_else(|| {
                    langs
                        .iter()
                        .find(|(c, _)| c.split_once('_').is_some_and(|(l, _)| l == code))
                }),
        };
        if let Some((_, path)) = path.filter(|(_, p)| !found.contains(p)) {
            found.push(path);
        }
    }
    found
}

/// `bytes` as text: UTF-8, or Latin-1 if it isn't.
fn text(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => bytes.iter().map(|&b| b as char).collect(),
    }
}

/// `text` without Minecraft's formatting codes (`§` and a letter).
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '§' {
            chars.next();
        } else {
            out.push(c);
        }
    }
    out.trim().to_owned()
}

/// The keys and values of a Java properties file, in order: `key=value`,
/// `key:value` or `key value` lines, with `#` or `!` comments, a `\` at
/// the end of a line going on to the next, and `\n` and `\uXXXX` escapes.
fn properties(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let mut line = line.trim_start().to_owned();
        if line.is_empty() || line.starts_with(['#', '!']) {
            continue;
        }
        // Packs often leave spaces after a `\`, which Iris goes along with.
        while ends_continued(line.trim_end()) {
            line.truncate(line.trim_end().len() - 1);
            match lines.next() {
                Some(next) => line.push_str(next.trim_start()),
                None => break,
            }
        }
        let split = line
            .char_indices()
            .find(|&(i, c)| matches!(c, '=' | ':' | ' ' | '\t') && !escaped(&line, i));
        let (key, value) = match split {
            Some((at, _)) => {
                let value = line[at..].trim_start();
                let value = value
                    .strip_prefix(['=', ':'])
                    .map_or(value, str::trim_start);
                (&line[..at], value)
            }
            None => (line.as_str(), ""),
        };
        out.push((unescape(key), unescape(value.trim_end())));
    }
    out
}

/// Whether `line` ends with a `\` that isn't itself escaped.
fn ends_continued(line: &str) -> bool {
    (line.len() - line.trim_end_matches('\\').len()) % 2 == 1
}

/// Whether the character at `at` in `line` follows an odd number of `\`s.
fn escaped(line: &str, at: usize) -> bool {
    let before = &line[..at];
    (before.len() - before.trim_end_matches('\\').len()) % 2 == 1
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('u') => {
                let hex: String = chars.clone().take(4).collect();
                match u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                    Some(c) if hex.len() == 4 => {
                        out.push(c);
                        chars.nth(3);
                    }
                    _ => out.push('u'),
                }
            }
            Some(c) => out.push(c),
            None => {}
        }
    }
    out
}

/// A pack's settings file, kept line by line so writing it changes only
/// the settings that change.
struct Settings {
    lines: Vec<String>,
    newline: &'static str,
}

impl Settings {
    fn parse(file: &[u8]) -> Self {
        let text = text(file);
        Self {
            newline: if text.contains("\r\n") { "\r\n" } else { "\n" },
            lines: text.lines().map(str::to_owned).collect(),
        }
    }

    /// The name and value of each setting line.
    fn values(&self) -> impl Iterator<Item = (&str, &str)> {
        self.lines.iter().filter_map(|l| setting(l))
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.values().find(|(n, _)| *n == name).map(|(_, v)| v)
    }

    /// Sets `name` to `value`, where it is if it's there, or at the end.
    fn set(&mut self, name: &str, value: &str) {
        let line = format!("{name}={value}");
        match self
            .lines
            .iter_mut()
            .find(|l| setting(l).is_some_and(|(n, _)| n == name))
        {
            Some(l) => *l = line,
            None => self.lines.push(line),
        }
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut out = String::new();
        for line in &self.lines {
            out.push_str(line);
            out.push_str(self.newline);
        }
        out.into_bytes()
    }
}

/// The name and value `line` of a settings file sets, if it sets one.
fn setting(line: &str) -> Option<(&str, &str)> {
    let line = line.trim();
    if line.is_empty() || line.starts_with(['#', '!']) {
        return None;
    }
    let (name, value) = line.split_once('=')?;
    Some((name.trim(), value.trim()))
}

#[cfg(test)]
mod tests;
