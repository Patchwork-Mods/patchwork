use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::compat::GameVersions;
use crate::config::ConfigDef;
use crate::deploy::RootId;
use crate::i18n::{self, or_list};
use crate::relpath::RelPath;
use crate::{Error, tr};

pub const GAME_SCHEMA: u32 = 1;

/// A game definition: which sources a game's mods come from and how they're
/// deployed. These are plain data and are loaded at runtime from registries,
/// so supporting a new game doesn't need a new patchwork build.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GameDef {
    pub schema: u32,
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// A URL, or a path to an image file. Relative paths are resolved against
    /// the definition file's directory when the registry is loaded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// A wide picture of it (like Steam's library hero), which the GUI's
    /// collapsed sidebar shows in place of `image` while it's open. A URL or
    /// a path, like `image`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub banner: Option<String>,
    /// Left out of game lists, for builtin games a user doesn't play.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// Whether support for it is a work in progress: not tried in the game
    /// itself yet, say, or only partly. Frontends mark it as such. `true`,
    /// or a note on what's missing or untested, which they show with it.
    ///
    /// ```toml
    /// wip = "Deploying works; not tried in-game yet."
    /// ```
    #[serde(default, skip_serializing_if = "Wip::is_off")]
    pub wip: Wip,
    /// The game's colour, which the GUI uses for its accent while the game
    /// is open, unless the game has a theme of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent: Option<Accent>,
    /// What the game's deployer or extensions do themselves, so mods that
    /// list it as a dependency don't get it: globs matched, ignoring case,
    /// against dependencies' `source:id` and soft dependencies' names. They
    /// are hidden on the Add mods tab too. See [`crate::provided`].
    ///
    /// ```toml
    /// provided = ["nexus:200", "Simple Mod Framework"]
    /// ```
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub provided: Vec<String>,
    /// Per-source settings, e.g. `[sources.thunderstore] community = "..."`.
    #[serde(default)]
    pub sources: BTreeMap<String, toml::Table>,
    /// The kinds of mod the user can say one of theirs is, by kind id, for
    /// mods whose source doesn't say (a local file, say) or says wrong.
    /// The ids are what deployer rules match with `kinds`, like the kinds
    /// sources give (Modrinth's `resourcepack`, say). See
    /// [`crate::profile::ProfileMod::kind`].
    ///
    /// ```toml
    /// [kinds.resourcepack]
    /// name = "Resource pack"
    /// ```
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub kinds: BTreeMap<String, KindDef>,
    /// The kinds of mod that frontends list apart, each on a tab of its
    /// own, in this order. Mods of other kinds, or none, go on the first.
    /// Empty to list every mod together.
    ///
    /// ```toml
    /// tabs = ["mod", "resourcepack", "shader"]
    /// ```
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tabs: Vec<String>,
    pub deployer: DeployerSpec,
    /// How files get from the store into the game directory.
    #[serde(default)]
    pub link: LinkMethod,
    #[serde(default, skip_serializing_if = "Detect::is_empty")]
    pub detect: Detect,
    #[serde(default, skip_serializing_if = "Versions::is_empty")]
    pub versions: Versions,
    /// What each profile picks about the game it runs, such as which mod
    /// loader, rather than it being read from the install.
    #[serde(default, skip_serializing_if = "EnvDefs::is_empty")]
    pub env: EnvDefs,
    /// Folders besides its own that the game reads mods' files from.
    #[serde(default, skip_serializing_if = "RootDefs::is_empty")]
    pub roots: RootDefs,
    /// Ways to start the game besides the usual one.
    #[serde(default, skip_serializing_if = "LaunchDefs::is_empty")]
    pub launch: LaunchDefs,
    /// Where tools the user runs on their own (ones that generate LOD,
    /// animations or patches, say) write files that should be kept as a
    /// mod. Without it, nothing is captured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capture: Option<CaptureDef>,
    /// Whether each profile can have a folder of its own to be deployed
    /// to (an instance) rather than sharing the game's. Without it, every
    /// profile is deployed to the game's folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instances: Option<InstancesDef>,
    /// Which files are config the user can change from patchwork, and
    /// what reads them; see [`crate::config`]. The game's deployer can say
    /// more (a ruleset's `[[config]]`, say).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub config: Vec<ConfigDef>,
    /// The extensions the game turns on, each with its config, by
    /// extension id; see [`crate::ext`]. A table for an extension this
    /// build doesn't have is reported as an issue, not an error.
    ///
    /// ```toml
    /// [ext.bethesda]
    /// ```
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub ext: BTreeMap<String, toml::Table>,
}

