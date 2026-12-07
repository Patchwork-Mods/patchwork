//! Config files as forms: settings that mods (or the game) read from a
//! file, which the user changes from patchwork rather than by editing the
//! file.
//!
//! Which files are config, and how to read them, is data: a game
//! definition's or ruleset's `[[config]]` (see [`ConfigDef`]) names a
//! [`ConfigFormat`] for the files it matches. Formats are hooks that turn a
//! file's bytes into [`Group`]s of [`Field`](crate::options::Field)s and
//! write changed values back into the bytes; they never touch the
//! filesystem.
//!
//! A profile keeps only the settings the user changed, for each file (see
//! [`Profile::config`](crate::profile::Profile::config)), not copies of the
//! files. Deploying applies them over whatever the file is: the copy a mod
//! ships, or the one the game made in its own folder. The result is written
//! into patchwork's own folder and deployed as a copy the game is expected
//! to rewrite. Before deploying again (or undeploying), whatever the game
//! changed in those copies is read back into the deployed profile, so
//! settings changed in game aren't lost.
//!
//! Some config files belong to something a mod deploys and sit beside it,
//! like a Minecraft shader pack's `shaderpacks/<pack>.txt` (see
//! [`ConfigDef::beside`]). There's one for each such file or folder that's
//! deployed, whether or not the game has made it yet, and its format gets
//! to read what it's beside ([`ConfigContext::beside`]), which is where
//! such files' settings are described.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use serde::{Deserialize, Serialize};

use crate::deploy::{Dest, RootId};
use crate::error::IoContext;
use crate::game::FilePattern;
use crate::options::{Answer, Group, Value};
use crate::relpath::RelPath;
use crate::{Error, Result, tr};

/// Reads and writes one kind of config file, registered with
/// [`Registrar::config_format`](crate::ext::Registrar::config_format) as
/// `<extension>.<name>`, which `[[config]]` data names it by.
pub trait ConfigFormat: Send + Sync {
    /// The settings in `file`, as groups of fields set to what the file
    /// has. Each group's id and each field's id within it are what
    /// [`ConfigFormat::write`] gets the values back by, and what profiles
    /// save them under, so they should stay the same as long as the
    /// setting does.
    fn read(&self, ctx: &ConfigContext<'_>, file: &[u8]) -> Result<Contents>;

    /// `file` with each of `values`' settings set, and everything else
    /// left as it is. A setting `file` hasn't got is added if the format
    /// can, or left out with an error otherwise. Values have been checked
    /// against the fields `read` gave them.
    fn write(&self, ctx: &ConfigContext<'_>, file: &[u8], values: &[Answer]) -> Result<Vec<u8>>;

    /// A file with no settings yet, which [`ConfigFormat::write`] can add
    /// settings to, for settings a game definition sets (`[config.set]`)
    /// in a file the game hasn't made yet. `None` if the format can't
    /// start one.
    fn new_file(&self) -> Option<Vec<u8>> {
        None
    }
}

/// What a [`ConfigFormat`] gets to work with.
pub struct ConfigContext<'a> {
    path: &'a Dest,
    config: &'a toml::Table,
    beside: Option<&'a Beside>,
    locales: Vec<String>,
}

impl<'a> ConfigContext<'a> {
    pub fn new(path: &'a Dest, config: &'a toml::Table) -> Self {
        Self {
            path,
            config,
            beside: None,
            locales: crate::i18n::locales(),
        }
    }

    /// The same, showing text in `locales` (as [`ConfigContext::locales`]
    /// gives them) instead of the user's languages.
    pub fn with_locales(mut self, locales: Vec<String>) -> Self {
        self.locales = locales;
        self
    }

    /// The languages to show the user the file's own text in (a shader
    /// pack's names for its options, say), best first, as language tags
    /// like `de-AT`, `de` and lastly `en-US`. They needn't be languages
    /// patchwork has text in (see [`crate::i18n::Chain::locales`]).
    pub fn locales(&self) -> &[String] {
        &self.locales
    }

    /// The same, for a file that sits beside `beside`.
    pub fn with_beside(mut self, beside: Option<&'a Beside>) -> Self {
        self.beside = beside;
        self
    }

