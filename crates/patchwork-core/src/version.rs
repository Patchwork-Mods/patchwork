//! Reading and ordering version strings, for mods' versions and games'
//! alike. Every source orders its versions with [`compare`] unless it knows
//! better, and game version ranges ([`crate::compat::GameVersions`]) match
//! with it too, so `v1.2`, `release-1.2` and `1.2.0` mean the same
//! everywhere.
//!
//! What it understands, loosely after semver:
//!
//! - dotted numbers, any count of them, missing ones counting as zero:
//!   `1.2` is `1.2.0`, and `1.10` is after `1.9`;
//! - a `v` in front (`v1.2`), or a word and a separator (`release-1.2`,
//!   `version 1.2`), which is left out;
//! - a pre-release after a `-` that starts with a letter, like
//!   `1.2.0-beta.2` or `26.2-rc-1`, which comes before the release itself;
//! - build metadata after a `+`, which is left out.
//!
//! Versions with more around them, like `mc1.21.1-0.15.4-fabric`, are
//! ordered by the version [`split`] finds in them, as long as what's around
//! it is the same in both. Anything else, like `5.2SE` or `24w14a`, can't
//! be ordered, though two of them can still be equal.

use std::cmp::Ordering;

mod split;

pub use split::{Hints, Parts, split};

/// A version [`parse`] understood.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    /// The dotted numbers, as written (trailing zeros kept).
    pub numbers: Vec<u64>,
    /// The pre-release's parts, split at dots and dashes: `beta.2` is
    /// `["beta", "2"]`. Empty for a release.
    pub pre: Vec<String>,
}

/// Reads `text` as a version, or `None` if it isn't one this module knows
/// how to order.
pub fn parse(text: &str) -> Option<Version> {
    let text = strip_prefix(text.trim());
    let text = text.split_once('+').map_or(text, |(v, _build)| v);
    let (core, pre) = match text.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (text, None),
    };
    let numbers = core
        .split('.')
        .map(|part| {
            let digits = !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
            digits.then(|| part.parse::<u64>().ok()).flatten()
        })
        .collect::<Option<Vec<_>>>()?;
    let pre = match pre {
        None => Vec::new(),
        // `1.21-0.8` is more often a game version and then a mod version than
        // a pre-release, so only words count
        Some(pre) if pre.starts_with(|c: char| c.is_ascii_alphabetic()) => {
            let parts: Vec<String> = pre.split(['.', '-']).map(str::to_owned).collect();
            if parts.iter().any(String::is_empty) {
                return None;
            }
            parts
        }
        Some(_) => return None,
    };
    Some(Version { numbers, pre })
}

/// Leaves out `v` in `v1.2`, or a word and its separator in `release-1.2`.
fn strip_prefix(text: &str) -> &str {
    let Some(start) = text.find(|c: char| c.is_ascii_digit()) else {
        return text;
    };
    let prefix = &text[..start];
    let word = prefix.trim_end_matches(['-', '_', ' ', '.']);
    let separated = word.len() < prefix.len();
    let plain_word = word.chars().all(|c| c.is_ascii_alphabetic());
    if prefix.eq_ignore_ascii_case("v") || (separated && plain_word && !word.is_empty()) {
        &text[start..]
    } else {
        text
    }
}

/// Orders two versions. Ones that are the same text (ignoring case) are
/// equal even if they can't be read; otherwise `None` if either can't be.
pub fn compare(a: &str, b: &str) -> Option<Ordering> {
    if a.trim().eq_ignore_ascii_case(b.trim()) {
        return Some(Ordering::Equal);
    }
    if let (Some(a), Some(b)) = (parse(a), parse(b)) {
        return Some(a.cmp(&b));
    }
    compare_split(a, b)
}

/// Orders `mc1.21-0.8` and `mc1.21-0.9` by the versions [`split`] finds in
/// them, if what's around those is the same. `None` if it isn't, or if
/// they're the same version with different things around them (`0.8` for
/// two versions of the game), which aren't before or after each other.
fn compare_split(a: &str, b: &str) -> Option<Ordering> {
    let hints = Hints::default();
    let (a, b) = (split(a, &hints), split(b, &hints));
    let around = |p: &Parts| {
        let all = p.game.iter().chain(&p.tags).chain(&p.rest);
        all.map(|s| s.to_ascii_lowercase()).collect::<Vec<_>>()
    };
    if around(&a) != around(&b) {
        return None;
    }
    let ord = parse(&a.short()?)?.cmp(&parse(&b.short()?)?);
    ord.is_ne().then_some(ord)
}

impl Version {
    /// Whether this starts with `prefix`'s numbers, as in a `1.6.*` range.
    pub fn starts_with(&self, prefix: &[u64]) -> bool {
        prefix
            .iter()
            .enumerate()
            .all(|(i, n)| self.numbers.get(i).unwrap_or(&0) == n)
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        let len = self.numbers.len().max(other.numbers.len());
        for i in 0..len {
            let ord = self
                .numbers
                .get(i)
                .unwrap_or(&0)
                .cmp(other.numbers.get(i).unwrap_or(&0));
            if ord.is_ne() {
                return ord;
            }
        }
        match (self.pre.is_empty(), other.pre.is_empty()) {
            (true, true) => Ordering::Equal,
            (true, false) => Ordering::Greater,
            (false, true) => Ordering::Less,
            (false, false) => compare_pre(&self.pre, &other.pre),
        }
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Semver's pre-release order: numbers by value and before words, words
/// alphabetically (ignoring case), and a shorter list first if it's the
/// start of the other.
fn compare_pre(a: &[String], b: &[String]) -> Ordering {
    for (x, y) in a.iter().zip(b) {
        let ord = match (x.parse::<u64>(), y.parse::<u64>()) {
            (Ok(x), Ok(y)) => x.cmp(&y),
            (Ok(_), Err(_)) => Ordering::Less,
            (Err(_), Ok(_)) => Ordering::Greater,
            (Err(_), Err(_)) => x.to_ascii_lowercase().cmp(&y.to_ascii_lowercase()),
        };
        if ord.is_ne() {
            return ord;
        }
    }
    a.len().cmp(&b.len())
}

#[cfg(test)]
mod tests;