/// [`GameDef::wip`]: `true`/`false`, or a note, which means `true`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Wip {
    Flag(bool),
    Note(String),
}

impl Default for Wip {
    fn default() -> Self {
        Wip::Flag(false)
    }
}

impl Wip {
    pub fn is_on(&self) -> bool {
        !self.is_off()
    }

    pub fn is_off(&self) -> bool {
        matches!(self, Wip::Flag(false))
    }

    /// What's missing or untested, if it says.
    pub fn note(&self) -> Option<&str> {
        match self {
            Wip::Note(note) => Some(note.trim()).filter(|n| !n.is_empty()),
            Wip::Flag(_) => None,
        }
    }
}

/// One of [`GameDef::kinds`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KindDef {
    /// What it's called where the user picks it, like `Resource pack`.
    pub name: String,
    /// A line on what it is or where it goes, if the name isn't enough.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// What more than one is called, like `Resource packs`, for its tab
    /// (see [`GameDef::tabs`]); the name with an `s` if not given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plural: Option<String>,
}

impl KindDef {
    /// What more than one is called; see [`KindDef::plural`].
    pub fn plural(&self) -> String {
        self.plural
            .clone()
            .unwrap_or_else(|| format!("{}s", self.name))
    }
}

/// A `#rrggbb` or `#rgb` colour, such as a game's accent. Only hex, so it
/// can go straight into CSS and its brightness can be worked out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Accent(String);

impl Accent {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Red, green and blue, 0–255.
    pub fn rgb(&self) -> [u8; 3] {
        let hex = &self.0[1..];
        let digit = |i: usize, len: usize| u8::from_str_radix(&hex[i..i + len], 16).unwrap_or(0);
        if hex.len() == 3 {
            [0, 1, 2].map(|i| digit(i, 1) * 17)
        } else {
            [0, 2, 4].map(|i| digit(i, 2))
        }
    }

    /// Whether dark text reads better on it than light text, going by
    /// which has more contrast with it (WCAG relative luminance).
    pub fn is_light(&self) -> bool {
        let [r, g, b] = self.rgb().map(|c| {
            let c = f64::from(c) / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        });
        let l = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        // Contrast with black, (l + 0.05) / 0.05, against contrast with
        // white, 1.05 / (l + 0.05), meet at about 0.179.
        l > 0.179
    }
}

impl TryFrom<String> for Accent {
    type Error = String;

    fn try_from(s: String) -> Result<Self, String> {
        let ok = s.strip_prefix('#').is_some_and(|hex| {
            matches!(hex.len(), 3 | 6) && hex.bytes().all(|b| b.is_ascii_hexdigit())
        });
        if ok {
            Ok(Accent(s.to_ascii_lowercase()))
        } else {
            Err(format!("{s:?} isn't a colour like \"#c4643f\""))
        }
    }
}

impl From<Accent> for String {
    fn from(a: Accent) -> String {
        a.0
    }
}

/// The key in `[ext.<id>]` that turns some of the extension's hooks off.
pub const HOOKS_OFF: &str = "off";

impl GameDef {
    /// What a translation in the registry's Fluent files
    /// ([`i18n::REGISTRY`]) calls `game-<id>-<key>` in the language in use,
    /// or `english`, what the definition itself says.
    fn worded(&self, key: &str, english: &str) -> String {
        i18n::tr_or(i18n::REGISTRY, &format!("game-{}-{key}", self.id), english)
    }

