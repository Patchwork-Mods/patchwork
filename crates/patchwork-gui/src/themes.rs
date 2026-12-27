//! Themes: CSS files loaded after the built-in look.
//!
//! A theme is plain CSS. A comment in it that starts with `@theme` says
//! what it is, as TOML up to the first blank line, then a paragraph that
//! describes it:
//!
//! ```css
//! /*
//!  * @theme
//!  * name = "Risk of Rain 2"
//!  * game = "risk-of-rain-2"
//!  * modes = ["dark"]
//!  *
//!  * Night-sky HUD panels with cut corners.
//!  */
//! ```
//!
//! A theme without `game` is for every game, and is picked in `gui.toml`. A
//! game's theme is used whenever that game is open, and replaces the picked
//! theme unless it says `layer = true`. A game's `accent` colour in its
//! definition goes over the picked theme, but under the game's own theme.
//! Each game can have a theme of its own picked too, in `[theme.games]`.
//! Last of all comes `user.css`, the user's own changes on top of whatever
//! theme is in use.
//!
//! Themes come built in, from registries, or from `<config>/themes/`.
//! The themes for every game that come with patchwork are in this crate's
//! `themes/`; games' own come with the built-in registry, in
//! `registry/themes/`, and an installed registry or a
//! `$PATCHWORK_REGISTRY_PATH` directory can have a `themes/` folder too.
//! They're read in that order, the same as the registry's layers, and a
//! file with the same name as an earlier one takes its place. A file without
//! a header is named after the file, and one named after a game
//! (`<game>.css`) is that game's theme.
//!
//! A theme can also be a folder, `<id>/theme.css`, with the pictures and
//! fonts it uses beside it, which its CSS links to with relative `url()`s
//! (see [`crate::theme_files`]).
//!
//! A header can also offer settings, as `[[option]]` tables, which the app
//! shows in its Appearance settings (see [`crate::theme_options`]).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use patchwork_core::game::Accent;
use serde::{Deserialize, Serialize};

use crate::theme_files::{self, Folder};
use crate::theme_options::{self, OptionValue, ThemeOption};

/// The themes that come with patchwork, by id.
const BUILTIN: &[(&str, &str)] = &[
    ("catppuccin", include_str!("../themes/catppuccin.css")),
    ("gruvbox", include_str!("../themes/gruvbox.css")),
    ("slab", include_str!("../themes/slab.css")),
    ("sorbet", include_str!("../themes/sorbet.css")),
];

// The games' themes in the built-in registry, as `REGISTRY`, and the
// files in the ones that are folders, as `REGISTRY_FILES`.
include!(concat!(env!("OUT_DIR"), "/registry_themes.rs"));

/// Files in the themes folder that aren't themes, or whose names mean
/// something else in `gui.toml`.
const RESERVED: &[&str] = &["user", "builtin", DEFAULT, NONE];

/// The theme used when none is picked: just the built-in look.
pub const DEFAULT: &str = "default";

/// Picked for a game in `[theme.games]`: no game theme or accent, just the
/// theme picked for every game.
pub const NONE: &str = "none";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeOrigin {
    /// Comes with patchwork, in the binary.
    Builtin,
    /// From an installed registry or a `$PATCHWORK_REGISTRY_PATH` directory.
    Registry,
    /// The user's own, in `<config>/themes/`.
    User,
}

#[derive(Debug, Clone, Serialize)]
pub struct ThemeInfo {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The game it's for, or `None` if it's for every game.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game: Option<String>,
    /// The modes it has looks for. Empty if it doesn't say.
    pub modes: Vec<Mode>,
    /// Whether a game theme goes on top of the picked theme rather than
    /// taking its place.
    pub layer: bool,
    pub origin: ThemeOrigin,
    /// Settings it offers.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<ThemeOption>,
    /// The values of `options`, as picked in `gui.toml` or their defaults;
    /// filled in by [`Catalog::set_values`].
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub values: BTreeMap<String, OptionValue>,
    /// Sent so the picker can preview it and show its colours.
    pub css: String,
}

/// What a `@theme` comment can say.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    name: Option<String>,
    description: Option<String>,
    game: Option<String>,
    #[serde(default)]
    modes: Vec<Mode>,
    #[serde(default)]
    layer: bool,
    /// `[[option]]` tables.
    #[serde(default)]
    option: Vec<ThemeOption>,
}

