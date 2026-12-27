//! RPKG Tool's resource metadata: the `.meta` (binary) or `.meta.json` file
//! that can sit next to a raw resource in a mod, giving its references and
//! how it's stored.

use rpkg_rs::resource::runtime_resource_id::RuntimeResourceID;
use serde::Deserialize;

use super::resource::Header;

#[derive(Debug, Clone, PartialEq)]
pub struct Meta {
    pub resource_type: String,
    pub compressed: bool,
    pub scrambled: bool,
    /// Referenced resources and their flags, in order.
    pub references: Vec<(RuntimeResourceID, u8)>,
    /// The memory the original needed and its size, to scale for the
    /// resource; without them, it needs as much as its size.
    memory: Option<(u32, u32)>,
    pub size_in_video_memory: u32,
}

const HEADER_LEN: usize = 44;
const SCRAMBLED: u32 = 0x8000_0000;
const COMPRESSED_SIZE: u32 = 0x3FFF_FFFF;

/// Reference flags: no particular language, not acquired at runtime, and
/// the type in the top two bits.
const INSTALL: u8 = 0x1F;
const NORMAL: u8 = 0x5F;
const WEAK: u8 = 0x9F;
const STREAMED: u8 = 0xDF;
/// The low five bits of a reference's flags: its language, all set for
/// none in particular.
const NO_LANGUAGE: u8 = 0x1F;

impl Meta {
    pub fn from_binary(bytes: &[u8]) -> Result<Self, String> {
        let u32_at = |at: usize| -> Result<u32, String> {
            let b = bytes.get(at..at + 4).ok_or("meta file is truncated")?;
            Ok(u32::from_le_bytes(b.try_into().unwrap()))
        };
        if bytes.len() < HEADER_LEN {
            return Err("meta file is truncated".to_owned());
        }
        let size = u32_at(16)?;
        let resource_type = String::from_utf8_lossy(&bytes[20..24]).into_owned();
        let table_size = u32_at(24)?;
        let mut references = Vec::new();
        if table_size != 0 {
            let count = (u32_at(HEADER_LEN)? & COMPRESSED_SIZE) as usize;
            let flags = HEADER_LEN + 4;
            let hashes = flags + count;
            let end = hashes + count * 8;
            if bytes.len() < end {
                return Err("meta file's reference table is truncated".to_owned());
            }
            for i in 0..count {
                let at = hashes + i * 8;
                let hash = u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
                references.push((RuntimeResourceID::from(hash), bytes[flags + i]));
            }
        }
        Ok(Self {
            resource_type,
            compressed: size & COMPRESSED_SIZE != 0,
            scrambled: size & SCRAMBLED != 0,
            references,
            memory: Some((u32_at(36)?, u32_at(32)?)),
            size_in_video_memory: u32_at(40)?,
        })
    }

    pub fn from_json(text: &str) -> Result<Self, String> {
        #[derive(Deserialize)]
        struct Json {
            hash_size: u32,
            hash_resource_type: String,
            #[serde(default)]
            hash_reference_data: Vec<JsonReference>,
            hash_size_final: u32,
            hash_size_in_memory: u32,
            hash_size_in_video_memory: u32,
        }
        #[derive(Deserialize)]
        struct JsonReference {
            hash: String,
            flag: String,
        }

        let json: Json = serde_json::from_str(text).map_err(|e| e.to_string())?;
        let references = json
            .hash_reference_data
            .iter()
            .map(|r| {
                let flag = u8::from_str_radix(&r.flag, 16)
                    .map_err(|_| format!("`{}` isn't a reference flag", r.flag))?;
                Ok((parse_hash(&r.hash), flag))
            })
            .collect::<Result<_, String>>()?;
        Ok(Self {
            resource_type: json.hash_resource_type,
            compressed: json.hash_size & COMPRESSED_SIZE != 0,
            scrambled: json.hash_size & SCRAMBLED != 0,
            references,
            memory: Some((json.hash_size_in_memory, json.hash_size_final)),
            size_in_video_memory: json.hash_size_in_video_memory,
        })
    }