    /// What the file sits beside, for a file whose `[[config]]` says it
    /// sits beside something (see [`ConfigDef::beside`]). `None` for other
    /// files.
    pub fn beside(&self) -> Option<&Beside> {
        self.beside
    }

    /// Where the file is deployed.
    pub fn path(&self) -> &Dest {
        self.path
    }

    /// The format's `[ext.<extension>.<name>]` table in the game
    /// definition, or an empty one.
    pub fn config(&self) -> &toml::Table {
        self.config
    }
}

/// A config file's settings, from [`ConfigFormat::read`].
#[derive(Debug, Clone, Default)]
pub struct Contents {
    /// What the file is for, if it says, like the name of the mod that
    /// made it. Frontends otherwise show the file's name.
    pub title: Option<String>,
    /// Each with [`GroupKind::Fields`](crate::options::GroupKind::Fields).
    pub groups: Vec<Group>,
    /// Whole sentences about what couldn't be read.
    pub warnings: Vec<String>,
}

impl Contents {
    /// The setting `id` in the group `group`. Groups can share an id, to
    /// show settings kept together in more than one place (like a
    /// shader pack's menus); it's in whichever has it.
    pub fn field(&self, group: &str, id: &str) -> Option<&crate::options::Field> {
        self.groups
            .iter()
            .filter(|g| g.id == group)
            .find_map(|g| g.fields().iter().find(|f| f.id == id))
    }

    /// Each setting's value in the file, by group and field id. Presets
    /// aren't settings, so they're left out.
    pub fn values(&self) -> Edits {
        let mut values = Edits::new();
        for group in &self.groups {
            for field in group.fields() {
                if matches!(field.kind, crate::options::FieldKind::Preset { .. }) {
                    continue;
                }
                values
                    .entry(group.id.clone())
                    .or_default()
                    .insert(field.id.clone(), field.value.clone());
            }
        }
        values
    }
}

/// Settings changed in one config file, by group id and then field id.
pub type Edits = BTreeMap<String, BTreeMap<String, Value>>;

/// `edits` as answers, a group at a time.
pub fn answers(edits: &Edits) -> Vec<Answer> {
    edits
        .iter()
        .map(|(group, values)| Answer::values(group.clone(), values.clone()))
        .collect()
}

/// Which files are config, and what reads them: a `[[config]]` table in a
/// game definition or ruleset.
///
/// ```toml
/// [[config]]
/// files = "BepInEx/config/**/*.cfg"   # or a list; matched ignoring case
/// format = "bepinex.cfg"              # <extension>.<name>
/// root = "game"                       # the default
/// ```
///
/// A definition for one file (a path with no wildcards) can also set some
/// of its settings, by group and then field id, as a profile's changes
/// would. Deploying applies them under the profile's own changes, adding
/// any the file hasn't got, and starts the file if the game hasn't made it
/// yet:
///
/// ```toml
/// [[config]]
/// files = "UserData/Beat Saber IPA.json"
/// format = "generic.json"
/// set."" = { YeetMods = false }        # JSON's top-level group is ""
/// ```
///
/// Config files that belong to something a mod deploys, and are named
/// after it, say what they sit beside, and `files` says what they're
/// called, with `{file}` for the name of the file or folder they're
/// beside. There's one for each file or folder deployed that matches
/// `beside` (in the same root), whether or not the game has made it yet,
/// so the format has to be able to start one ([`ConfigFormat::new_file`]):
///
/// ```toml
/// [[config]]
/// beside = "shaderpacks/*"            # each shader pack, a zip or a folder
/// files = "shaderpacks/{file}.txt"
/// format = "minecraft.shaderpack"
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "ConfigDefData")]
pub struct ConfigDef {
    #[serde(with = "one_or_many")]
    pub files: Vec<FilePattern>,
    pub format: String,
    #[serde(default = "RootId::game", skip_serializing_if = "RootId::is_game")]
    pub root: RootId,
    #[serde(default, skip_serializing_if = "Edits::is_empty")]
    pub set: Edits,
    /// The deployed files or folders that each have a config file of
    /// their own beside them, which `files` names with `{file}`. Empty for
    /// config files found as they are.
    #[serde(default, with = "one_or_many", skip_serializing_if = "Vec::is_empty")]
    pub beside: Vec<FilePattern>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigDefData {
    #[serde(with = "one_or_many")]
    files: Vec<FilePattern>,
    format: String,
    #[serde(default = "RootId::game")]
    root: RootId,
    #[serde(default)]
    set: Edits,
    #[serde(default, with = "one_or_many")]
    beside: Vec<FilePattern>,
}

/// What `files` patterns name what a config file is beside by.
const BESIDE_NAME: &str = "{file}";

impl TryFrom<ConfigDefData> for ConfigDef {
    type Error = String;