    /// Each piece of its text that the registry's Fluent files can
    /// translate, as `(message id, English)`: what a translator of this
    /// game's text works from.
    pub fn texts(&self) -> Vec<(String, String)> {
        let id = |key: &str| format!("game-{}-{key}", self.id);
        let mut texts = Vec::new();
        for (kind, def) in &self.kinds {
            texts.push((id(&format!("kind-{kind}")), def.name.clone()));
            texts.push((id(&format!("kind-{kind}-plural")), def.plural()));
            if let Some(description) = &def.description {
                texts.push((id(&format!("kind-{kind}-description")), description.clone()));
            }
        }
        for (axis, def) in self.env.iter() {
            texts.push((id(&format!("env-{axis}")), def.name.clone()));
        }
        for (launch, def) in self.launch.iter() {
            if let Some(name) = &def.name {
                texts.push((id(&format!("launch-{launch}")), name.clone()));
            }
        }
        texts
    }

    /// What kind `id` is called (`game-<game>-kind-<id>`), if the game has
    /// it.
    pub fn kind_name(&self, id: &str) -> Option<String> {
        let def = self.kinds.get(id)?;
        Some(self.worded(&format!("kind-{id}"), &def.name))
    }

    /// What more than one of kind `id` is called
    /// (`game-<game>-kind-<id>-plural`; see [`KindDef::plural`]).
    pub fn kind_plural(&self, id: &str) -> Option<String> {
        let def = self.kinds.get(id)?;
        Some(self.worded(&format!("kind-{id}-plural"), &def.plural()))
    }

    /// The line on what kind `id` is (`game-<game>-kind-<id>-description`),
    /// if the definition has one.
    pub fn kind_description(&self, id: &str) -> Option<String> {
        let english = self.kinds.get(id)?.description.as_deref()?;
        Some(self.worded(&format!("kind-{id}-description"), english))
    }

    /// What env axis `axis` is called (`game-<game>-env-<axis>`), if the
    /// game has it.
    pub fn env_name(&self, axis: &str) -> Option<String> {
        let def = self.env.get(axis)?;
        Some(self.worded(&format!("env-{axis}"), &def.name))
    }

    /// What launch option `id` is called (`game-<game>-launch-<id>`), or
    /// its id if the definition doesn't say.
    pub fn launch_name(&self, id: &str) -> String {
        let english = self.launch.get(id).and_then(|d| d.name.as_deref());
        self.worded(&format!("launch-{id}"), english.unwrap_or(id))
    }

    /// Whether the game turns on hook `name` of extension `ext`: it has an
    /// `[ext.<ext>]` table, and `name` isn't in its `off`. Leaving out a
    /// hook's own table never turns it off.
    pub fn hook_on(&self, ext: &str, name: &str) -> bool {
        self.ext.contains_key(ext) && !self.hooks_off(ext).contains(&name)
    }

    /// The names in `[ext.<ext>]`'s `off`.
    pub fn hooks_off(&self, ext: &str) -> Vec<&str> {
        self.ext
            .get(ext)
            .and_then(|t| t.get(HOOKS_OFF))
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str())
            .collect()
    }

    /// Hook `name` of extension `ext`'s config: the `[ext.<ext>.<name>]`
    /// table, if there is one.
    pub fn hook_config(&self, ext: &str, name: &str) -> Option<&toml::Table> {
        self.ext.get(ext)?.get(name)?.as_table()
    }
}

/// What a profile picks about the game it runs, by axis id. Sources get
/// the picks (see [`crate::environment::GameEnv`]) so they can find files
/// that work with them, and mods that say they don't are warned about.
///
/// ```toml
/// [env.loader]
/// name = "Mod loader"
/// # Leave it out to allow any value.
/// choices = ["fabric", "quilt", "forge", "neoforge"]
/// # What a profile that hasn't picked gets.
/// default = "fabric"
///
/// # `version` is the game's own version, for games where the profile
/// # picks it. It takes the place of one read from the install.
/// [env.version]
/// name = "Minecraft version"
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    try_from = "BTreeMap<String, EnvAxis>",
    into = "BTreeMap<String, EnvAxis>"
)]
pub struct EnvDefs(BTreeMap<String, EnvAxis>);

impl EnvDefs {
    /// The axis that's the game's own version.
    pub const VERSION: &str = "version";

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn get(&self, id: &str) -> Option<&EnvAxis> {
        self.0.get(id)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &EnvAxis)> {
        self.0.iter().map(|(id, axis)| (id.as_str(), axis))
    }