/// The TOML and the paragraph after it from a CSS file's `@theme` comment,
/// or `None` if it has none.
fn header_text(css: &str) -> Option<(String, Option<String>)> {
    let mut rest = css;
    while let Some(start) = rest.find("/*") {
        let after = &rest[start + 2..];
        let end = after.find("*/").unwrap_or(after.len());
        let comment = &after[..end];
        rest = &after[end..];
        // Each line without its leading space and `*`.
        let lines: Vec<&str> = comment
            .lines()
            .map(|l| {
                let l = l.trim_start();
                let l = l.strip_prefix('*').unwrap_or(l);
                l.strip_prefix(' ').unwrap_or(l).trim_end()
            })
            .skip_while(|l| l.is_empty())
            .collect();
        let Some((first, body)) = lines.split_first() else {
            continue;
        };
        let Some(after_tag) = first.strip_prefix("@theme") else {
            continue;
        };
        if !after_tag.trim().is_empty() {
            continue;
        }
        let mut body = body.iter();
        let toml: Vec<&str> = body
            .by_ref()
            .take_while(|l| !l.is_empty())
            .copied()
            .collect();
        let mut body = body.skip_while(|l| l.is_empty()).peekable();
        // The paragraph, unless what comes next is more TOML.
        let paragraph: Vec<&str> = if body.peek().is_some_and(|l| l.starts_with('[')) {
            Vec::new()
        } else {
            body.by_ref()
                .take_while(|l| !l.is_empty())
                .copied()
                .collect()
        };
        let paragraph = (!paragraph.is_empty()).then(|| paragraph.join(" "));
        // Tables after it, like `[[option]]`, are TOML too.
        let mut toml = toml.join("\n");
        let mut rest = body.skip_while(|l| l.is_empty()).peekable();
        if rest.peek().is_some_and(|l| l.starts_with('[')) {
            for line in rest {
                toml.push('\n');
                toml.push_str(line);
            }
        }
        return Some((toml, paragraph));
    }
    None
}

/// The id of the theme in `path`, or `None` if it isn't a theme: not CSS,
/// or one of the [`RESERVED`] names.
pub fn theme_id(path: &Path) -> Option<&str> {
    if path.extension().is_none_or(|e| e != "css") {
        return None;
    }
    let id = path.file_stem()?.to_str()?;
    (!RESERVED.contains(&id)).then_some(id)
}

/// The id of the theme folder at `path`, or `None` if it isn't one: no
/// `theme.css` in it, or one of the [`RESERVED`] names.
fn folder_id(path: &Path) -> Option<&str> {
    let id = path.file_name()?.to_str()?;
    let ok =
        !id.starts_with('.') && !RESERVED.contains(&id) && path.join(theme_files::CSS).is_file();
    ok.then_some(id)
}

/// A theme's CSS, before it's read.
struct ThemeFile {
    id: String,
    css: String,
    origin: ThemeOrigin,
    /// Where its files are, if it's a folder.
    folder: Option<Folder>,
}