    fn try_from(d: ConfigDefData) -> std::result::Result<Self, String> {
        let def = ConfigDef {
            files: d.files,
            format: d.format,
            root: d.root,
            set: d.set,
            beside: d.beside,
        };
        if !def.beside.is_empty() {
            if let Some(f) = def.files.iter().find(|f| !f.as_str().contains(BESIDE_NAME)) {
                return Err(format!(
                    "`files` has to name a file beside each of `beside`'s with `{BESIDE_NAME}`, \
                     which `{}` doesn't",
                    f.as_str()
                ));
            }
            if !def.set.is_empty() {
                return Err("`set` can't be used with `beside`".to_owned());
            }
        }
        if !def.set.is_empty() && def.file().is_none() {
            return Err(format!(
                "`set` needs `files` to be one file with no wildcards, not {}",
                def.files
                    .iter()
                    .map(|f| format!("`{}`", f.as_str()))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        Ok(def)
    }
}

impl ConfigDef {
    /// The one file this is for, if it's a single path with no wildcards.
    pub fn file(&self) -> Option<Dest> {
        let [pattern] = &self.files[..] else {
            return None;
        };
        let path = pattern.as_str();
        if path.contains(['*', '?', '[', ']', '{', '}']) {
            return None;
        }
        Some(Dest::new(self.root.clone(), RelPath::new(path).ok()?))
    }

    /// The config file that sits beside the file or folder deployed to
    /// `beside`: the first of `files`, with `{file}` its name.
    pub fn file_beside(&self, beside: &Dest) -> Option<Dest> {
        let name = beside.path.file_name();
        let path = self.files.first()?.as_str().replace(BESIDE_NAME, name);
        Some(Dest::new(self.root.clone(), RelPath::new(&path).ok()?))
    }
}

/// Matches paths against several [`ConfigDef`]s; the first that matches a
/// path says what reads it.
pub struct ConfigDefs {
    defs: Vec<Matcher>,
}

struct Matcher {
    def: ConfigDef,
    files: GlobSet,
    /// What `def.beside` matches, if it has any.
    beside: Option<GlobSet>,
}

/// The patterns as one set, matched ignoring case, with `*` crossing no
/// folders.
fn glob_set<'a>(patterns: impl IntoIterator<Item = &'a str>) -> Result<GlobSet> {
    let mut set = GlobSetBuilder::new();
    for pattern in patterns {
        let glob = GlobBuilder::new(pattern)
            .case_insensitive(true)
            .literal_separator(true)
            .build()
            .map_err(|e| Error::invalid(format!("bad config pattern: {e}")))?;
        set.add(glob);
    }
    set.build()
        .map_err(|e| Error::invalid(format!("bad config patterns: {e}")))
}

impl ConfigDefs {
    pub fn new(defs: Vec<ConfigDef>) -> Result<Self> {
        let defs = defs
            .into_iter()
            .map(|def| {
                // a file beside something is matched by any name
                let files: Vec<String> = def
                    .files
                    .iter()
                    .map(|f| f.as_str().replace(BESIDE_NAME, "*"))
                    .collect();
                let files = glob_set(files.iter().map(String::as_str))?;
                let beside = match def.beside.is_empty() {
                    true => None,
                    false => Some(glob_set(def.beside.iter().map(FilePattern::as_str))?),
                };
                Ok(Matcher { def, files, beside })
            })
            .collect::<Result<_>>()?;
        Ok(Self { defs })
    }

    pub fn is_empty(&self) -> bool {
        self.defs.is_empty()
    }

    /// The settings the definitions set (`[config.set]`), by file.
    pub fn set(&self) -> FileEdits {
        let mut all = FileEdits::new();
        for Matcher { def, .. } in &self.defs {
            if let Some(file) = def.file().filter(|_| !def.set.is_empty()) {
                overlay(&mut all, &FileEdits::from([(file, def.set.clone())]));
            }
        }
        all
    }

    /// What says `dest` is config, if anything does.
    pub fn find(&self, dest: &Dest) -> Option<&ConfigDef> {
        self.defs
            .iter()
            .find(|m| m.def.root == dest.root && m.files.is_match(dest.path.as_str()))
            .map(|m| &m.def)
    }

    /// The folders to look in for config files, by root: each pattern's
    /// folders up to the first with a wildcard in it.
    pub fn folders(&self) -> Vec<(RootId, String)> {
        let mut folders: Vec<(RootId, String)> = Vec::new();
        // files beside something are found from what they're beside
        for Matcher { def, .. } in self.defs.iter().filter(|m| m.beside.is_none()) {
            for pattern in &def.files {
                let fixed: Vec<&str> = pattern
                    .as_str()
                    .split('/')
                    .take_while(|part| !part.contains(['*', '?', '[', '{']))
                    .collect();
                // The last part is the file's name, unless it's a wildcard.
                let dirs = if fixed.len() == pattern.as_str().split('/').count() {
                    &fixed[..fixed.len() - 1]
                } else {
                    &fixed[..]
                };
                let folder = (def.root.clone(), dirs.join("/"));
                // One folder inside another is walked along with it.
                let covered = folders.iter().any(|(root, f)| {
                    *root == folder.0
                        && (f.is_empty()
                            || folder.1 == *f
                            || folder.1.starts_with(&format!("{f}/")))
                });
                if !covered {
                    folders.retain(|(root, f)| {
                        !(*root == folder.0
                            && (folder.1.is_empty() || f.starts_with(&format!("{}/", folder.1))))
                    });
                    folders.push(folder);
                }
            }
        }
        folders
    }

    /// The config files beside what's deployed (see [`ConfigDef::beside`]),
    /// and what each is beside: the files or folders of `deployed` that a
    /// definition's `beside` matches. `deployed` is where each file is
    /// deployed to, where it's read from, and its mod's name, with later
    /// ones going over earlier ones. Config files themselves aren't
    /// counted, nor is anything inside a folder something sits beside.
    pub fn besides<'a>(
        &self,
        deployed: impl IntoIterator<Item = (&'a Dest, &'a Path, &'a str)>,
    ) -> BTreeMap<Dest, Beside> {
        let mut found: BTreeMap<Dest, Beside> = BTreeMap::new();
        for (dst, src, mod_name) in deployed {
            if self.find(dst).is_some() {
                continue;
            }
            let parts: Vec<&str> = dst.path.components().collect();
            let matched = self.defs.iter().find_map(|m| {
                let beside = m.beside.as_ref().filter(|_| m.def.root == dst.root)?;
                // the file itself, or the folder it's in that matches
                // nearest the root
                (1..=parts.len()).find_map(|n| {
                    let at = parts[..n].join("/");
                    beside
                        .is_match(&at)
                        .then(|| (&m.def, at, parts[n..].join("/")))
                })
            });
            let Some((def, at, inside)) = matched else {
                continue;
            };
            let Ok(at) = RelPath::new(&at) else {
                continue;
            };
            let at = Dest::new(dst.root.clone(), at);
            let Some(file) = def.file_beside(&at) else {
                continue;
            };
            let key = found
                .keys()
                .find(|k| same_dest(k, &file))
                .cloned()
                .unwrap_or(file);
            let beside = found.entry(key).or_insert_with(|| Beside {
                dest: at,
                mod_name: String::new(),
                files: BTreeMap::new(),
            });
            beside.mod_name = mod_name.to_owned();
            beside.files.insert(inside, src.to_owned());
        }
        found
    }
}

/// A file or folder that's deployed, as a config file beside it sees it
/// (see [`ConfigDef::beside`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Beside {
    dest: Dest,
    mod_name: String,
    /// Where each of its files is read from, by its path inside it: `""`
    /// for a file.
    files: BTreeMap<String, PathBuf>,
}

impl Beside {
    /// The file or folder deployed to `dest` by `mod_name`, whose files are
    /// read from `files`, by their paths inside it (`""` for a file).
    pub fn new(dest: Dest, mod_name: impl Into<String>, files: BTreeMap<String, PathBuf>) -> Self {
        Self {
            dest,
            mod_name: mod_name.into(),
            files,
        }
    }

