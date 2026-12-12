//! Showing patchwork in the user's language, with [Fluent].
//!
//! Text is kept in Fluent files (`.ftl`), one per part of patchwork and
//! language, built in as a [`Catalog`]: core's is [`CORE`], under
//! `crates/patchwork-core/locales/<language>/`. American English
//! ([`DEFAULT`]) has every message; other languages can have some, and
//! the rest fall back to English one message at a time.
//!
//! [`tr!`](crate::tr) formats one of core's messages in the language in
//! use: the user's pick if a frontend has called [`set`], or else English.
//! Only frontends call it, so tests and the CLI (which is only in English)
//! always get English.
//!
//! The user picks a language in `<config>/app.toml` (see [`saved`]), or
//! follows the system's. [`PSEUDO`] is a made-up language for finding text
//! that isn't translated yet: English with its letters accented, its vowels
//! doubled to make it longer, and each message in brackets, so that text
//! that's plain, cut short or put together from pieces stands out. The
//! GUI's `i18n.js` does the same to the window's own text.
//!
//! Placeables aren't wrapped in Unicode isolation marks, which would end up
//! in logs, paths and notifications; that's worth looking at again when
//! there's a right-to-left language.
//!
//! [Fluent]: https://projectfluent.org

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use fluent_bundle::FluentResource;
use fluent_bundle::concurrent::FluentBundle;
use fluent_langneg::{NegotiationStrategy, negotiate_languages};
use serde::{Deserialize, Serialize};
use unic_langid::LanguageIdentifier;

pub use fluent_bundle::{FluentArgs, FluentValue};

use crate::paths::Paths;
use crate::{Result, fsutil};

/// The language every message is written in first, and the last fallback.
pub const DEFAULT: &str = "en-US";

/// The made-up language for finding untranslated text (see the module
/// docs). It's English underneath.
pub const PSEUDO: &str = "en-XA";

/// One part of patchwork's Fluent files: `(language, file)` pairs, built
/// in with `include_str!`. A language can have several files.
pub type Catalog = &'static [(&'static str, &'static str)];

/// Core's own messages, which [`tr!`](crate::tr) formats.
pub static CORE: Catalog = &[(DEFAULT, include_str!("../locales/en-US/core.ftl"))];

/// Translations of the built-in registry's text, like what Minecraft's
/// kinds of mod are called (`registry/locales/<lang>/*.ftl`). English is
/// what the definitions themselves say, so it has no files: see
/// [`tr_or`].
pub static REGISTRY: Catalog = crate::builtin::LOCALES;

/// The languages `catalog` has files for, [`DEFAULT`] first.
pub fn languages(catalog: Catalog) -> Vec<&'static str> {
    let mut langs = vec![DEFAULT];
    for (lang, _) in catalog {
        if !langs.contains(lang) {
            langs.push(lang);
        }
    }
    langs
}

/// The languages to show text in, best first, ending with [`DEFAULT`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Chain {
    pub languages: Vec<String>,
    /// Whether it's [`PSEUDO`], whose text is English made strange.
    pub pseudo: bool,
    /// The languages the user asked for, best first, whether patchwork has
    /// text in them or not (see [`Chain::locales`]).
    #[serde(skip)]
    pub wanted: Vec<String>,
}

impl Default for Chain {
    fn default() -> Self {
        Self {
            languages: vec![DEFAULT.to_owned()],
            pseudo: false,
            wanted: Vec::new(),
        }
    }
}

impl Chain {
    /// The languages of `available` to use for `wanted` (a language tag
    /// like `de` or `pt-BR`), or for the system's languages if `None`.
    pub fn new(wanted: Option<&str>, available: &[&str]) -> Self {
        let requested = match wanted {
            Some(PSEUDO) => {
                return Self {
                    pseudo: true,
                    ..Self::default()
                };
            }
            Some(tag) => vec![tag.to_owned()],
            None => sys_locale::get_locales().collect(),
        };
        Self::negotiate(&requested, available)
    }

    /// The languages of `available` that best match `requested`, in order.
    fn negotiate(requested: &[String], available: &[&str]) -> Self {
        let requested: Vec<LanguageIdentifier> = requested
            .iter()
            // POSIX locales name the encoding (`de_DE.UTF-8`) and use `_`
            .filter_map(|tag| tag.split(['.', '@']).next()?.replace('_', "-").parse().ok())
            .collect();
        let available: Vec<LanguageIdentifier> = available
            .iter()
            .filter_map(|tag| tag.parse().ok())
            .collect();
        let default: LanguageIdentifier = DEFAULT.parse().expect("a valid tag");
        let languages = negotiate_languages(
            &requested,
            &available,
            Some(&default),
            NegotiationStrategy::Filtering,
        );
        Self {
            languages: languages.into_iter().map(ToString::to_string).collect(),
            pseudo: false,
            wanted: requested.iter().map(ToString::to_string).collect(),
        }
    }