/// Makes a name out of a file name: `night-owl` → `Night owl`.
fn name_from_id(id: &str) -> String {
    let words = id.replace(['-', '_'], " ");
    let mut chars = words.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// Reads a theme from its CSS. `games` are the ids of the games there are,
/// so a file without a header named after one is that game's theme.
fn parse(
    id: &str,
    css: String,
    origin: ThemeOrigin,
    games: &dyn Fn(&str) -> bool,
) -> Result<ThemeInfo, String> {
    let (header, paragraph) = match header_text(&css) {
        Some((toml, paragraph)) => {
            let header: Header = toml::from_str(&toml).map_err(|e| e.message().to_owned())?;
            theme_options::check(&header.option)?;
            (header, paragraph)
        }
        None => (
            Header {
                game: games(id).then(|| id.to_owned()),
                ..Header::default()
            },
            None,
        ),
    };
    Ok(ThemeInfo {
        id: id.to_owned(),
        name: header.name.unwrap_or_else(|| name_from_id(id)),
        description: header.description.or(paragraph),
        game: header.game,
        modes: header.modes,
        layer: header.layer,
        origin,
        options: header.option,
        values: BTreeMap::new(),
        css,
    })
}

/// Every theme there is.
#[derive(Debug, Default)]
pub struct Catalog {
    /// By id.
    pub themes: BTreeMap<String, ThemeInfo>,
    /// Themes that couldn't be read, as messages for the user.
    pub problems: Vec<String>,
}

impl Catalog {
    /// The built-in themes, then `files` on top, in order.
    fn new(files: Vec<ThemeFile>, games: &dyn Fn(&str) -> bool) -> Self {
        let mut catalog = Catalog::default();
        let builtin = BUILTIN
            .iter()
            .map(|&(id, css)| (id, css, false))
            .chain(REGISTRY.iter().copied())
            .map(|(id, css, folder)| ThemeFile {
                id: id.to_owned(),
                css: css.to_owned(),
                origin: ThemeOrigin::Builtin,
                folder: folder.then_some(Folder::Builtin),
            });
        for file in builtin.chain(files) {
            let ThemeFile {
                id,
                css,
                origin,
                folder,
            } = file;
            let css = match &folder {
                Some(folder) => theme_files::link(&css, &id, folder),
                None => css,
            };
            match parse(&id, css, origin, games) {
                Ok(theme) => {
                    catalog.themes.insert(id, theme);
                }
                Err(e) => catalog.problems.push(format!("theme {id}.css: {e}")),
            }
        }
        catalog
    }

    /// The built-in themes, then the ones in `dirs`, in order. A theme
    /// folder's files are served by the index of its directory in `dirs`.
    pub fn load(dirs: &[(ThemeOrigin, PathBuf)], games: &dyn Fn(&str) -> bool) -> Self {
        let mut files = Vec::new();
        let mut problems = Vec::new();
        for (layer, (origin, dir)) in dirs.iter().enumerate() {
            let entries = match std::fs::read_dir(dir) {
                Ok(entries) => entries,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => {
                    problems.push(format!("couldn't read {}: {e}", dir.display()));
                    continue;
                }
            };
            let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
            paths.sort();
            for path in paths {
                let (id, file, folder) = if let Some(id) = theme_id(&path) {
                    (id, path.clone(), None)
                } else if path.is_dir()
                    && let Some(id) = folder_id(&path)
                {
                    let folder = Folder::Dir {
                        layer,
                        dir: path.clone(),
                    };
                    (id, path.join(theme_files::CSS), Some(folder))
                } else {
                    continue;
                };
                match std::fs::read_to_string(&file) {
                    Ok(css) => files.push(ThemeFile {
                        id: id.to_owned(),
                        css,
                        origin: *origin,
                        folder,
                    }),
                    Err(e) => problems.push(format!("couldn't read {}: {e}", file.display())),
                }
            }
        }
        let mut catalog = Catalog::new(files, games);
        catalog.problems.extend(problems);
        catalog
    }

    /// Fills in each theme's option values from `prefs`.
    pub fn set_values(&mut self, prefs: &ThemePrefs) {
        for theme in self.themes.values_mut() {
            theme.values = theme_options::values(&theme.options, prefs.options.get(&theme.id));
        }
    }

    /// The themes to use, picked theme first, with `prefs` and `game` open.
    /// `accent` is the open game's colour, from its definition.
    pub fn resolve(
        &self,
        prefs: &ThemePrefs,
        game: Option<&str>,
        accent: Option<&Accent>,
    ) -> Resolved<'_> {
        let mut problems = Vec::new();
        let mut find = |id: &str| {
            let found = self.themes.get(id);
            if found.is_none() {
                problems.push(format!("there's no theme called {id:?}"));
            }
            found
        };
        let global = match prefs.theme.as_deref() {
            None | Some(DEFAULT) => None,
            Some(id) => find(id),
        };
        let pick = game.and_then(|g| prefs.games.get(g)).map(String::as_str);
        // Whether the game's accent can be used, and its theme.
        let (global, accent_on, game_theme) = match (game, pick) {
            (None, _) => (global, false, None),
            (Some(_), Some(NONE)) => (global, false, None),
            (Some(_), Some(DEFAULT)) => (None, false, None),
            (Some(game), pick) => match pick.and_then(find) {
                // A theme for every game picked for this one takes the
                // place of the one picked for every game, and of the
                // game's own look.
                Some(t) if t.game.is_none() => (Some(t), false, None),
                Some(t) => (global, true, Some(t)),
                None => match prefs.game_themes {
                    GameThemes::On => (global, true, self.game_theme(game)),
                    GameThemes::Accent => (global, true, None),
                    GameThemes::Off => (global, false, None),
                },
            },
        };
        let global = match game_theme {
            Some(t) if !t.layer => None,
            _ => global,
        };
        Resolved {
            global,
            game: game_theme,
            accent: accent.filter(|_| accent_on).map(AccentColors::new),
            problems,
        }
    }

    /// `game`'s own theme, if it has one. The user's own come first, then a
    /// file named after the game, then by id.
    pub fn game_theme(&self, game: &str) -> Option<&ThemeInfo> {
        self.themes
            .values()
            .filter(|t| t.game.as_deref() == Some(game))
            .min_by_key(|t| (t.origin != ThemeOrigin::User, t.id != game, &t.id))
    }
}

pub struct Resolved<'a> {
    /// The theme picked for every game, unless a game's theme replaces it.
    pub global: Option<&'a ThemeInfo>,
    pub game: Option<&'a ThemeInfo>,
    /// The open game's colour, which goes over `global` but under `game`.
    pub accent: Option<AccentColors>,
    pub problems: Vec<String>,
}

