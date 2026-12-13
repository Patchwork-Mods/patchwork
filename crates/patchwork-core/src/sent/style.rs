//! How a code's bytes are written as text. Plain codes are base64; the
//! others pack more bits into each character, so they're shorter to look
//! at, though not always in bytes: an emoji is four in UTF-8, and some
//! apps count one as two characters.
//!
//! The alphabets are part of the format: a code made with one has to read
//! the same in every build after it, so they mustn't change.
//!
//! - **Emoji**: 1024 emoji, 10 bits each. Only ones that are a single code
//!   point shown as an emoji without a variation selector, from Emoji 12.0
//!   (2019) or before, so they're in every current font and nothing a
//!   chat does to them (adding `U+FE0F`) changes which they are. The list
//!   is `emoji.txt`, taken from Unicode's `emoji-data.txt`:
//!   `Emoji_Presentation`, not `Emoji_Component` or `Emoji_Modifier`, the
//!   oldest 1024 in code point order.
//! - **Compact**: 16384 CJK ideographs from `U+4E00`, 14 bits each. They're
//!   all from Unicode 1.1, in fonts on every system that shows Chinese or
//!   Japanese, and normalizing (NFC or NFKC) leaves them alone.

use std::collections::HashMap;
use std::fmt;
use std::str::FromStr;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

/// How a code is written.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CodeStyle {
    /// Letters, digits, `-` and `_` (base64): safe anywhere.
    #[default]
    Plain,
    /// Emoji, 40% shorter.
    Emoji,
    /// CJK characters, 57% shorter.
    Compact,
}

impl CodeStyle {
    pub const ALL: [CodeStyle; 3] = [CodeStyle::Plain, CodeStyle::Emoji, CodeStyle::Compact];

    pub fn name(self) -> &'static str {
        match self {
            CodeStyle::Plain => "plain",
            CodeStyle::Emoji => "emoji",
            CodeStyle::Compact => "compact",
        }
    }

    /// The style of the code starting at `c`, if it's one of the packed
    /// ones (a plain code is anything else).
    pub(super) fn packed_from(c: char) -> Option<Self> {
        if emoji().index.contains_key(&c) {
            Some(CodeStyle::Emoji)
        } else if compact_value(c).is_some() {
            Some(CodeStyle::Compact)
        } else {
            None
        }
    }

    /// How many bits a character holds, for a packed style.
    fn bits(self) -> u32 {
        match self {
            CodeStyle::Plain => 6,
            CodeStyle::Emoji => 10,
            CodeStyle::Compact => 14,
        }
    }

    fn symbol(self, value: u32) -> char {
        match self {
            CodeStyle::Emoji => emoji().chars[value as usize],
            CodeStyle::Compact => char::from_u32(COMPACT_START + value).expect("in the CJK block"),
            CodeStyle::Plain => unreachable!("plain codes are base64"),
        }
    }

    fn value(self, c: char) -> Option<u32> {
        match self {
            CodeStyle::Emoji => emoji().index.get(&c).map(|&v| u32::from(v)),
            CodeStyle::Compact => compact_value(c),
            CodeStyle::Plain => None,
        }
    }

    /// `bytes` written in this packed style. The last character is padded
    /// with zero bits, which [`unpack`](Self::unpack) may read back as a
    /// zero byte after the data; deflate's own end marker makes that
    /// harmless.
    pub(super) fn pack(self, bytes: &[u8]) -> String {
        let k = self.bits();
        let mask = (1u64 << k) - 1;
        let (mut buf, mut bits) = (0u64, 0u32);
        let mut out = String::new();
        for &b in bytes {
            buf = (buf << 8) | u64::from(b);
            bits += 8;
            while bits >= k {
                bits -= k;
                out.push(self.symbol(((buf >> bits) & mask) as u32));
            }
            buf &= (1 << bits) - 1;
        }
        if bits > 0 {
            out.push(self.symbol(((buf << (k - bits)) & mask) as u32));
        }
        out
    }

    /// The bytes in `text`, written in this packed style: its characters
    /// up to the first that isn't one, skipping line breaks a chat may
    /// have put in and the variation selectors it may have put after
    /// emoji.
    pub(super) fn unpack(self, text: &str) -> Vec<u8> {
        let k = self.bits();
        let (mut buf, mut bits) = (0u64, 0u32);
        let mut out = Vec::new();
        for c in text.chars() {
            let v = match self.value(c) {
                Some(v) => v,
                None if c.is_whitespace() || matches!(c, '\u{FE0E}' | '\u{FE0F}') => continue,
                None => break,
            };
            buf = (buf << k) | u64::from(v);
            bits += k;
            while bits >= 8 {
                bits -= 8;
                out.push((buf >> bits) as u8);
            }
            buf &= (1 << bits) - 1;
        }
        out
    }
}

