//! Telling a mod's own version apart from what's written around it.
//!
//! Mods often put the game version and mod loader they're for in their
//! version, in no set order: `1.18.4+1.21.1-fabric`,
//! `mc1.21.1-0.15.4-fabric`, `fabric-0.92.2+1.20.1`, `1.21.1-21.1.77`.
//! Some, like CurseForge's, are a whole title or file name:
//! `[NeoForge 1.21.1] Sodium 0.6.0`, `jei-1.21.1-neoforge-19.21.0.247.jar`.
//! [`split`] leaves out a file extension, cuts the text at `+`, `-`, `_`,
//! spaces, brackets and commas and sorts the pieces into the mod's version,
//! its pre-release, the game versions and the tags (loaders and the like),
//! going by [`Hints`] about what those could be; the mod's and game's names
//! and words like `for` are left out. Without hints it still finds the
//! version in most of them, but can't say what the rest is.

use crate::compat::GameVersions;
use crate::game::{EnvDefs, GameDef};

/// What [`split`] goes by besides the text: what the version's game
/// versions and tags could be.
#[derive(Debug, Clone, Default)]
pub struct Hints {
    /// Game versions it could name, like the ones its source says it works
    /// with and the profile's. A number that one of these matches is taken
    /// for a game version, unless it's the only number there is.
    pub game_versions: Vec<GameVersions>,
    /// Words that say what it's for rather than which version it is, like
    /// mod loaders. Matched ignoring case.
    pub tags: Vec<String>,
    /// Words of the mod's and game's names, which say nothing about the
    /// version, as [`Hints::with_names`] puts them.
    pub names: Vec<String>,
}

impl Hints {
    /// The choices of `game`'s `[env]` axes (mod loaders, platforms, ...)
    /// as tags.
    pub fn for_game(game: &GameDef) -> Self {
        let tags = game
            .env
            .iter()
            .filter(|(id, _)| *id != EnvDefs::VERSION)
            .flat_map(|(_, axis)| axis.choices.iter().cloned())
            .collect();
        Self {
            game_versions: Vec::new(),
            tags,
            names: Vec::new(),
        }
        .with_names([game.name.as_str(), game.id.as_str()])
    }

    /// These, also leaving out `names` (the mod's name, its id, ...): each
    /// word of them, and each run together, so `Xaero's Minimap` covers
    /// `xaerosminimap` too. Words that are numbers aren't left out, since
    /// those could be versions, but aren't taken for the version if
    /// another number could be.
    pub fn with_names<'a>(mut self, names: impl IntoIterator<Item = &'a str>) -> Self {
        for name in names {
            let words = name.split(|c: char| c.is_whitespace() || "-_/:+,.()[]".contains(c));
            let whole = std::iter::once(name);
            for word in words.chain(whole).map(squash) {
                if !word.is_empty() && !self.names.contains(&word) {
                    self.names.push(word);
                }
            }
        }
        self
    }

    /// These, also taking `versions` for game versions.
    pub fn with_game_versions(mut self, versions: impl IntoIterator<Item = GameVersions>) -> Self {
        self.game_versions.extend(versions);
        self
    }

    fn is_game_version(&self, number: &str) -> bool {
        self.game_versions
            .iter()
            .any(|v| v.matches(number) == Some(true))
    }

    fn is_tag(&self, word: &str) -> bool {
        self.tags.iter().any(|t| t.eq_ignore_ascii_case(word))
    }

    /// Whether `word` is part of a name, or a word like `for`.
    fn is_name(&self, word: &str) -> bool {
        let word = squash(word);
        word.bytes().any(|b| b.is_ascii_alphabetic())
            && (FILLER.contains(&word.as_str()) || self.names.contains(&word))
    }

    /// Whether `number` is a name, like the mod `2048`'s.
    fn is_name_number(&self, number: &str) -> bool {
        self.names.iter().any(|n| n == number)
    }
}