/// What a game's accent sets: `--pw-accent`, and `--pw-accent-text` for
/// text on it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AccentColors {
    pub color: String,
    pub text: String,
}

impl AccentColors {
    fn new(accent: &Accent) -> Self {
        // The built-in look's dark and light text colours.
        let text = if accent.is_light() {
            "#141413"
        } else {
            "#ffffff"
        };
        AccentColors {
            color: accent.as_str().to_owned(),
            text: text.to_owned(),
        }
    }
}

impl Resolved<'_> {
    /// The modes the themes in use have looks for, or empty if they don't
    /// say. When the two disagree, the game's theme wins.
    pub fn modes(&self) -> Vec<Mode> {
        let mut modes: Option<Vec<Mode>> = None;
        for theme in [self.global, self.game].into_iter().flatten() {
            if theme.modes.is_empty() {
                continue;
            }
            let both: Vec<Mode> = match &modes {
                Some(m) => m
                    .iter()
                    .copied()
                    .filter(|m| theme.modes.contains(m))
                    .collect(),
                None => Vec::new(),
            };
            modes = Some(if both.is_empty() {
                theme.modes.clone()
            } else {
                both
            });
        }
        modes.unwrap_or_default()
    }
}

/// Light or dark: as the system is, or always one of them.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModePref {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GameThemes {
    /// Games' own themes are used when they have one, otherwise their
    /// accent colour.
    #[default]
    On,
    /// Only games' accent colours.
    Accent,
    Off,
}

/// How tightly the window is laid out (`density` in `[theme]`).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Density {
    #[default]
    Normal,
    /// Slimmer rows, smaller pictures and less padding (`compact.css`).
    Compact,
}

impl Density {
    fn is_normal(&self) -> bool {
        *self == Density::Normal
    }
}

/// Whether the expanded sidebar shows the game's picture in place of its name
/// (`sidebar_picture` in `[theme]`). The collapsed one always does, since
/// the picture stands in for the name there.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SidebarPicture {
    #[default]
    On,
    Off,
}

impl SidebarPicture {
    fn is_on(&self) -> bool {
        *self == SidebarPicture::On
    }
}

/// Which way a sideways swipe (or middle-drag) moves between the game
/// picker and a game. The two sit side by side, the picker on the left.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Swipe {
    /// As if scrolling a strip of the two pages, so the pages follow the
    /// fingers as far as the system's own scrolling does.
    #[default]
    Natural,
    /// The other way.
    Reversed,
}

impl Swipe {
    fn is_natural(&self) -> bool {
        *self == Swipe::Natural
    }
}

/// The `[theme]` table in `<config>/gui.toml`.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemePrefs {
    /// The id of the theme for every game; `None` (or `"default"`) for just
    /// the built-in look.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    pub mode: ModePref,
    pub game_themes: GameThemes,
    /// Themes picked for single games, by game id: a theme's id, [`NONE`]
    /// for no game theme, or [`DEFAULT`] for the built-in look. A game not
    /// here follows `game_themes`.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub games: BTreeMap<String, String>,
    /// Themes' options as picked, by theme id then option id (see
    /// [`crate::theme_options`]).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub options: BTreeMap<String, toml::Table>,
    /// Stop what moves, as if the system asked for less motion: themes see
    /// `data-motion="reduced"` on `:root` either way.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub reduce_motion: bool,
    /// How tightly things are packed, whatever the theme: themes see
    /// `data-density` on `:root`.
    #[serde(skip_serializing_if = "Density::is_normal")]
    pub density: Density,
    /// The game's picture in the expanded sidebar: themes see
    /// `data-sidebar-picture` on `:root`.
    #[serde(skip_serializing_if = "SidebarPicture::is_on")]
    pub sidebar_picture: SidebarPicture,
    /// Which way swiping between the game picker and a game goes.
    #[serde(skip_serializing_if = "Swipe::is_natural")]
    pub swipe: Swipe,
    /// Keys this version doesn't know, kept when saving.
    #[serde(flatten)]
    pub rest: toml::Table,
}

/// What a game's profiles are ordered by.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProfileSort {
    /// Their names, A to Z.
    #[default]
    Name,
    /// Most recently played first; never played last, by name.
    Played,
    /// As the user dragged them (`ProfileOrder::ids`), new ones last.
    Manual,
}

/// A game's profiles' order, in `gui.toml`'s `[profile_order.<game>]`.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ProfileOrder {
    pub sort: ProfileSort,
    /// The profiles' ids in the order they were dragged to, for `Manual`.
    /// Kept when another sort is picked, to go back to.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ids: Vec<String>,
}

