//! Settings sent from one person to another: "I like this config, try
//! it". What's sent is data, not text: the game, and for each config file
//! (by where it's deployed) the settings sent and the mod they came from.
//! The person it's sent to looks at each beside their own and takes the
//! ones they want as theirs (see `Patchwork::look_at_sent` and
//! `Patchwork::take_sent`); nothing ties them to the sender afterwards.
//!
//! It's sent as a code anyone can paste: [`PREFIX`], then the JSON,
//! deflated and base64'd (URL-safe, no padding), so it survives being
//! pasted into a chat. [`SentSettings::decode`] finds it in whatever text
//! it was pasted with, and takes the line breaks a chat may put in it.
//! The sender can pick a shorter [`CodeStyle`] (emoji, or CJK characters)
//! instead of base64; the first character after the prefix says which, so
//! whoever it's sent to doesn't have to.

use std::io::{Read, Write};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use flate2::Compression;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use serde::{Deserialize, Serialize};

use crate::config::Edits;
use crate::deploy::Dest;
use crate::fix::Fix;
use crate::{Error, Result, tr};

mod style;

pub use style::CodeStyle;

/// What a code starts with.
pub const PREFIX: &str = "pw-settings:";

/// The newest format this build reads and writes. A code of a newer one
/// asks for patchwork to be updated, rather than taking only part of it.
pub const FORMAT: u32 = 1;

/// The longest a code's text can be decoded to, so a pasted code can't
/// fill memory.
const MAX_DECODED: u64 = 4 << 20;

/// Settings sent, for [`Patchwork::look_at_sent`](crate::Patchwork).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SentSettings {
    /// [`FORMAT`] when it was made.
    #[serde(rename = "v")]
    pub format: u32,
    /// The game they're for, by id.
    pub game: String,
    pub files: Vec<SentFile>,
    /// Who sent them, if they said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// What they said about them, if anything.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// One config file's settings, in [`SentSettings`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SentFile {
    /// Where it's deployed, which is how it's named.
    pub path: Dest,
    /// The mod its settings are for, if it's known, and its version where
    /// the sender had one locked: the recipient's may not have the same
    /// settings.
    #[serde(rename = "mod", default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    pub settings: Edits,
}

impl SentSettings {
    pub fn new(game: impl Into<String>) -> Self {
        Self {
            format: FORMAT,
            game: game.into(),
            files: Vec::new(),
            from: None,
            note: None,
        }
    }

    /// How many settings there are, in every file.
    pub fn count(&self) -> usize {
        self.files
            .iter()
            .flat_map(|f| f.settings.values())
            .map(|g| g.len())
            .sum()
    }

    /// Adds `settings` for the file at `path`, to the file's if it's
    /// there already. Files with nothing in them are left out.
    pub fn add(&mut self, file: SentFile) {
        if file.settings.values().all(|g| g.is_empty()) {
            return;
        }
        match self
            .files
            .iter_mut()
            .find(|f| crate::config::same_dest(&f.path, &file.path))
        {
            Some(f) => {
                for (group, values) in file.settings {
                    f.settings.entry(group).or_default().extend(values);
                }
            }
            None => self.files.push(file),
        }
    }

    /// The code for them: [`PREFIX`], then them compressed, in plain
    /// letters.
    pub fn encode(&self) -> String {
        self.encode_as(CodeStyle::Plain)
    }

    /// The code for them, written in `style`.
    pub fn encode_as(&self, style: CodeStyle) -> String {
        let json = serde_json::to_vec(self).expect("settings always serialize");
        let mut deflate = DeflateEncoder::new(Vec::new(), Compression::best());
        let bytes = deflate
            .write_all(&json)
            .and_then(|()| deflate.finish())
            .expect("writing to memory can't fail");
        let code = match style {
            CodeStyle::Plain => URL_SAFE_NO_PAD.encode(bytes),
            packed => packed.pack(&bytes),
        };
        format!("{PREFIX}{code}")
    }

    /// Whether `text` has a code in it.
    pub fn is_in(text: &str) -> bool {
        text.contains(PREFIX)
    }

    /// The settings in the code in `text`, which can have other text
    /// around it and line breaks in it.
    pub fn decode(text: &str) -> Result<Self> {
        let bad = || Error::invalid(tr!("sent-bad-code"));
        let start = text.find(PREFIX).ok_or_else(bad)? + PREFIX.len();
        let rest = text[start..].trim_start();
        let packed = rest.chars().next().and_then(CodeStyle::packed_from);
        let bytes = match packed {
            Some(style) => style.unpack(rest),
            None => Self::plain_bytes(rest).ok_or_else(bad)?,
        };
        let mut json = Vec::new();
        DeflateDecoder::new(bytes.as_slice())
            .take(MAX_DECODED)
            .read_to_end(&mut json)
            .map_err(|_| bad())?;
        // the format first, so a newer one asks for an update rather
        // than failing on what it doesn't know
        #[derive(Deserialize)]
        struct Format {
            v: u32,
        }
        let Format { v } = serde_json::from_slice(&json).map_err(|_| bad())?;
        if v > FORMAT {
            return Err(Error::blocked(
                tr!("sent-newer", found = v, supported = FORMAT),
                tr!("schema-title"),
                tr!("sent-newer-detail"),
                Fix::UpdatePatchwork,
            ));
        }
        serde_json::from_slice(&json).map_err(|_| bad())
    }