    /// The languages to show the user text that isn't patchwork's own in
    /// (like a shader pack's names for its options), best first: each one
    /// the user asked for, followed by the language alone (`de-AT`, `de`;
    /// `zh-Hans-CN`, `zh-CN`, `zh`), then [`DEFAULT`]. Unlike [`Chain::languages`], these needn't be
    /// languages patchwork has text in. Just [`DEFAULT`] for [`PSEUDO`].
    pub fn locales(&self) -> Vec<String> {
        let mut locales: Vec<String> = Vec::new();
        let mut add = |tag: String| {
            if !locales.iter().any(|l| l.eq_ignore_ascii_case(&tag)) {
                locales.push(tag);
            }
        };
        if !self.pseudo {
            for tag in &self.wanted {
                add(tag.clone());
                if let Ok(id) = tag.parse::<LanguageIdentifier>() {
                    if let (Some(_), Some(region)) = (id.script, id.region) {
                        add(format!("{}-{region}", id.language));
                    }
                    add(id.language.to_string());
                }
            }
        }
        add(DEFAULT.to_owned());
        locales
    }
}

/// The language picked in `<config>/app.toml`: a language tag, or `None`
/// to follow the system.
pub fn saved(paths: &Paths) -> Result<Option<String>> {
    let file: Option<toml::Table> = fsutil::read_toml(&app_toml(paths))?;
    Ok(file
        .and_then(|mut f| f.remove("language"))
        .and_then(|v| v.as_str().map(str::to_owned))
        .filter(|tag| !tag.is_empty()))
}

/// Saves the language to use (`None` to follow the system) in
/// `<config>/app.toml`, keeping anything else that's there.
pub fn save(paths: &Paths, language: Option<&str>) -> Result<()> {
    let path = app_toml(paths);
    let mut file: toml::Table = fsutil::read_toml(&path)?.unwrap_or_default();
    match language {
        Some(tag) => file.insert("language".into(), tag.into()),
        None => file.remove("language"),
    };
    fsutil::write_toml(&path, &file)
}

/// `<config>/app.toml`, the preferences every frontend and the daemon
/// share.
pub(crate) fn app_toml(paths: &Paths) -> std::path::PathBuf {
    paths.config.join("app.toml")
}

/// Shows messages in `chain`'s languages from now on.
pub fn set(chain: &Chain) {
    let mut state = STATE.write().unwrap_or_else(|e| e.into_inner());
    state.chain = Some(chain.clone());
    state.localizers.clear();
}

/// Sets the language from what's saved in `paths`, or the system's, using
/// the languages `available` (those the frontend has text for). Something
/// wrong with what's saved is reported and the system's used.
pub fn use_saved(paths: &Paths, available: &[&str]) -> Chain {
    let wanted = saved(paths).unwrap_or_else(|e| {
        eprintln!("couldn't read the language to use: {e}");
        None
    });
    let chain = Chain::new(wanted.as_deref(), available);
    set(&chain);
    chain
}

/// The language in use, best first.
pub fn current() -> Chain {
    STATE
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .chain
        .clone()
        .unwrap_or_default()
}

/// The languages to show text that isn't patchwork's own in, best first
/// (see [`Chain::locales`]): just English unless a frontend has called
/// [`set`].
pub fn locales() -> Vec<String> {
    current().locales()
}

/// Core's message `id`, formatted with `args`. Use [`tr!`](crate::tr)
/// instead, which names the arguments.
pub fn tr(id: &str, args: Option<&FluentArgs>) -> String {
    tr_in(CORE, id, args)
}

/// Message `id` of `catalog`, formatted with `args`. Use
/// [`tr!`](crate::tr)'s `in` form instead, which names the arguments.
pub fn tr_in(catalog: Catalog, id: &str, args: Option<&FluentArgs>) -> String {
    localizer(catalog).format(id, args)
}

/// Message `id` of `catalog`, or `fallback` if none of the languages in
/// use have it: for text whose English is somewhere else, like a game
/// definition's (see [`REGISTRY`]).
pub fn tr_or(catalog: Catalog, id: &str, fallback: &str) -> String {
    localizer(catalog).format_or(id, fallback)
}