/// `<config>/gui.toml`: the app's own preferences. Unknown keys are left
/// alone so newer versions can add some.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GuiPrefs {
    /// Games pinned to the top of the game picker, by id.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub favorites: BTreeSet<String>,
    /// Mods hidden from the Add mods tab (`true`), or shown there although
    /// the registry hides them by default (`false`), by game then
    /// `source:id`.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub hidden_mods: BTreeMap<String, BTreeMap<String, bool>>,
    /// How each game's profiles are ordered, in the sidebar and on its
    /// home page, by game id.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub profile_order: BTreeMap<String, ProfileOrder>,
    /// Shows the controls and settings few people need (Settings →
    /// Patchwork → Advanced); see advanced.js.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub advanced: bool,
    pub theme: ThemePrefs,
    #[serde(flatten)]
    pub rest: toml::Table,
}

impl GuiPrefs {
    pub fn load(config: &Path) -> Result<Self, String> {
        patchwork_core::fsutil::read_toml(&config.join("gui.toml"))
            .map(Option::unwrap_or_default)
            .map_err(|e| e.to_string())
    }

    pub fn save(&self, config: &Path) -> Result<(), String> {
        patchwork_core::fsutil::write_toml(&config.join("gui.toml"), self)
            .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_games(_: &str) -> bool {
        false
    }

    fn catalog(files: &[(&str, &str)]) -> Catalog {
        let files = files
            .iter()
            .map(|(id, css)| ThemeFile {
                id: id.to_string(),
                css: css.to_string(),
                origin: ThemeOrigin::User,
                folder: None,
            })
            .collect();
        Catalog::new(files, &|g| g == "ror2" || g == "valheim")
    }

    #[test]
    fn builtin_themes_have_headers() {
        let catalog = Catalog::new(Vec::new(), &no_games);
        assert!(catalog.problems.is_empty(), "{:?}", catalog.problems);
        let sorbet = &catalog.themes["sorbet"];
        assert_eq!(sorbet.name, "Sorbet");
        assert_eq!(sorbet.modes, [Mode::Light, Mode::Dark]);
        assert!(sorbet.game.is_none());
        for (id, css) in BUILTIN {
            assert!(header_text(css).is_some(), "{id} has no @theme comment");
            assert!(!catalog.themes[*id].modes.is_empty(), "{id} has no modes");
        }
    }

    #[test]
    fn registry_game_themes() {
        let catalog = Catalog::new(Vec::new(), &no_games);
        let ror2 = &catalog.themes["risk-of-rain-2"];
        for id in ["hollow-knight", "hollow-knight-silksong"] {
            let ids: Vec<&str> = catalog.themes[id]
                .options
                .iter()
                .map(|o| o.id.as_str())
                .collect();
            assert_eq!(ids.len(), 3, "{id}: {ids:?}");
            assert!(ids.contains(&"glow"), "{id}: {ids:?}");
        }
        let ftl: Vec<&str> = catalog.themes["ftl"]
            .options
            .iter()
            .map(|o| o.id.as_str())
            .collect();
        assert_eq!(ftl, ["background", "rooms"]);
        assert_eq!(ror2.game.as_deref(), Some("risk-of-rain-2"));
        assert_eq!(ror2.name, "Risk of Rain 2");
        assert_eq!(ror2.origin, ThemeOrigin::Builtin);
        for (id, css, _) in REGISTRY {
            let Some((toml, _)) = header_text(css) else {
                panic!("registry/themes/{id}.css has no @theme comment");
            };
            let header: Header = toml::from_str(&toml).unwrap();
            assert!(
                header.game.is_some(),
                "registry/themes/{id}.css has no game"
            );
            assert!(!RESERVED.contains(id), "{id} is a reserved name");
            assert!(
                !BUILTIN.iter().any(|(b, _)| b == id),
                "{id} is a built-in theme's name"
            );
        }
    }

    #[test]
    fn loads_layers_in_order() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let registry = root.join("registry");
        let user = root.join("user");
        std::fs::create_dir_all(&registry).unwrap();
        std::fs::create_dir_all(&user).unwrap();
        let header = |name: &str| format!("/* @theme\nname = \"{name}\" */");
        std::fs::write(registry.join("mine.css"), header("Registry")).unwrap();
        std::fs::write(registry.join("theirs.css"), header("Theirs")).unwrap();
        std::fs::write(user.join("mine.css"), header("User")).unwrap();
        std::fs::write(user.join("user.css"), header("Not a theme")).unwrap();
        std::fs::write(user.join("notes.txt"), "").unwrap();
        std::fs::create_dir_all(user.join("folder/img")).unwrap();
        std::fs::create_dir_all(user.join("not-a-theme")).unwrap();
        std::fs::write(
            user.join("folder/theme.css"),
            format!("{}\nbody{{background:url(img/a.png)}}", header("Folder")),
        )
        .unwrap();
        std::fs::write(user.join("folder/img/a.png"), "").unwrap();
        let dirs = [
            (ThemeOrigin::Registry, registry),
            (ThemeOrigin::User, user),
            (ThemeOrigin::User, root.join("missing")),
        ];
        let c = Catalog::load(&dirs, &no_games);
        assert!(c.problems.is_empty(), "{:?}", c.problems);
        assert_eq!(c.themes["mine"].name, "User");
        assert_eq!(c.themes["mine"].origin, ThemeOrigin::User);
        assert_eq!(c.themes["theirs"].origin, ThemeOrigin::Registry);
        assert!(!c.themes.contains_key("user") && !c.themes.contains_key("notes"));
        assert!(!c.themes.contains_key("not-a-theme"));
        let folder = &c.themes["folder"];
        assert_eq!(folder.name, "Folder");
        assert!(
            folder.css.contains("/1/folder/img/a.png?v="),
            "{}",
            folder.css
        );
    }