    /// What a profile whose own picks are `picked` runs on: each axis's
    /// pick, or its default. Picks for axes the game doesn't have are left
    /// out.
    pub fn picks(&self, picked: &BTreeMap<String, String>) -> BTreeMap<String, String> {
        self.iter()
            .filter_map(|(axis, def)| {
                let value = picked.get(axis).or(def.default.as_ref())?;
                Some((axis.to_owned(), value.clone()))
            })
            .collect()
    }

    /// The axes that depend on `axis` (see [`EnvAxis::depends`]), and the
    /// ones that depend on those, and so on.
    pub fn dependents(&self, axis: &str) -> Vec<&str> {
        let mut found: Vec<&str> = Vec::new();
        let mut todo = vec![axis];
        while let Some(of) = todo.pop() {
            for (id, def) in self.iter() {
                if def.depends.iter().any(|d| d == of) && id != axis && !found.contains(&id) {
                    found.push(id);
                    todo.push(id);
                }
            }
        }
        found
    }

    /// Checks that `value` can be picked for `axis`, and gives it as the
    /// axis spells it.
    pub fn check(&self, axis: &str, value: &str) -> Result<String, Error> {
        let def = self.get(axis).ok_or_else(|| {
            let ids: Vec<&str> = self.0.keys().map(String::as_str).collect();
            Error::invalid(tr!(
                "env-unknown",
                axis = axis.to_string(),
                count = ids.len(),
                ids = or_list(&ids)
            ))
        })?;
        let value = value.trim();
        if value.is_empty() {
            return Err(Error::invalid(tr!("env-empty", name = def.name.as_str())));
        }
        if def.choices.is_empty() {
            return Ok(value.to_owned());
        }
        def.choice(value).map(str::to_owned).ok_or_else(|| {
            Error::invalid(tr!(
                "env-not-a-choice",
                name = def.name.as_str(),
                value = value.to_string(),
                choices = or_list(&def.choices)
            ))
        })
    }
}

impl TryFrom<BTreeMap<String, EnvAxis>> for EnvDefs {
    type Error = String;

    fn try_from(axes: BTreeMap<String, EnvAxis>) -> Result<Self, String> {
        for (id, axis) in &axes {
            let valid = !id.is_empty()
                && id.chars().all(|c| {
                    c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_')
                });
            if !valid {
                return Err(format!(
                    "`{id}` isn't a valid env id; use lowercase letters, digits, `-` and `_`"
                ));
            }
            if axis.choices.iter().any(|c| c.trim().is_empty()) {
                return Err(format!("env `{id}` has an empty choice"));
            }
            if let Some(other) = axis
                .depends
                .iter()
                .find(|d| !axes.contains_key(*d) || *d == id)
            {
                return Err(format!(
                    "env `{id}` depends on `{other}`, which isn't another of the game's axes"
                ));
            }
            if let Some(with) = &axis.with
                && (!axes.contains_key(with) || with == id)
            {
                return Err(format!(
                    "env `{id}` is shown with `{with}`, which isn't another of the game's axes"
                ));
            }
            if let Some(default) = &axis.default
                && !axis.choices.is_empty()
                && axis.choice(default).is_none()
            {
                return Err(format!(
                    "env `{id}`: the default `{default}` isn't one of its choices"
                ));
            }
        }
        Ok(Self(axes))
    }
}