/// Formats one of core's messages (see [`crate::i18n`]) in the language in
/// use, with named arguments:
///
/// ```
/// # use patchwork_core::tr;
/// let text = tr!("some-message", count = 3, name = "Skyrim");
/// ```
///
/// Argument names are the message's variables (`$count`, `$name`). A
/// message there isn't comes out as its id.
///
/// A crate with Fluent files of its own (an extension, say) formats its
/// messages with `tr!(in CATALOG; "id", ...)`. Such a crate defines a
/// `tr!` of its own that does that, before its modules, so the tests that
/// look for the ids the code asks for know which file they're in:
///
/// ```
/// # use patchwork_core::i18n::{Catalog, DEFAULT};
/// static MESSAGES: Catalog = &[(DEFAULT, "hi = Hi, { $name }!")];
/// macro_rules! tr {
///     ($($t:tt)*) => { patchwork_core::tr!(in MESSAGES; $($t)*) };
/// }
/// assert_eq!(tr!("hi", name = "Ana"), "Hi, Ana!");
/// ```
#[macro_export]
macro_rules! tr {
    (in $catalog:expr; $id:expr) => {
        $crate::i18n::tr_in($catalog, $id, None)
    };
    (in $catalog:expr; $id:expr, $($name:ident = $value:expr),+ $(,)?) => {{
        let mut args = $crate::i18n::FluentArgs::new();
        $(args.set(stringify!($name), $value);)+
        $crate::i18n::tr_in($catalog, $id, Some(&args))
    }};
    ($id:expr) => {
        $crate::i18n::tr($id, None)
    };
    ($id:expr, $($name:ident = $value:expr),+ $(,)?) => {{
        let mut args = $crate::i18n::FluentArgs::new();
        $(args.set(stringify!($name), $value);)+
        $crate::i18n::tr($id, Some(&args))
    }};
}

/// A message kept as data rather than worded, for text that's saved
/// somewhere another computer reads it (a synced lockfile), so it's worded
/// in the language of whoever reads it: its id in a [`Catalog`] and its
/// arguments. Like an id given to [`tr!`](crate::tr), each needs a test
/// that it's in the catalog, since only ids written out in `tr!` are
/// checked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub id: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub args: BTreeMap<String, Arg>,
}

/// One of a [`Message`]'s arguments.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Arg {
    Number(i64),
    Text(String),
}

impl From<&str> for Arg {
    fn from(text: &str) -> Self {
        Arg::Text(text.to_owned())
    }
}

impl From<String> for Arg {
    fn from(text: String) -> Self {
        Arg::Text(text)
    }
}

impl From<usize> for Arg {
    fn from(n: usize) -> Self {
        Arg::Number(i64::try_from(n).unwrap_or(i64::MAX))
    }
}

impl Message {
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            args: BTreeMap::new(),
        }
    }

    /// With argument `name` (the message's `$name`) set to `value`.
    pub fn arg(mut self, name: &str, value: impl Into<Arg>) -> Self {
        self.args.insert(name.to_owned(), value.into());
        self
    }

    /// It worded in the language in use, from `catalog`.
    pub fn word(&self, catalog: Catalog) -> String {
        let mut args = FluentArgs::new();
        for (name, value) in &self.args {
            match value {
                Arg::Number(n) => args.set(name.as_str(), *n),
                Arg::Text(text) => args.set(name.as_str(), text.as_str()),
            }
        }
        tr_in(catalog, &self.id, Some(&args))
    }
}

/// `items` as a list in the language in use: "A, B and C".
pub fn and_list<S: AsRef<str>>(items: &[S]) -> String {
    list(items, "list-and")
}

/// `items` as a list of choices in the language in use: "A, B or C".
pub fn or_list<S: AsRef<str>>(items: &[S]) -> String {
    list(items, "list-or")
}

/// `items` as a list in the language in use, naming only the first
/// `named` and then saying how many more there are: "A, B, C and 2 more".
pub fn and_list_more<S: AsRef<str>>(items: &[S], named: usize) -> String {
    if items.len() <= named {
        return and_list(items);
    }
    let localizer = localizer(CORE);
    let separator = localizer.format_part("list-separator", None);
    let names: Vec<&str> = items[..named].iter().map(AsRef::as_ref).collect();
    let mut args = FluentArgs::new();
    args.set("names", names.join(&separator));
    args.set("count", items.len() - named);
    localizer.format_part("list-and-more", Some(&args))
}