    #[test]
    fn reads_header_after_other_comments() {
        let css = "/* licence */\n:root{}\n/*\n * @theme\n * name = \"A\"\n * game = \"x\"\n * layer = true\n *\n * Line one\n * line two.\n *\n * Not this.\n */";
        let (toml, para) = header_text(css).unwrap();
        assert_eq!(toml, "name = \"A\"\ngame = \"x\"\nlayer = true");
        assert_eq!(para.as_deref(), Some("Line one line two."));
    }

    #[test]
    fn options_after_the_paragraph() {
        let css = "/*\n * @theme\n * name = \"Dusk\"\n *\n * Dark and quiet.\n * Very.\n *\n \
                   * [[option]]\n * id = \"dust\"\n * label = \"Dust\"\n * type = \"toggle\"\n *\n \
                   * [[option]]\n * id = \"glow\"\n * label = \"Glow\"\n * type = \"range\"\n \
                   * var = \"--glow\"\n * min = 0\n * max = 1\n * default = 1\n */";
        let mut c = catalog(&[("dusk", css)]);
        assert!(c.problems.is_empty(), "{:?}", c.problems);
        let dusk = &c.themes["dusk"];
        assert_eq!(dusk.description.as_deref(), Some("Dark and quiet. Very."));
        let ids: Vec<&str> = dusk.options.iter().map(|o| o.id.as_str()).collect();
        assert_eq!(ids, ["dust", "glow"]);

        let mut prefs = ThemePrefs::default();
        let saved: toml::Table = toml::from_str("dust = false").unwrap();
        prefs.options.insert("dusk".into(), saved);
        c.set_values(&prefs);
        let values = &c.themes["dusk"].values;
        assert_eq!(values["dust"], OptionValue::Bool(false));
        assert_eq!(values["glow"], OptionValue::Number(1.0));

        // Options straight after the TOML, with no paragraph.
        let css = "/* @theme\nname = \"Dusk\"\n\n[[option]]\nid = \"dust\"\nlabel = \"Dust\"\ntype = \"toggle\" */";
        let c = catalog(&[("dusk", css)]);
        assert!(c.problems.is_empty(), "{:?}", c.problems);
        assert_eq!(c.themes["dusk"].description, None);
        assert_eq!(c.themes["dusk"].options.len(), 1);

        let bad = "/* @theme\nname = \"Dusk\"\n\n[[option]]\nid = \"Dust\"\nlabel = \"Dust\"\ntype = \"toggle\" */";
        assert_eq!(catalog(&[("dusk", bad)]).problems.len(), 1);
    }

    #[test]
    fn unstarred_header() {
        let css = "/* @theme\n   name = \"B\"\n*/";
        assert_eq!(header_text(css).unwrap().0.trim(), "name = \"B\"");
        assert!(header_text("/* @themes are nice */").is_none());
    }

    #[test]
    fn headerless_files() {
        let c = catalog(&[("night-owl", ":root{}"), ("ror2", ":root{}")]);
        assert_eq!(c.themes["night-owl"].name, "Night owl");
        assert_eq!(c.themes["night-owl"].game, None);
        assert_eq!(c.themes["ror2"].game.as_deref(), Some("ror2"));
    }

    #[test]
    fn bad_header_is_a_problem() {
        let c = catalog(&[("bad", "/* @theme\nnmae = \"x\" */")]);
        assert!(!c.themes.contains_key("bad"));
        assert_eq!(c.problems.len(), 1);
    }