impl From<EnvDefs> for BTreeMap<String, EnvAxis> {
    fn from(axes: EnvDefs) -> Self {
        axes.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnvAxis {
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    /// Whether frontends show its pick in a profile's short summary (the
    /// line under its name). `false` for details that'd crowd it, like a
    /// mod loader's own version.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub summary: bool,
    /// Another axis whose value this one's is shown after in that line,
    /// rather than by itself, like a mod loader's own version after the
    /// loader ("fabric 0.16.9").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub with: Option<String>,
    /// Other axes whose pick this one only makes sense with, like a mod
    /// loader's own version, which is a version of the loader that's
    /// picked for the game version that's picked. Picking something else
    /// for one of them goes back to this axis's default.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub depends: Vec<String>,
}

fn yes() -> bool {
    true
}

fn is_yes(b: &bool) -> bool {
    *b
}

impl EnvAxis {
    /// The choice that's `value`, ignoring case.
    fn choice(&self, value: &str) -> Option<&str> {
        self.choices
            .iter()
            .find(|c| c.eq_ignore_ascii_case(value))
            .map(String::as_str)
    }
}

/// Where to look for files that tools wrote into the game's folder, so
/// they can be captured as a mod (see [`crate::capture`]).
///
/// ```toml
/// [capture]
/// # Folders in the game's that tools write to. What's in them when a
/// # profile is deployed is taken to be the game's own.
/// folders = ["Data"]
/// # Files in them never to capture, like logs and caches.
/// ignore = ["**/*.log"]
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaptureDef {
    pub folders: Vec<RelPath>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ignore: Vec<FilePattern>,
}

/// How profiles get instances: folders of their own, under patchwork's
/// data, that they're deployed to instead of the game's folder. Each
/// profile picks on each machine whether it uses one.
///
/// ```toml
/// [instances]
/// # Whether profiles that haven't picked use one.
/// default = true
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstancesDef {
    #[serde(default)]
    pub default: bool,
}

/// A game's roots other than its own folder, by id.
///
/// ```toml
/// [roots.appdata]
/// # Starts with one of the folders in `Folder`. On Linux, a Windows game's
/// # folders are inside the Wine prefix it runs in.
/// path = "{localappdata}/Skyrim Special Edition"
/// # Used instead of `path` for a native build on these systems. It's a
/// # native build unless one of the `.exe`s in `[detect] exe` is there, or
/// # the user has set a Wine prefix for it.
/// linux = "{data}/skyrim"
/// # The only files that may go here, which every root but the game's own
/// # has to say.
/// allow = ["plugins.txt", "loadorder.txt"]
/// # Files among those that the game writes to itself.
/// rewritten = ["plugins.txt"]
/// # Made by patchwork if it's missing, once the folder it's in is there.
/// create = true
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    try_from = "BTreeMap<RootId, RootDef>",
    into = "BTreeMap<RootId, RootDef>"
)]
pub struct RootDefs(BTreeMap<RootId, RootDef>);

impl RootDefs {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn get(&self, id: &RootId) -> Option<&RootDef> {
        self.0.get(id)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&RootId, &RootDef)> {
        self.0.iter()
    }
}

impl TryFrom<BTreeMap<RootId, RootDef>> for RootDefs {
    type Error = String;

    fn try_from(roots: BTreeMap<RootId, RootDef>) -> Result<Self, String> {
        for (id, root) in &roots {
            if id.is_game() {
                return Err("the `game` root is the game's own folder and can't be moved".into());
            }
            if root.allow.is_empty() {
                return Err(format!(
                    "root `{id}` has to say which files may go in it, with `allow`"
                ));
            }
            for native in root.linux.iter().chain(&root.macos) {
                if native.folder.is_windows_only() {
                    return Err(format!(
                        "root `{id}`: `{{{}}}` is only for Windows games, so it can't be used for a native build",
                        native.folder
                    ));
                }
            }
        }
        Ok(Self(roots))
    }
}

impl From<RootDefs> for BTreeMap<RootId, RootDef> {
    fn from(roots: RootDefs) -> Self {
        roots.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RootDef {
    pub path: RootPath,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linux: Option<RootPath>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub macos: Option<RootPath>,
    pub allow: Vec<FilePattern>,
    /// Files the game writes to itself, like the load order Skyrim keeps.
    /// What it changes them to doesn't count as the user's: deploying again
    /// replaces it, and undeploying puts back the file from before the
    /// first deploy.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rewritten: Vec<FilePattern>,
    /// Whether patchwork makes the folder when it's missing, for one the
    /// game reads but doesn't make itself. It's only made once the folder
    /// it's in is there, which the game makes the first time it runs.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub create: bool,
}

/// Where a root is: a [`Folder`] and, usually, a path inside it, written
/// like `{documents}/My Games/Skyrim Special Edition`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct RootPath {
    pub folder: Folder,
    pub path: Option<RelPath>,
}

impl TryFrom<String> for RootPath {
    type Error = String;