/// `word` lowercased with only its letters and digits, as names are
/// matched: `Xaero's` is `xaeros`.
fn squash(word: &str) -> String {
    word.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Words around versions that say nothing about them, as [`squash`]ed.
const FILLER: [&str; 7] = ["for", "mc", "with", "and", "by", "version", "ver"];

/// Extensions of files whose names are used as versions.
const EXTENSIONS: [&str; 7] = [".jar", ".zip", ".7z", ".rar", ".pak", ".mrpack", ".litemod"];

/// `text` without a file extension from [`EXTENSIONS`].
fn strip_extension(text: &str) -> &str {
    EXTENSIONS
        .iter()
        .find_map(|ext| {
            let cut = text.len().checked_sub(ext.len())?;
            (text.is_char_boundary(cut) && text[cut..].eq_ignore_ascii_case(ext))
                .then(|| &text[..cut])
        })
        .unwrap_or(text)
}

/// A version string's pieces, from [`split`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Parts {
    /// The mod's own version, as written but for a leading `v`. `None` if
    /// there's no number that could be it.
    pub version: Option<String>,
    /// Its pre-release, like `beta.2`, `rc-1` or `alpha0.3.0`.
    pub pre: Option<String>,
    /// Game versions it names, as written but for a prefix like `mc`.
    pub game: Vec<String>,
    /// [`Hints::tags`] it names, as written.
    pub tags: Vec<String>,
    /// Whatever else there is, in order.
    pub rest: Vec<String>,
}

impl Parts {
    /// The version and pre-release, as `1.2.0-beta.2`; `None` without a
    /// version.
    pub fn short(&self) -> Option<String> {
        let version = self.version.as_deref()?;
        Some(match &self.pre {
            Some(pre) => format!("{version}-{pre}"),
            None => version.to_owned(),
        })
    }
}

/// Words a pre-release starts with.
const PRE_WORDS: [&str; 9] = [
    "alpha", "beta", "rc", "pre", "preview", "snapshot", "dev", "nightly", "test",
];

/// Sorts `text`'s pieces into a [`Parts`]; see the module's docs.
pub fn split(text: &str, hints: &Hints) -> Parts {
    let pieces = pieces(strip_extension(text.trim()));
    let mut parts = Parts::default();
    // numbers that could be the version: (piece, number, after a `+`)
    let mut numbers: Vec<(usize, &str, bool)> = Vec::new();
    let mut kinds = vec![Kind::Rest; pieces.len()];
    let mut i = 0;
    while i < pieces.len() {
        let piece = &pieces[i];
        let word = piece.text;
        if word.is_empty() || hints.is_name(word) {
            // `Fabric API` is a mod's name before it's a loader
            kinds[i] = Kind::Name;
        } else if hints.is_tag(word) {
            kinds[i] = Kind::Tag;
        } else if is_wildcard(word) {
            kinds[i] = Kind::Game(word);
        } else if parts.pre.is_none() && is_pre(word) {
            // `rc-1`: the number after it is part of it
            let next = pieces.get(i + 1).filter(|n| {
                n.sep == '-' && !n.text.is_empty() && n.text.bytes().all(|b| b.is_ascii_digit())
            });
            parts.pre = Some(match next {
                Some(n) => format!("{word}-{}", n.text),
                None => word.to_owned(),
            });
            kinds[i] = Kind::Pre;
            if next.is_some() {
                i += 1;
                kinds[i] = Kind::Pre;
            }
        } else if let Some(number) = plain_number(word) {
            numbers.push((i, number, piece.after_plus));
        } else if let Some(number) = prefixed_number(word)
            && hints.is_game_version(number)
        {
            kinds[i] = Kind::Game(number);
        }
        i += 1;
    }

    // The version is the first number that isn't a game version or a name,
    // or else the first number; others are game versions if they can be.
    let other = |n: &str| !hints.is_game_version(n) && !hints.is_name_number(n);
    let version = match numbers.as_slice() {
        [] => None,
        [only] => Some(only.0),
        _ => numbers
            .iter()
            .find(|(_, n, after_plus)| !after_plus && other(n))
            .or_else(|| numbers.iter().find(|(_, n, _)| other(n)))
            .or(numbers.first())
            .map(|(i, ..)| *i),
    };
    for &(i, number, _) in &numbers {
        kinds[i] = if Some(i) == version {
            Kind::Version(number)
        } else if hints.is_game_version(number) {
            Kind::Game(number)
        } else {
            Kind::Rest
        };
    }

    for (piece, kind) in pieces.iter().zip(kinds) {
        match kind {
            Kind::Version(number) => parts.version = Some(number.to_owned()),
            Kind::Pre | Kind::Name => {}
            Kind::Game(game) if parts.game.iter().any(|g| g == game) => {}
            Kind::Game(game) => parts.game.push(game.to_owned()),
            Kind::Tag => parts.tags.push(piece.text.to_owned()),
            Kind::Rest => parts.rest.push(piece.text.to_owned()),
        }
    }
    parts
}