    #[test]
    fn user_file_replaces_builtin() {
        let c = catalog(&[("sorbet", "/* @theme\nname = \"Mine\" */")]);
        assert_eq!(c.themes["sorbet"].name, "Mine");
        assert_eq!(c.themes["sorbet"].origin, ThemeOrigin::User);
    }

    #[test]
    fn game_theme_replaces_picked_one() {
        let c = catalog(&[
            ("ror2", ":root{}"),
            (
                "valheim-extra",
                "/* @theme\ngame = \"valheim\"\nlayer = true */",
            ),
        ]);
        let prefs = ThemePrefs {
            theme: Some("sorbet".into()),
            ..ThemePrefs::default()
        };

        let r = c.resolve(&prefs, None, None);
        assert_eq!(r.global.unwrap().id, "sorbet");
        assert!(r.game.is_none());

        let r = c.resolve(&prefs, Some("ror2"), None);
        assert!(r.global.is_none());
        assert_eq!(r.game.unwrap().id, "ror2");

        let r = c.resolve(&prefs, Some("valheim"), None);
        assert_eq!(r.global.unwrap().id, "sorbet");
        assert_eq!(r.game.unwrap().id, "valheim-extra");

        let off = ThemePrefs {
            game_themes: GameThemes::Off,
            ..prefs
        };
        let r = c.resolve(&off, Some("ror2"), None);
        assert_eq!(r.global.unwrap().id, "sorbet");
        assert!(r.game.is_none());
    }

    fn accent() -> Accent {
        Accent::try_from("#ffd700".to_owned()).unwrap()
    }

    #[test]
    fn game_accent() {
        let c = catalog(&[("ror2", ":root{}")]);
        let a = accent();
        let prefs = |game_themes| ThemePrefs {
            theme: Some("sorbet".into()),
            game_themes,
            ..ThemePrefs::default()
        };
        let gold = Some(AccentColors {
            color: "#ffd700".into(),
            text: "#141413".into(),
        });

        // Under the game's theme, which comes on top.
        let r = c.resolve(&prefs(GameThemes::On), Some("ror2"), Some(&a));
        assert_eq!(r.game.unwrap().id, "ror2");
        assert_eq!(r.accent, gold);
        // Over the picked theme when the game has none.
        let r = c.resolve(&prefs(GameThemes::On), Some("valheim"), Some(&a));
        assert_eq!(r.global.unwrap().id, "sorbet");
        assert_eq!(r.accent, gold);

        let r = c.resolve(&prefs(GameThemes::Accent), Some("ror2"), Some(&a));
        assert_eq!(r.global.unwrap().id, "sorbet");
        assert!(r.game.is_none());
        assert_eq!(r.accent, gold);

        let r = c.resolve(&prefs(GameThemes::Off), Some("ror2"), Some(&a));
        assert!(r.game.is_none() && r.accent.is_none());

        // Not with no game open, whatever is passed.
        let r = c.resolve(&prefs(GameThemes::On), None, Some(&a));
        assert!(r.accent.is_none());
    }

    #[test]
    fn theme_picked_for_a_game() {
        let c = catalog(&[
            ("ror2", ":root{}"),
            ("ror2-alt", "/* @theme\ngame = \"ror2\"\nlayer = true */"),
            ("night", ""),
        ]);
        let a = accent();
        let with = |pick: &str, game_themes| ThemePrefs {
            theme: Some("sorbet".into()),
            game_themes,
            games: [("ror2".to_owned(), pick.to_owned())].into(),
            ..ThemePrefs::default()
        };
        let resolve = |pick, game_themes| {
            let r = c.resolve(&with(pick, game_themes), Some("ror2"), Some(&a));
            (
                r.global.map(|t| t.id.as_str()),
                r.game.map(|t| t.id.as_str()),
                r.accent.is_some(),
                r.problems.len(),
            )
        };

        // Another game theme, even with game themes off.
        assert_eq!(
            resolve("ror2-alt", GameThemes::Off),
            (Some("sorbet"), Some("ror2-alt"), true, 0)
        );
        // A theme for every game, in place of the picked one and the game's look.
        assert_eq!(
            resolve("night", GameThemes::On),
            (Some("night"), None, false, 0)
        );
        assert_eq!(
            resolve(NONE, GameThemes::On),
            (Some("sorbet"), None, false, 0)
        );
        assert_eq!(resolve(DEFAULT, GameThemes::On), (None, None, false, 0));
        // An unknown one is reported, and the game follows game_themes.
        assert_eq!(
            resolve("nope", GameThemes::On),
            (None, Some("ror2"), true, 1)
        );
        // Other games aren't affected.
        let r = c.resolve(&with("night", GameThemes::On), Some("valheim"), None);
        assert_eq!(r.global.unwrap().id, "sorbet");
    }