    fn try_from(s: String) -> Result<Self, String> {
        let bad = || {
            format!(
                "`{s}` has to start with one of {}",
                Folder::ALL.map(|f| format!("{{{f}}}")).join(", ")
            )
        };
        let (folder, rest) = s
            .strip_prefix('{')
            .and_then(|s| s.split_once('}'))
            .ok_or_else(bad)?;
        let folder = Folder::ALL
            .into_iter()
            .find(|f| f.name() == folder)
            .ok_or_else(bad)?;
        let path = match rest {
            "" => None,
            rest => {
                let rest = rest
                    .strip_prefix(['/', '\\'])
                    .ok_or_else(|| format!("`{s}` needs a `/` after `{{{folder}}}`"))?;
                Some(RelPath::new(rest)?)
            }
        };
        Ok(Self { folder, path })
    }
}

impl From<RootPath> for String {
    fn from(p: RootPath) -> String {
        match p.path {
            Some(path) => format!("{{{}}}/{path}", p.folder),
            None => format!("{{{}}}", p.folder),
        }
    }
}

/// The folders a [`RootPath`] can start from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Folder {
    /// The user's home folder.
    Home,
    /// Their Documents folder, where many games keep saves and settings.
    Documents,
    /// `%APPDATA%`: `AppData/Roaming`.
    AppData,
    /// `%LOCALAPPDATA%`: `AppData/Local`.
    LocalAppData,
    /// Where programs keep their data: `~/.local/share` on Linux,
    /// `~/Library/Application Support` on macOS, and `%APPDATA%` on Windows.
    Data,
    /// Where programs keep their settings: `~/.config` on Linux, and the
    /// same as `Data` elsewhere.
    Config,
}

impl Folder {
    pub const ALL: [Folder; 6] = [
        Folder::Home,
        Folder::Documents,
        Folder::AppData,
        Folder::LocalAppData,
        Folder::Data,
        Folder::Config,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Folder::Home => "home",
            Folder::Documents => "documents",
            Folder::AppData => "appdata",
            Folder::LocalAppData => "localappdata",
            Folder::Data => "data",
            Folder::Config => "config",
        }
    }

    /// Whether only Windows has it, so it means nothing to a native build
    /// on other systems.
    pub fn is_windows_only(self) -> bool {
        matches!(self, Folder::AppData | Folder::LocalAppData)
    }
}

impl std::fmt::Display for Folder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// The ways a game can be started, by id. There's always `game`, which
/// starts it the way it usually starts: through Steam if it's installed
/// from there, and otherwise with the first of its `detect.exe` that's
/// there. A `[launch.game]` entry changes how that one starts.
///
/// ```toml
/// [launch.skse]
/// name = "Skyrim with SKSE"
/// # Relative to the game's folder. Only offered when it's there, which for
/// # a loader a mod installs means once that mod is deployed.
/// exe = "skse64_loader.exe"
/// args = ["-forcesteamloader"]
/// env = { DXVK_HUD = "fps" }
/// # DLLs the game's folder has its own copies of, for Wine to load instead
/// # of its own. Patchwork adds the usual ones mods replace (`winhttp`,
/// # `dxgi`, ...) by itself when it deploys them next to the exe.
/// dll_overrides = ["d3dcompiler_47"]
/// # What can run it, in order; the first that can is used. Leave it out for
/// # the usual steam, native, proton, wine. See `launch::runner`.
/// runners = ["umu", "wine"]
/// # Used when nothing else is asked for, if it's available.
/// default = true
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    try_from = "BTreeMap<String, LaunchDef>",
    into = "BTreeMap<String, LaunchDef>"
)]
pub struct LaunchDefs(BTreeMap<String, LaunchDef>);

impl LaunchDefs {
    /// The id of the usual way to start a game.
    pub const GAME: &str = "game";

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn get(&self, id: &str) -> Option<&LaunchDef> {
        self.0.get(id)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &LaunchDef)> {
        self.0.iter().map(|(id, def)| (id.as_str(), def))
    }
}