    /// Where it's deployed.
    pub fn dest(&self) -> &Dest {
        &self.dest
    }

    /// The mod that deploys it.
    pub fn mod_name(&self) -> &str {
        &self.mod_name
    }

    /// Whether it's a folder, rather than a file.
    pub fn is_folder(&self) -> bool {
        !self.files.contains_key("")
    }

    /// The paths of its files inside it, or just `""` for a file.
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.files.keys().map(String::as_str)
    }

    /// A number that changes when any of its files does (their paths,
    /// sizes and modification times, hashed), for formats that keep what
    /// they've read from it. It's only the same within one run.
    pub fn fingerprint(&self) -> Result<u64> {
        use std::hash::{Hash, Hasher};
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        self.dest.hash(&mut hash);
        for (path, src) in &self.files {
            let meta = std::fs::metadata(src).at(src)?;
            (path, src, meta.len(), meta.modified().ok()).hash(&mut hash);
        }
        Ok(hash.finish())
    }

    /// What's in the file at `path` inside it (`""` for a file), matched
    /// ignoring case, since mods rarely agree on it.
    pub fn read(&self, path: &str) -> Result<Vec<u8>> {
        let src = self
            .files
            .get(path)
            .or_else(|| {
                self.files
                    .iter()
                    .find(|(p, _)| p.eq_ignore_ascii_case(path))
                    .map(|(_, src)| src)
            })
            .ok_or_else(|| Error::invalid(format!("{} has no file {path}", self.dest)))?;
        std::fs::read(src).at(src)
    }
}

/// What's beside the config file at `path`, from [`ConfigDefs::besides`],
/// matched ignoring case.
pub fn beside_of<'a>(besides: &'a BTreeMap<Dest, Beside>, path: &Dest) -> Option<&'a Beside> {
    besides
        .iter()
        .find(|(p, _)| same_dest(p, path))
        .map(|(_, b)| b)
}