    #[test]
    fn game_theme_preference() {
        let c = catalog(&[
            ("b", "/* @theme\ngame = \"valheim\" */"),
            ("a", "/* @theme\ngame = \"valheim\" */"),
            ("valheim", ""),
        ]);
        assert_eq!(c.game_theme("valheim").unwrap().id, "valheim");
        let c = catalog(&[
            ("b", "/* @theme\ngame = \"valheim\" */"),
            ("a", "/* @theme\ngame = \"valheim\" */"),
        ]);
        assert_eq!(c.game_theme("valheim").unwrap().id, "a");
    }

    #[test]
    fn unknown_or_default_theme() {
        let c = catalog(&[]);
        let r = c.resolve(&ThemePrefs::default(), None, None);
        assert!(r.global.is_none() && r.problems.is_empty());
        let prefs = ThemePrefs {
            theme: Some("nope".into()),
            ..ThemePrefs::default()
        };
        let r = c.resolve(&prefs, None, None);
        assert!(r.global.is_none());
        assert_eq!(r.problems.len(), 1);
    }

    #[test]
    fn modes_in_use() {
        let c = catalog(&[
            (
                "dark-game",
                "/* @theme\ngame = \"ror2\"\nmodes = [\"dark\"]\nlayer = true */",
            ),
            (
                "light-game",
                "/* @theme\ngame = \"valheim\"\nmodes = [\"light\"]\nlayer = true */",
            ),
            ("any", ""),
            ("night", "/* @theme\nmodes = [\"dark\"] */"),
        ]);
        let pick = |theme: &str| ThemePrefs {
            theme: Some(theme.into()),
            ..ThemePrefs::default()
        };
        assert_eq!(
            c.resolve(&pick("sorbet"), None, None).modes(),
            [Mode::Light, Mode::Dark]
        );
        assert_eq!(c.resolve(&pick("any"), None, None).modes(), []);
        assert_eq!(
            c.resolve(&pick("sorbet"), Some("ror2"), None).modes(),
            [Mode::Dark]
        );
        // Night is dark only, so the light game theme wins.
        assert_eq!(
            c.resolve(&pick("night"), Some("valheim"), None).modes(),
            [Mode::Light]
        );
        assert_eq!(
            c.resolve(&pick("any"), Some("ror2"), None).modes(),
            [Mode::Dark]
        );
    }

    #[test]
    fn prefs_keep_unknown_keys() {
        let mut p: GuiPrefs = toml::from_str("later = 1\n[theme]\nsoon = \"x\"").unwrap();
        p.theme.mode = ModePref::Dark;
        let text = toml::to_string(&p).unwrap();
        let back: toml::Table = toml::from_str(&text).unwrap();
        assert_eq!(back["later"].as_integer(), Some(1));
        assert_eq!(back["theme"]["soon"].as_str(), Some("x"));
        assert_eq!(back["theme"]["mode"].as_str(), Some("dark"));
    }

    #[test]
    fn prefs_file() {
        let p: GuiPrefs =
            toml::from_str("[theme]\ntheme = \"sorbet\"\ngame_themes = \"off\"\nlater = 1")
                .unwrap();
        assert_eq!(p.theme.theme.as_deref(), Some("sorbet"));
        assert_eq!(p.theme.game_themes, GameThemes::Off);
        let p: GuiPrefs = toml::from_str("").unwrap();
        assert_eq!(p.theme.game_themes, GameThemes::On);
        assert_eq!(p.theme.mode, ModePref::System);
        let p: GuiPrefs =
            toml::from_str("[theme]\ngame_themes = \"accent\"\n[theme.games]\nror2 = \"none\"")
                .unwrap();
        assert_eq!(p.theme.game_themes, GameThemes::Accent);
        assert_eq!(p.theme.games["ror2"], NONE);
    }

    #[test]
    fn favorites_round_trip_beside_the_theme() {
        let mut p: GuiPrefs = toml::from_str("later = 1\n[theme]\nmode = \"dark\"").unwrap();
        assert!(p.favorites.is_empty());
        p.favorites.insert("valheim".into());
        p.favorites.insert("ror2".into());
        let text = toml::to_string(&p).unwrap();
        let back: GuiPrefs = toml::from_str(&text).unwrap();
        assert_eq!(
            back.favorites.iter().collect::<Vec<_>>(),
            ["ror2", "valheim"]
        );
        assert_eq!(back.theme.mode, ModePref::Dark);
        assert_eq!(back.rest["later"].as_integer(), Some(1));
    }
}