impl fmt::Display for CodeStyle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for CodeStyle {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|style| style.name().eq_ignore_ascii_case(s.trim()))
            .ok_or_else(|| format!("no code style `{s}`: it's plain, emoji or compact"))
    }
}

const COMPACT_START: u32 = 0x4E00;

fn compact_value(c: char) -> Option<u32> {
    let v = u32::from(c).checked_sub(COMPACT_START)?;
    (v < 1 << 14).then_some(v)
}

struct Emoji {
    chars: Vec<char>,
    index: HashMap<char, u16>,
}

fn emoji() -> &'static Emoji {
    static EMOJI: OnceLock<Emoji> = OnceLock::new();
    EMOJI.get_or_init(|| {
        let chars: Vec<char> = include_str!("emoji.txt")
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        let index = chars
            .iter()
            .enumerate()
            .map(|(i, &c)| (c, i as u16))
            .collect();
        Emoji { chars, index }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_emoji_are_1024_single_ones() {
        let e = emoji();
        assert_eq!(e.chars.len(), 1024);
        assert_eq!(e.index.len(), 1024, "no emoji twice");
        // single code points, sorted, none a variation selector, a
        // component (skin tones, regional indicators) or ASCII
        assert!(e.chars.windows(2).all(|w| w[0] < w[1]));
        assert!(e.chars.iter().all(|&c| u32::from(c) > 0x2000));
        assert!(
            !e.chars
                .iter()
                .any(|c| ('\u{1F1E6}'..='\u{1F1FF}').contains(c))
        );
        assert!(
            !e.chars
                .iter()
                .any(|c| ('\u{1F3FB}'..='\u{1F3FF}').contains(c))
        );
        // a few that pin the order: changing the file breaks every code
        assert_eq!(e.chars[0], '⌚');
        assert_eq!(e.chars[64], '🆒');
        assert_eq!(e.chars[1023], '🧿');
    }

    #[test]
    fn packed_bytes_come_back() {
        for style in [CodeStyle::Emoji, CodeStyle::Compact] {
            for len in 0..40 {
                let bytes: Vec<u8> = (0..len).map(|i| (i * 37 + 11) as u8).collect();
                let text = style.pack(&bytes);
                let back = style.unpack(&text);
                // at most one padding byte, and it's zero
                assert_eq!(&back[..len], &bytes[..], "{style} {len}");
                assert!(back.len() - len <= 1 && back[len..].iter().all(|&b| b == 0));
                assert_eq!(
                    text.chars().count(),
                    (len * 8).div_ceil(style.bits() as usize)
                );
            }
        }
    }

    #[test]
    fn styles_parse() {
        for style in CodeStyle::ALL {
            assert_eq!(style.name().parse::<CodeStyle>(), Ok(style));
        }
        assert_eq!(" Emoji ".parse::<CodeStyle>(), Ok(CodeStyle::Emoji));
        assert!("base65536".parse::<CodeStyle>().is_err());
    }
}