/// `items` joined with `<kind>-pair` for two, or else `<kind>-end` for
/// the last two and `<kind>-middle` and `<kind>-start` before them, as
/// CLDR's list patterns are.
fn list<S: AsRef<str>>(items: &[S], kind: &str) -> String {
    let join = |part: &str, first: &str, rest: String| {
        let mut args = FluentArgs::new();
        args.set("first", first);
        args.set("rest", rest);
        // not bracketed in [`PSEUDO`], being part of another message
        localizer(CORE).format_part(&format!("{kind}-{part}"), Some(&args))
    };
    match items {
        [] => String::new(),
        [one] => one.as_ref().to_owned(),
        [a, b] => join("pair", a.as_ref(), b.as_ref().to_owned()),
        [start @ .., a, b] => {
            let mut text = join("end", a.as_ref(), b.as_ref().to_owned());
            for (i, item) in start.iter().enumerate().rev() {
                text = join(if i == 0 { "start" } else { "middle" }, item.as_ref(), text);
            }
            text
        }
    }
}

/// The language in use and each catalog's messages in it, made as
/// they're first asked for.
struct State {
    /// `None` for English.
    chain: Option<Chain>,
    localizers: Vec<(Catalog, Arc<Localizer>)>,
}

/// English, until a frontend picks a language.
static STATE: RwLock<State> = RwLock::new(State {
    chain: None,
    localizers: Vec::new(),
});

/// `catalog`'s messages in the language in use.
fn localizer(catalog: Catalog) -> Arc<Localizer> {
    let found = |state: &State| {
        state
            .localizers
            .iter()
            .find(|(c, _)| std::ptr::eq(*c, catalog))
            .map(|(_, l)| l.clone())
    };
    if let Some(l) = found(&STATE.read().unwrap_or_else(|e| e.into_inner())) {
        return l;
    }
    let mut state = STATE.write().unwrap_or_else(|e| e.into_inner());
    if let Some(l) = found(&state) {
        return l;
    }
    let chain = state.chain.clone().unwrap_or_default();
    let l = Arc::new(Localizer::new(catalog, &chain));
    state.localizers.push((catalog, l.clone()));
    l
}

/// A catalog's messages in a chain of languages.
pub struct Localizer {
    chain: Chain,
    /// One for each language in `chain`, in order.
    bundles: Vec<FluentBundle<FluentResource>>,
}

impl Localizer {
    pub fn new(catalog: Catalog, chain: &Chain) -> Self {
        let bundles = chain
            .languages
            .iter()
            .filter_map(|tag| {
                let lang: LanguageIdentifier = tag.parse().ok()?;
                let mut bundle = FluentBundle::new_concurrent(vec![lang]);
                bundle.set_use_isolating(false);
                if chain.pseudo {
                    bundle.set_transform(Some(pseudo));
                }
                // a name put mid-sentence, where the language wants it in
                // lower case, as the window's bundles have it
                let _ = bundle.add_function("LOWER", |args, _| match args.first() {
                    Some(FluentValue::String(s)) => FluentValue::from(s.to_lowercase()),
                    Some(other) => other.clone(),
                    None => FluentValue::None,
                });
                for (_, source) in catalog.iter().filter(|(l, _)| l == tag) {
                    // a file with mistakes still has the messages around them,
                    // and the tests catch the mistakes
                    let resource = FluentResource::try_new((*source).to_owned())
                        .unwrap_or_else(|(resource, _)| resource);
                    let _ = bundle.add_resource(resource);
                }
                Some(bundle)
            })
            .collect();
        Self {
            chain: chain.clone(),
            bundles,
        }
    }

    /// Message `id` from the first language that has it, or `id` if none
    /// does.
    pub fn format(&self, id: &str, args: Option<&FluentArgs>) -> String {
        match self.find(id, args) {
            Some(text) if self.chain.pseudo => format!("[{text}]"),
            Some(text) => text,
            None => id.to_owned(),
        }
    }

    /// Message `id` from the first language that has it, or `fallback`
    /// if none does (made strange too, in [`PSEUDO`]).
    pub fn format_or(&self, id: &str, fallback: &str) -> String {
        match self.find(id, None) {
            Some(text) if self.chain.pseudo => format!("[{text}]"),
            Some(text) => text,
            None if self.chain.pseudo => format!("[{}]", pseudo(fallback)),
            None => fallback.to_owned(),
        }
    }

    /// [`Localizer::format`], but without [`PSEUDO`]'s brackets, for a
    /// piece that goes inside another message.
    fn format_part(&self, id: &str, args: Option<&FluentArgs>) -> String {
        self.find(id, args).unwrap_or_else(|| id.to_owned())
    }