/// `edits` checked against `contents`' fields: values are kept as the
/// fields keep them, and ones for settings it hasn't got or that don't
/// fit are left out, with what's wrong with each.
pub fn checked_edits(contents: &Contents, edits: &Edits) -> (Edits, Vec<String>) {
    let mut kept = Edits::new();
    let mut problems = Vec::new();
    for (group_id, values) in edits {
        for (id, value) in values {
            let field = contents.field(group_id, id);
            let Some(field) = field else {
                problems.push(tr!("config-no-setting", id = format!("{group_id}/{id}")));
                continue;
            };
            match field.check(value) {
                Ok(value) => {
                    kept.entry(group_id.clone())
                        .or_default()
                        .insert(id.clone(), value);
                }
                Err(e) => problems.push(e),
            }
        }
    }
    (kept, problems)
}

/// Like [`checked_edits`], but settings `contents` hasn't got are kept as
/// they are, for the format to add: for what a game definition sets,
/// which needn't be in the file yet.
pub fn checked_or_new(contents: &Contents, edits: &Edits) -> (Edits, Vec<String>) {
    let (present, absent): (Edits, Edits) = edits
        .iter()
        .map(|(group_id, values)| {
            let has = |id: &str| contents.field(group_id, id).is_some();
            let (here, new) = values
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .partition(|(id, _)| has(id));
            ((group_id.clone(), here), (group_id.clone(), new))
        })
        .unzip();
    let (mut kept, problems) = checked_edits(contents, &present);
    for (group_id, values) in absent {
        if !values.is_empty() {
            kept.entry(group_id).or_default().extend(values);
        }
    }
    (kept, problems)
}