#[derive(Debug, Clone, Copy)]
enum Kind<'a> {
    Version(&'a str),
    Pre,
    Game(&'a str),
    Tag,
    /// Part of a name, or filler.
    Name,
    Rest,
}

struct Piece<'a> {
    text: &'a str,
    /// What came before it, or `' '` for the first.
    sep: char,
    /// Whether there was a `+` before it, which starts build metadata.
    after_plus: bool,
}

fn pieces(text: &str) -> Vec<Piece<'_>> {
    let mut pieces = Vec::new();
    let (mut start, mut sep, mut after_plus) = (0, ' ', false);
    for (i, c) in text.char_indices() {
        if matches!(c, '+' | '-' | '_' | ',' | '[' | ']' | '(' | ')') || c.is_whitespace() {
            pieces.push(Piece {
                text: &text[start..i],
                sep,
                after_plus,
            });
            start = i + c.len_utf8();
            sep = c;
            after_plus |= c == '+';
        }
    }
    pieces.push(Piece {
        text: &text[start..],
        sep,
        after_plus,
    });
    pieces
}

/// `1.2.3` or `v1.2.3` as `1.2.3`. A dotted one can end in a letter, as
/// in `0.5.1f` or `0.5.1.f`.
fn plain_number(word: &str) -> Option<&str> {
    let number = word.strip_prefix(['v', 'V']).unwrap_or(word);
    let digits = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
    let parts: Vec<&str> = number.split('.').collect();
    let (last, init) = parts.split_last()?;
    let lettered = match last.as_bytes() {
        // not `x`, which is a wildcard
        [l] => l.is_ascii_lowercase() && *l != b'x' && init.len() >= 2,
        [.., l] => l.is_ascii_lowercase() && digits(&last[..last.len() - 1]),
        [] => false,
    };
    let ok = init.iter().all(|p| digits(p)) && (digits(last) || (!init.is_empty() && lettered));
    ok.then_some(number)
}

/// The number in `mc1.21.1`: one after a word.
fn prefixed_number(word: &str) -> Option<&str> {
    let start = word.find(|c: char| c.is_ascii_digit())?;
    let prefix = &word[..start];
    let letters = !prefix.is_empty() && prefix.chars().all(|c| c.is_ascii_alphabetic());
    letters.then(|| plain_number(&word[start..])).flatten()
}

/// `1.20.x` or `1.20.*`: game versions, since a mod's own never look like
/// that.
fn is_wildcard(word: &str) -> bool {
    word.strip_suffix(".x")
        .or_else(|| word.strip_suffix(".X"))
        .or_else(|| word.strip_suffix(".*"))
        .and_then(plain_number)
        .is_some()
}

/// `beta`, `beta2`, `beta.2`, `alpha0.3.0`, `rc`, ...
fn is_pre(word: &str) -> bool {
    let end = word
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(word.len());
    let (letters, after) = word.split_at(end);
    PRE_WORDS.iter().any(|w| w.eq_ignore_ascii_case(letters))
        && (after.is_empty() || after.starts_with(|c: char| c.is_ascii_digit() || c == '.'))
}
