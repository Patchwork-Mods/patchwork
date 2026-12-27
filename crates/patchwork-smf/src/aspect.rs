//! SMF 3's `.aspect.entity.json`: an aspect entity, which puts several
//! entities' factories (an ASET) and blueprints (an ASEB) together as one.
//!
//! The layout is the game's own, as its aspects have it: each resource
//! lists what it's made of as references (flag `0x1F`), and its data is
//! those references' indices as little-endian `u32`s. An ASET's references
//! are its resources' factories, then its own ASEB; an ASEB's are its
//! resources' blueprints.

use rpkg_rs::resource::runtime_resource_id::RuntimeResourceID;
use serde::Deserialize;

use crate::meta;
use crate::resource::{Header, Loaded};

/// How an aspect's resources reference what they're made of.
const REFERENCE: u8 = 0x1F;

#[derive(Deserialize)]
struct Aspect {
    factory: String,
    blueprint: String,
    resources: Vec<Part>,
}

#[derive(Deserialize)]
struct Part {
    factory: String,
    blueprint: String,
}

/// The ASET and ASEB an `.aspect.entity.json` describes, with their runtime
/// IDs.
pub fn build(json: &str) -> Result<[(u64, Loaded); 2], String> {
    let aspect: Aspect =
        serde_json::from_str(json.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
    if aspect.resources.is_empty() {
        return Err("the aspect has no `resources`".to_owned());
    }
    let factory = meta::parse_hash(&aspect.factory);
    let blueprint = meta::parse_hash(&aspect.blueprint);
    let factories = aspect
        .resources
        .iter()
        .map(|p| meta::parse_hash(&p.factory))
        .chain([blueprint]);
    let blueprints = aspect
        .resources
        .iter()
        .map(|p| meta::parse_hash(&p.blueprint));
    Ok([
        (u64::from(factory), resource("ASET", factories)),
        (u64::from(blueprint), resource("ASEB", blueprints)),
    ])
}

fn resource(resource_type: &str, parts: impl Iterator<Item = RuntimeResourceID>) -> Loaded {
    let references: Vec<_> = parts.map(|p| (p, REFERENCE)).collect();
    let data: Vec<u8> = (0..references.len() as u32)
        .flat_map(u32::to_le_bytes)
        .collect();
    Loaded {
        resource_type: resource_type.to_owned(),
        header: Header {
            references,
            compressed: false,
            scrambled: true,
            system_memory: u32::MAX,
            video_memory: u32::MAX,
        },
        data,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The example in SMF 3's docs, which is an aspect the game has
    /// (000E2C25C6D35151 and 0023EB4FBAD34FFC).
    #[test]
    fn the_docs_example_comes_out_as_the_game_has_it() {
        let json = r#"{
            "factory": "[assembly:/templates/aspectdummy.aspect]([assembly:/_glacier/geometry/mockup.wl2?/mockup_box_1x1x1_a.prim].entitytype,[modules:/zshadowlodaspect.class].entitytype).pc_entitytype",
            "blueprint": "[assembly:/templates/aspectdummy.aspect]([assembly:/templates/geometrytemplatestaticcoll.template?/geomentity01.entitytemplate].entitytype,[modules:/zshadowlodaspect.class].entitytype).pc_entityblueprint",
            "resources": [
                {
                    "factory": "[assembly:/_glacier/geometry/mockup.wl2?/mockup_box_1x1x1_a.prim].pc_entitytype",
                    "blueprint": "[assembly:/templates/geometrytemplatestaticcoll.template?/geomentity01.entitytemplate].pc_entityblueprint"
                },
                {
                    "factory": "[modules:/zshadowlodaspect.class].pc_entitytype",
                    "blueprint": "[modules:/zshadowlodaspect.class].pc_entityblueprint"
                }
            ]
        }"#;
        let [(aset_id, aset), (aseb_id, aseb)] = build(json).unwrap();
        let refs = |l: &Loaded| {
            l.header
                .references
                .iter()
                .map(|(r, f)| (u64::from(*r), *f))
                .collect::<Vec<_>>()
        };
        assert_eq!(aset_id, 0x000E_2C25_C6D3_5151);
        assert_eq!(aset.resource_type, "ASET");
        assert_eq!(aset.data, [0, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0]);
        assert_eq!(
            refs(&aset),
            [
                (0x00DC_5C26_0005_2BE0, 0x1F),
                (0x002F_1BE6_D351_96E4, 0x1F),
                (0x0023_EB4F_BAD3_4FFC, 0x1F)
            ]
        );
        assert_eq!(aseb_id, 0x0023_EB4F_BAD3_4FFC);
        assert_eq!(aseb.resource_type, "ASEB");
        assert_eq!(aseb.data, [0, 0, 0, 0, 1, 0, 0, 0]);
        assert_eq!(
            refs(&aseb),
            [(0x002E_141E_1B1C_6EFE, 0x1F), (0x0067_4C69_FA8B_558D, 0x1F)]
        );
        assert!(!aset.header.compressed && aset.header.scrambled);
        assert_eq!(aset.header.system_memory, u32::MAX);
    }

    #[test]
    fn an_aspect_of_nothing_is_an_error() {
        let e = build(r#"{ "factory": "a", "blueprint": "b", "resources": [] }"#).unwrap_err();
        assert!(e.contains("no `resources`"), "{e}");
    }
}