/// The settings in `now` that aren't what they are in `before`. Settings
/// `before` hasn't got aren't counted: a mod that rewrites its config file
/// in a newer layout when the game starts adds settings nobody chose, and
/// deploying couldn't put them in the mod's own copy anyway.
pub fn changed(before: &Edits, now: &Edits) -> Edits {
    let mut changed = Edits::new();
    for (group, values) in now {
        for (id, value) in values {
            let Some(old) = before.get(group).and_then(|v| v.get(id)) else {
                continue;
            };
            if old != value {
                changed
                    .entry(group.clone())
                    .or_default()
                    .insert(id.clone(), value.clone());
            }
        }
    }
    changed
}

/// Settings changed in config files, by where each file is deployed.
pub type FileEdits = BTreeMap<Dest, Edits>;

/// Whether `a` and `b` are the same file: config files are matched
/// ignoring case, since mods rarely agree on it.
pub fn same_dest(a: &Dest, b: &Dest) -> bool {
    a.root == b.root && a.path.as_str().eq_ignore_ascii_case(b.path.as_str())
}

/// What `edits` changes in the file deployed to `path`, if anything.
pub fn edits_in<'a>(edits: &'a FileEdits, path: &Dest) -> Option<&'a Edits> {
    edits
        .iter()
        .find(|(p, _)| same_dest(p, path))
        .map(|(_, edits)| edits)
}

/// Puts `top`'s settings over `base`'s, setting by setting; a file both
/// have keeps `base`'s spelling.
pub fn overlay(base: &mut FileEdits, top: &FileEdits) {
    for (path, edits) in top {
        let key = base
            .keys()
            .find(|p| same_dest(p, path))
            .cloned()
            .unwrap_or_else(|| path.clone());
        let into = base.entry(key).or_default();
        for (group, values) in edits {
            into.entry(group.clone())
                .or_default()
                .extend(values.iter().map(|(k, v)| (k.clone(), v.clone())));
        }
    }
}

/// The settings in `all` that `base` hasn't got, or has otherwise.
pub fn beyond(all: &FileEdits, base: &FileEdits) -> FileEdits {
    let mut left = FileEdits::new();
    for (path, edits) in all {
        let under = edits_in(base, path);
        for (group, values) in edits {
            for (id, value) in values {
                if under.and_then(|e| e.get(group)?.get(id)) != Some(value) {
                    left.entry(path.clone())
                        .or_default()
                        .entry(group.clone())
                        .or_default()
                        .insert(id.clone(), value.clone());
                }
            }
        }
    }
    left
}

/// The settings in `all` that `cover` changes too, with `all`'s values
/// (`inside`), or that it doesn't (`!inside`).
pub fn covered(all: &FileEdits, cover: &FileEdits, inside: bool) -> FileEdits {
    let mut left = FileEdits::new();
    for (path, edits) in all {
        let over = edits_in(cover, path);
        for (group, values) in edits {
            for (id, value) in values {
                if over.is_some_and(|e| e.get(group).is_some_and(|v| v.contains_key(id))) == inside
                {
                    left.entry(path.clone())
                        .or_default()
                        .entry(group.clone())
                        .or_default()
                        .insert(id.clone(), value.clone());
                }
            }
        }
    }
    left
}

mod one_or_many {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    use crate::game::FilePattern;

    #[derive(Deserialize)]
    #[serde(untagged)]
    enum OneOrMany {
        One(FilePattern),
        Many(Vec<FilePattern>),
    }

    pub fn serialize<S: Serializer>(v: &[FilePattern], s: S) -> Result<S::Ok, S::Error> {
        match v {
            [one] => one.serialize(s),
            many => many.serialize(s),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<FilePattern>, D::Error> {
        Ok(match OneOrMany::deserialize(d)? {
            OneOrMany::One(one) => vec![one],
            OneOrMany::Many(many) => many,
        })
    }
}

#[cfg(test)]
mod tests;
