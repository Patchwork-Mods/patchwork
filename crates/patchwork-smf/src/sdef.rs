//! Sound definitions (SDEF): which dialogue event (DLGE) an actor says for
//! each of the game's sound slots (its `EActorSoundDefs` enum). SMF 3 mods
//! give them as `.sounddefs.json`, replacing the SDEF, or
//! `.sounddefs.patch.json`, setting some slots of the current one; both are
//! `{ "id": <SDEF>, "definitions": { <slot name>: <DLGE> or null } }`.
//!
//! The format is worked out from the game's SDEFs and mods' (SMF 2 mods
//! ship raw ones next to GlacierKit's JSON of them): a `u32` count, then for
//! each slot in order its value and the index of its DLGE among the
//! resource's references, or `u32::MAX` for none. Every slot has an entry,
//! and each slot with a DLGE has a reference of its own (flag `0x5F`), in
//! slot order, so a DLGE several slots use is referenced more than once.

use rpkg_rs::resource::runtime_resource_id::RuntimeResourceID;
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::entity;
use crate::meta;

/// How an SDEF references its DLGEs.
pub const REFERENCE: u8 = 0x5F;
const SLOTS: &str = "EActorSoundDefs";
const NONE: u32 = u32::MAX;

/// An SDEF's DLGE for each slot, by slot value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoundDefs(Vec<Option<RuntimeResourceID>>);

/// A `.sounddefs.json` or `.sounddefs.patch.json`.
#[derive(Deserialize)]
pub struct Definitions {
    pub id: String,
    definitions: Map<String, Value>,
}

impl Definitions {
    pub fn parse(json: &str) -> Result<Self, String> {
        serde_json::from_str(json.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())
    }

    /// Each slot named, by value, with its DLGE or none.
    fn slots(&self) -> Result<Vec<(usize, Option<RuntimeResourceID>)>, String> {
        let variants = slot_names()?;
        self.definitions
            .iter()
            .map(|(name, dlge)| {
                let slot = variants
                    .iter()
                    .find(|(n, _)| *n == name)
                    .map(|(_, v)| *v as usize)
                    .ok_or_else(|| format!("`{name}` isn't a sound slot the game has"))?;
                let dlge = match dlge {
                    Value::Null => None,
                    Value::String(s) if s.is_empty() => None,
                    Value::String(s) => Some(meta::parse_hash(s)),
                    _ => return Err(format!("`{name}` isn't a DLGE or null")),
                };
                Ok((slot, dlge))
            })
            .collect()
    }
}

fn slot_names() -> Result<&'static [(&'static str, i64)], String> {
    entity::enum_variants(SLOTS).ok_or_else(|| format!("the game's {SLOTS} isn't known"))
}

impl SoundDefs {
    /// A whole SDEF from a `.sounddefs.json`: the slots it names, and no
    /// sound for the rest.
    pub fn from_definitions(definitions: &Definitions) -> Result<Self, String> {
        let count = slot_names()?.len();
        let mut defs = Self(vec![None; count]);
        defs.patch(definitions)?;
        Ok(defs)
    }

    /// Sets the slots a `.sounddefs.patch.json` names.
    pub fn patch(&mut self, definitions: &Definitions) -> Result<(), String> {
        for (slot, dlge) in definitions.slots()? {
            if slot >= self.0.len() {
                self.0.resize(slot + 1, None);
            }
            self.0[slot] = dlge;
        }
        Ok(())
    }

    /// Reads an SDEF, given its references.
    pub fn parse(data: &[u8], references: &[RuntimeResourceID]) -> Result<Self, String> {
        let u32_at = |at: usize| {
            data.get(at..at + 4)
                .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
                .ok_or("the SDEF is truncated")
        };
        let count = u32_at(0)? as usize;
        if data.len() != 4 + count * 8 {
            return Err(format!(
                "the SDEF is {} bytes, not the {} its {count} slots take",
                data.len(),
                4 + count * 8
            ));
        }
        let mut slots = vec![None; count];
        for i in 0..count {
            let slot = u32_at(4 + i * 8)? as usize;
            let index = u32_at(8 + i * 8)?;
            let entry = slots
                .get_mut(slot)
                .ok_or_else(|| format!("the SDEF has a slot {slot} out of order"))?;
            if index != NONE {
                *entry = Some(*references.get(index as usize).ok_or_else(|| {
                    format!("the SDEF's slot {slot} has a reference it hasn't got")
                })?);
            }
        }
        Ok(Self(slots))
    }

    /// The SDEF's data and references.
    pub fn serialize(&self) -> (Vec<u8>, Vec<(RuntimeResourceID, u8)>) {
        let mut data = Vec::with_capacity(4 + self.0.len() * 8);
        let mut references = Vec::new();
        data.extend((self.0.len() as u32).to_le_bytes());
        for (slot, dlge) in self.0.iter().enumerate() {
            data.extend((slot as u32).to_le_bytes());
            let index = match dlge {
                Some(dlge) => {
                    references.push((*dlge, REFERENCE));
                    references.len() as u32 - 1
                }
                None => NONE,
            };
            data.extend(index.to_le_bytes());
        }
        (data, references)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rrid(h: u64) -> RuntimeResourceID {
        RuntimeResourceID::from(h)
    }

    #[test]
    fn sdefs_round_trip() {
        let refs = [rrid(0xA1), rrid(0xA2), rrid(0xA1)];
        let mut data = 4u32.to_le_bytes().to_vec();
        for (slot, index) in [(0, NONE), (1, 0), (2, 1), (3, 2)] {
            data.extend(u32::to_le_bytes(slot));
            data.extend(u32::to_le_bytes(index));
        }
        let defs = SoundDefs::parse(&data, &refs).unwrap();
        let (again, references) = defs.serialize();
        assert_eq!(again, data);
        assert_eq!(
            references,
            refs.iter().map(|r| (*r, REFERENCE)).collect::<Vec<_>>()
        );
        assert!(SoundDefs::parse(&data[..10], &refs).is_err());
    }

    #[test]
    fn definitions_set_slots_by_name() {
        let whole = Definitions::parse(
            r#"{ "id": "x", "definitions": { "_NoSound": null, "Dth_Fll": "00A0000000000001" } }"#,
        )
        .unwrap();
        let mut defs = SoundDefs::from_definitions(&whole).unwrap();
        assert_eq!(defs.0.len(), 425);
        assert_eq!(defs.0[2], Some(rrid(0x00A0_0000_0000_0001)));

        let patch = Definitions::parse(
            r#"{ "id": "x", "definitions": { "Dth_Fll": null, "Gen_SocialAck": "00A0000000000002" } }"#,
        )
        .unwrap();
        defs.patch(&patch).unwrap();
        assert_eq!(defs.0[2], None);
        assert_eq!(defs.0[424], Some(rrid(0x00A0_0000_0000_0002)));
        let (data, references) = defs.serialize();
        assert_eq!(data.len(), 4 + 425 * 8);
        assert_eq!(references, [(rrid(0x00A0_0000_0000_0002), REFERENCE)]);

        let bad = Definitions::parse(r#"{ "id": "x", "definitions": { "Nope": null } }"#).unwrap();
        let e = SoundDefs::from_definitions(&bad).unwrap_err();
        assert!(e.contains("`Nope` isn't a sound slot"), "{e}");
    }
}