    /// The bytes of the plain (base64) code at the start of `text`.
    fn plain_bytes(text: &str) -> Option<Vec<u8>> {
        let code: String = text
            .chars()
            .skip_while(|c| c.is_whitespace())
            .take_while(|c| {
                c.is_ascii_alphanumeric() || matches!(c, '-' | '_') || c.is_whitespace()
            })
            .filter(|c| !c.is_whitespace())
            .collect();
        // Words after it ("have fun") can't be told from the code, but the
        // compressed data says where it ends, so what's after doesn't
        // matter as long as it decodes: a length base64 can't have, or
        // bits left over in its last letter, is dropped a letter at a time.
        (0..4)
            .filter_map(|less| code.len().checked_sub(less))
            .find_map(|len| URL_SAFE_NO_PAD.decode(&code.as_bytes()[..len]).ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::options::Value;

    fn sent() -> SentSettings {
        let mut sent = SentSettings::new("ror2");
        sent.add(SentFile {
            path: "BepInEx/config/ProperSave.cfg".parse().unwrap(),
            from: Some("ProperSave".into()),
            version: Some("2.9.0".into()),
            settings: Edits::from([(
                "Main".into(),
                [
                    ("AutoLoad".to_owned(), Value::Bool(true)),
                    ("MaxSaves".to_owned(), Value::Int(5)),
                ]
                .into(),
            )]),
        });
        sent.note = Some("try these".into());
        sent
    }

    #[test]
    fn codes_come_back_as_they_were() {
        let sent = sent();
        let code = sent.encode();
        assert!(code.starts_with(PREFIX));
        assert_eq!(SentSettings::decode(&code).unwrap(), sent);
        assert_eq!(sent.count(), 2);
    }

    #[test]
    fn codes_are_found_in_what_they_were_pasted_with() {
        let sent = sent();
        let code = sent.encode();
        // wrapped by a chat, with words around it
        let (a, b) = code.split_at(code.len() / 2);
        let pasted = format!("here you go:\n{a}\n{b}\n\nhave fun");
        assert_eq!(SentSettings::decode(&pasted).unwrap(), sent);
    }

    #[test]
    fn every_style_comes_back_and_is_shorter() {
        let sent = sent();
        let plain = sent.encode().chars().count();
        for style in CodeStyle::ALL {
            let code = sent.encode_as(style);
            assert!(code.starts_with(PREFIX));
            assert_eq!(SentSettings::decode(&code).unwrap(), sent, "{style}");
            if style != CodeStyle::Plain {
                assert!(code.chars().count() < plain, "{style}: {code}");
            }
        }
    }

    #[test]
    fn packed_codes_survive_what_chats_do_to_them() {
        let sent = sent();
        for style in [CodeStyle::Emoji, CodeStyle::Compact] {
            let code = sent.encode_as(style);
            let body = &code[PREFIX.len()..];
            // wrapped, a variation selector after every emoji, words and
            // an emoji of their own after it
            let mut mangled = format!("look {PREFIX} ");
            for (i, c) in body.chars().enumerate() {
                mangled.push(c);
                if style == CodeStyle::Emoji {
                    mangled.push('\u{FE0F}');
                }
                if i % 20 == 19 {
                    mangled.push('\n');
                }
            }
            mangled.push_str("\nhave fun 🎉");
            assert_eq!(SentSettings::decode(&mangled).unwrap(), sent, "{style}");
            // and one straight after it, with nothing between
            let after = format!("{code}🎉🎉");
            assert_eq!(SentSettings::decode(&after).unwrap(), sent, "{style}");
        }
    }

    #[test]
    fn bad_and_newer_codes_are_refused() {
        assert!(SentSettings::decode("no code here").is_err());
        assert!(SentSettings::decode("pw-settings:!!!").is_err());
        assert!(SentSettings::decode("pw-settings:aGVsbG8").is_err());
        assert!(SentSettings::decode("pw-settings:⌚⌛⏩").is_err());
        assert!(SentSettings::decode("pw-settings:一二三四").is_err());
        let mut newer = sent();
        newer.format = FORMAT + 1;
        let e = SentSettings::decode(&newer.encode()).unwrap_err();
        assert_eq!(e.fix(), Some(Fix::UpdatePatchwork));
    }

    #[test]
    fn files_are_merged_and_empty_ones_left_out() {
        let mut sent = sent();
        sent.add(SentFile {
            path: "bepinex/config/propersave.cfg".parse().unwrap(),
            from: None,
            version: None,
            settings: Edits::from([("Main".into(), [("Slots".to_owned(), Value::Int(3))].into())]),
        });
        sent.add(SentFile {
            path: "other.cfg".parse().unwrap(),
            from: None,
            version: None,
            settings: Edits::from([("Main".into(), Default::default())]),
        });
        assert_eq!(sent.files.len(), 1);
        assert_eq!(sent.count(), 3);
    }
}