impl TryFrom<BTreeMap<String, LaunchDef>> for LaunchDefs {
    type Error = String;

    fn try_from(launch: BTreeMap<String, LaunchDef>) -> Result<Self, String> {
        for (id, def) in &launch {
            let valid = !id.is_empty()
                && id
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
            if !valid {
                return Err(format!(
                    "`{id}` isn't a valid launch id; use lowercase letters, digits and `-`"
                ));
            }
            if let Some(dll) = def
                .dll_overrides
                .iter()
                .find(|d| d.is_empty() || d.contains(['=', ';', ',', '/', '\\']))
            {
                return Err(format!(
                    "launch `{id}`: `{dll}` isn't a DLL name; leave out `.dll` and `=n,b`"
                ));
            }
        }
        let defaults: Vec<&str> = launch
            .iter()
            .filter(|(_, d)| d.default)
            .map(|(id, _)| id.as_str())
            .collect();
        if defaults.len() > 1 {
            return Err(format!(
                "only one way to launch can be the default, not {}",
                defaults.join(" and ")
            ));
        }
        Ok(Self(launch))
    }
}

impl From<LaunchDefs> for BTreeMap<String, LaunchDef> {
    fn from(launch: LaunchDefs) -> Self {
        launch.0
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LaunchDef {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// What to run instead of the game's usual exe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exe: Option<RelPath>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    /// Wine DLL overrides, by name without `.dll`, set to native first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dll_overrides: Vec<String>,
    /// The ids of what can run it, in order, instead of the usual ones.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub runners: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub default: bool,
}

/// How a game's versions matter to its mods.
///
/// ```toml
/// [versions]
/// # Only mods with files like these care which version they're on. Leave
/// # it out if they all do.
/// files = ["**/SKSE/Plugins/*.dll"]
/// # Words in what a source says about a file that mark which versions
/// # it's for, for sources that don't say in so many words.
/// labels = { AE = ">=1.6", "1.5.97" = "1.5.97" }
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Versions {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<FilePattern>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub labels: BTreeMap<String, GameVersions>,
}

impl Versions {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// A glob matched against paths inside a mod, ignoring case.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct FilePattern(String);

impl FilePattern {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for FilePattern {
    type Error = String;

    fn try_from(s: String) -> Result<Self, String> {
        globset::Glob::new(&s).map_err(|e| format!("`{s}` isn't a valid pattern: {e}"))?;
        Ok(FilePattern(s))
    }
}

impl From<FilePattern> for String {
    fn from(p: FilePattern) -> String {
        p.0
    }
}

/// Hints for finding where a game is installed. They don't affect deploying.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Detect {
    /// Steam app ids.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steam: Vec<u32>,
    /// GOG product ids, as GOG Galaxy and Heroic know them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gog: Vec<u64>,
    /// Epic Games Store app names (the `AppName` in its manifests, which
    /// Heroic and Legendary use too).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub epic: Vec<String>,
    /// The install folder's name, e.g. under Steam's `steamapps/common`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// Executables, any of which marks a folder as this game's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exe: Vec<String>,
    /// Ways to find out which version of the game is installed, tried in
    /// order until one finds it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub version: Vec<VersionProbe>,
}

/// Somewhere a game's version can be read from, relative to its install.
///
/// ```toml
/// [[detect.version]]
/// kind = "exe"               # the file version in a Windows executable
/// file = "SkyrimSE.exe"
/// parts = 3                  # 1.6.1170.0 -> 1.6.1170
///
/// [[detect.version]]
/// kind = "json"              # a string in a JSON file
/// file = "version.json"
/// key = "game.version"       # dots separate nested keys
///
/// [[detect.version]]
/// kind = "regex"             # the first match in a file, text or binary
/// file = "Game_Data/globalgamemanagers"
/// pattern = '(\d+\.\d+\.\d+)_\d+'  # the first group, or the whole match
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum VersionProbe {
    Exe {
        file: RelPath,
        /// How many of the version's four numbers to keep.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parts: Option<usize>,
    },
    Json {
        file: RelPath,
        key: String,
    },
    /// For games that only keep their version somewhere without structure
    /// patchwork reads, such as among a Unity game's player settings.
    Regex {
        file: RelPath,
        pattern: VersionPattern,
    },
}

/// A regex a game's version is found with in a file's bytes.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct VersionPattern(regex::bytes::Regex);

impl VersionPattern {
    /// The version in `bytes`: the first match's first group if the
    /// pattern has one, or else the whole match, trimmed. `None` if there's
    /// no match, or it's empty or not UTF-8.
    pub fn find(&self, bytes: &[u8]) -> Option<String> {
        let caps = self.0.captures(bytes)?;
        let found = caps.get(1).or_else(|| caps.get(0))?;
        let text = std::str::from_utf8(found.as_bytes()).ok()?.trim();
        (!text.is_empty()).then(|| text.to_owned())
    }
}

impl PartialEq for VersionPattern {
    fn eq(&self, other: &Self) -> bool {
        self.0.as_str() == other.0.as_str()
    }
}

impl Eq for VersionPattern {}

impl TryFrom<String> for VersionPattern {
    type Error = String;

    fn try_from(s: String) -> Result<Self, String> {
        regex::bytes::Regex::new(&s)
            .map(VersionPattern)
            .map_err(|e| format!("`{s}` isn't a valid regex: {e}"))
    }
}

impl From<VersionPattern> for String {
    fn from(p: VersionPattern) -> String {
        p.0.as_str().to_owned()
    }
}

impl Detect {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeployerSpec {
    pub kind: String,
    /// Everything else in the table, handed to the deployer to interpret.
    #[serde(flatten)]
    pub config: toml::Table,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LinkMethod {
    /// The safe default: games that rewrite their own files can't corrupt the
    /// store.
    #[default]
    Copy,
    /// Falls back to copying if the store and game are on different
    /// filesystems.
    Hardlink,
    Symlink,
}

/// Game ids name files and appear in profile references (`<game>/<name>`),
/// so they're kept to lowercase letters, digits and `-`.
pub fn validate_game_id(id: &str) -> Result<(), Error> {
    let valid = !id.is_empty()
        && !id.starts_with('-')
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if valid {
        Ok(())
    } else {
        Err(Error::invalid(tr!("game-bad-id", id = id.to_string())))
    }
}

#[cfg(test)]
mod accent_tests {
    use super::Accent;

    #[test]
    fn accents() {
        let a = Accent::try_from("#C4643F".to_owned()).unwrap();
        assert_eq!(a.as_str(), "#c4643f");
        assert_eq!(a.rgb(), [0xc4, 0x64, 0x3f]);
        assert_eq!(
            Accent::try_from("#fa0".to_owned()).unwrap().rgb(),
            [255, 170, 0]
        );
        for bad in ["c4643f", "#c4643", "red", "#ggg", "#fff;}", ""] {
            assert!(Accent::try_from(bad.to_owned()).is_err(), "{bad}");
        }
        assert!(Accent::try_from("#ffd700".to_owned()).unwrap().is_light());
        assert!(!Accent::try_from("#1a237e".to_owned()).unwrap().is_light());
        // Black has more contrast with it than white does.
        assert!(Accent::try_from("#c4643f".to_owned()).unwrap().is_light());
        assert!(!Accent::try_from("#8b2e16".to_owned()).unwrap().is_light());
    }
}

#[cfg(test)]
mod wip_tests {
    use super::*;

    fn parse(extra: &str) -> GameDef {
        toml::from_str(&format!(
            "schema = 1\nid = \"g\"\nname = \"G\"\n{extra}\n[deployer]\nkind = \"rules\"\n"
        ))
        .unwrap()
    }

    #[test]
    fn wip_flag_or_note() {
        let game = parse("");
        assert!(game.wip.is_off());
        assert!(!toml::to_string(&game).unwrap().contains("wip"));
        assert!(parse("wip = false").wip.is_off());
        let flag = parse("wip = true").wip;
        assert!(flag.is_on());
        assert_eq!(flag.note(), None);
        let note = parse("wip = \"Not tried in-game.\"").wip;
        assert!(note.is_on());
        assert_eq!(note.note(), Some("Not tried in-game."));
    }
}