    /// Message `id` from the first language that has it.
    fn find(&self, id: &str, args: Option<&FluentArgs>) -> Option<String> {
        for bundle in &self.bundles {
            let Some(pattern) = bundle.get_message(id).and_then(|m| m.value()) else {
                continue;
            };
            let mut errors = Vec::new();
            return Some(
                bundle
                    .format_pattern(pattern, args, &mut errors)
                    .into_owned(),
            );
        }
        None
    }
}

/// [`PSEUDO`]'s text: `text` with its letters accented and its vowels
/// doubled. Keep in step with `pseudo()` in the GUI's `i18n.js`.
pub fn pseudo(text: &str) -> Cow<'_, str> {
    const PLAIN: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
    const ACCENTED: &str = "ȧƀƈḓḗƒɠħīĵķŀḿƞǿƥɋřşŧŭṽẇẋẏẑȦƁƇḒḖƑƓĦĪĴĶĿḾȠǾƤɊŘŞŦŬṼẆẊẎẐ";
    let mut out = String::with_capacity(text.len() * 2);
    for c in text.chars() {
        let accented = PLAIN
            .find(c)
            .and_then(|i| ACCENTED.chars().nth(i))
            .unwrap_or(c);
        out.push(accented);
        if "aeiouAEIOU".contains(c) {
            out.push(accented);
        }
    }
    Cow::Owned(out)
}

/// What's wrong with `catalog`'s files, for tests: Fluent that doesn't
/// parse, messages that appear twice in a language, and messages that
/// another language has but [`DEFAULT`] doesn't.
pub fn check(catalog: Catalog) -> Vec<String> {
    use fluent_syntax::ast::Entry;
    let mut problems = Vec::new();
    let mut ids: Vec<(&str, Vec<String>)> = Vec::new();
    for (lang, source) in catalog {
        let resource = match fluent_syntax::parser::parse(*source) {
            Ok(r) => r,
            Err((r, errors)) => {
                for e in errors {
                    let line = source[..e.pos.start.min(source.len())].lines().count();
                    problems.push(format!("{lang}, line {line}: {:?}", e.kind));
                }
                r
            }
        };
        let i = match ids.iter().position(|(l, _)| l == lang) {
            Some(i) => i,
            None => {
                ids.push((lang, Vec::new()));
                ids.len() - 1
            }
        };
        for entry in &resource.body {
            if let Entry::Message(m) = entry {
                let id = m.id.name.to_owned();
                if ids[i].1.contains(&id) {
                    problems.push(format!("{lang}: `{id}` is there twice"));
                }
                ids[i].1.push(id);
            }
        }
    }
    let english = ids
        .iter()
        .find(|(l, _)| *l == DEFAULT)
        .map(|(_, ids)| ids.clone())
        .unwrap_or_default();
    for (lang, lang_ids) in &ids {
        for id in lang_ids.iter().filter(|id| !english.contains(id)) {
            problems.push(format!("{lang}: `{id}` isn't in {DEFAULT}"));
        }
    }
    problems
}

/// The ids of the messages `catalog` has in [`DEFAULT`], for tests that
/// check that what the code asks for is there.
pub fn ids(catalog: Catalog) -> Vec<String> {
    use fluent_syntax::ast::Entry;
    catalog
        .iter()
        .filter(|(lang, _)| *lang == DEFAULT)
        .flat_map(|(_, source)| {
            let resource = fluent_syntax::parser::parse(*source).unwrap_or_else(|(r, _)| r);
            resource
                .body
                .into_iter()
                .filter_map(|e| match e {
                    Entry::Message(m) => Some(m.id.name.to_owned()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

/// The message ids `source` asks for with `call`, like `tr!(` or `t(`:
/// each string literal straight after it, outside `//` comments. For
/// tests.
pub fn used_ids<'a>(source: &'a str, call: &str) -> Vec<&'a str> {
    let mut ids = Vec::new();
    for (at, _) in source.match_indices(call) {
        // `t(` also ends `set(`, `at(` and so on
        let before = source[..at].chars().next_back();
        if before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.') {
            continue;
        }
        let line = &source[source[..at].rfind('\n').map_or(0, |i| i + 1)..at];
        if line.contains("//") {
            continue;
        }
        let rest = &source[at + call.len()..];
        if let Some(rest) = rest.strip_prefix('"')
            && let Some(end) = rest.find('"')
        {
            ids.push(&rest[..end]);
        }
    }
    ids
}

#[cfg(test)]
mod tests;