    /// SMF 3's `.metadata.json`, which gives a raw resource's runtime ID
    /// (which its file needn't be named after), type and references, and
    /// whether it's compressed. It says nothing else of how the resource's
    /// stored, so it's stored as RPKG Tool stores a raw resource without a
    /// meta file.
    ///
    /// A reference written as just its ID is an install dependency, as
    /// the game's own references from a PRIM to its BORG are; one written
    /// as `{ id, type }` is of the type given, and for the `language`
    /// given, if any (as a DLGE's voice lines are).
    pub fn from_metadata(text: &str) -> Result<(RuntimeResourceID, Self), String> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Json {
            id: String,
            #[serde(rename = "type")]
            resource_type: String,
            #[serde(default)]
            references: Vec<Reference>,
            compressed: Option<bool>,
        }
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Reference {
            Id(String),
            Typed(Typed),
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Typed {
            id: String,
            #[serde(rename = "type")]
            kind: Kind,
            language: Option<String>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "lowercase")]
        enum Kind {
            Install,
            Normal,
            Weak,
            Streamed,
        }

        let json: Json = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| {
            format!("{e} (a reference is an ID, or {{ id, type, language }} with type install, normal, weak or streamed)")
        })?;
        let references = json
            .references
            .into_iter()
            .map(|r| match r {
                Reference::Id(id) => Ok((parse_hash(&id), INSTALL)),
                Reference::Typed(Typed { id, kind, language }) => {
                    let kind = match kind {
                        Kind::Install => INSTALL,
                        Kind::Normal => NORMAL,
                        Kind::Weak => WEAK,
                        Kind::Streamed => STREAMED,
                    };
                    let language = match language {
                        Some(l) => super::locr::language(&l)
                            .ok_or_else(|| format!("`{l}` isn't one of the game's languages"))?
                            as u8,
                        None => NO_LANGUAGE,
                    };
                    Ok((parse_hash(&id), kind & !NO_LANGUAGE | language))
                }
            })
            .collect::<Result<_, String>>()?;
        let meta = Self {
            resource_type: json.resource_type.to_ascii_uppercase(),
            compressed: json.compressed.unwrap_or(true),
            scrambled: true,
            references,
            memory: None,
            size_in_video_memory: u32::MAX,
        };
        Ok((parse_hash(&json.id), meta))
    }

    /// The memory a resource of `size` bytes needs, scaled from what the
    /// meta says the original needed.
    pub fn system_memory(&self, size: u32) -> u32 {
        match self.memory {
            Some((memory, original)) => super::resource::scale_memory(memory, original, size),
            None => size,
        }
    }

    /// The archive entry header for the resource, with `size` bytes of data.
    pub fn header(&self, size: u32) -> Header {
        Header {
            references: self.references.clone(),
            compressed: self.compressed,
            scrambled: self.scrambled,
            system_memory: self.system_memory(size),
            video_memory: self.size_in_video_memory,
        }
    }
}

/// A runtime ID written as 16 hex digits, or as the resource path it's the
/// hash of. GlacierKit (and so SMF 3) writes IDs it thinks of as
/// platform-agnostic as `0x` and 14 digits, which on PC are tagged `01`.
pub fn parse_hash(s: &str) -> RuntimeResourceID {
    if let Some(digits) = s.strip_prefix("0x").filter(|d| d.len() == 14)
        && let Ok(hash) = u64::from_str_radix(digits, 16)
    {
        return RuntimeResourceID::from(hash | 1 << 56);
    }
    match u64::from_str_radix(s, 16) {
        Ok(hash) if s.len() == 16 => RuntimeResourceID::from(hash),
        _ => RuntimeResourceID::from_raw_string(&s.to_lowercase()),
    }
}

/// Parses a runtime ID that has to be written as hex, e.g. in a file name.
pub fn parse_hex_hash(s: &str) -> Option<RuntimeResourceID> {
    (s.len() == 16)
        .then(|| u64::from_str_radix(s, 16).ok())
        .flatten()
        .map(RuntimeResourceID::from)
}
