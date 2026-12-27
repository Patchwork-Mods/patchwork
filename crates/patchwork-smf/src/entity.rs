//! Entities, which the game stores as a pair of resources: a TEMP (the
//! factory: sub-entities' properties) and a TBLU (the blueprint: their names,
//! hierarchy and connections). Mods give them as QuickEntity JSON, either a
//! whole entity (`.entity.json`) or a patch to one of the game's
//! (`.entity.patch.json`).
//!
//! Like SMF, QuickEntity does the converting and patching, in one of two
//! versions: 3.1 (patch version 6), which mods made for SMF 2 use, and 3.2
//! (patch version 7), which mods made for SMF 3 use. Each refuses the other's
//! entities and patches, so an entity patched by both kinds of mod goes
//! through the game's binary form between them.
//!
//! On the way between QuickEntity 3.1 and the game's binary form, each
//! resource goes through the JSON form ResourceLib uses, which both
//! glacier-bin1's and QuickEntity's types read and write. QuickEntity 3.2
//! reads and writes glacier-bin1's types itself.

use std::collections::HashMap;
use std::sync::LazyLock;

use glacier_bin1::game::h3::{STemplateEntityBlueprint, STemplateEntityFactory, VARIANT_TYPES};
use glacier_commons::metadata::{
    ReferenceFlags, ResourceMetadata, ResourceReference, ResourceType, RuntimeID,
};
use hitman_commons::resourcelib::{EntityBlueprint, EntityFactory};
use hitman_commons::rpkg_tool::RpkgResourceMeta;
use rpkg_rs::resource::runtime_resource_id::RuntimeResourceID;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::cache::Built;
use super::json;
use super::meta::Meta;
use super::resource::{Header, Loaded, scale_memory};

// QuickEntity 3.1, for mods made for SMF 2, and 3.2, for mods made for SMF 3.
use quickentity_32 as qn32;
use quickentity_rs as qn31;

/// A QuickEntity format version patchwork can read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Version {
    /// QuickEntity 3.1, patch version 6.
    V31,
    /// QuickEntity 3.2, patch version 7.
    V32,
}

/// The QuickEntity versions entities can be in; SMF upgrades older ones
/// with older versions of QuickEntity, which patchwork doesn't have.
const ENTITY_VERSIONS: [(f64, Version); 2] = [(3.1, Version::V31), (3.2, Version::V32)];
/// Likewise for patches.
const PATCH_VERSIONS: [(u64, Version); 2] = [(6, Version::V31), (7, Version::V32)];

/// An entity in QuickEntity's form.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum Entity {
    V31(qn31::qn_structs::Entity),
    V32(qn32::entity::Entity),
}

impl Entity {
    pub fn version(&self) -> Version {
        match self {
            Self::V31(_) => Version::V31,
            Self::V32(_) => Version::V32,
        }
    }
}

/// A patch to an entity, in QuickEntity's form.
#[derive(Debug)]
pub enum Patch {
    V31(qn31::patch_structs::Patch),
    V32(qn32::patch::Patch),
}

impl Patch {
    pub fn version(&self) -> Version {
        match self {
            Self::V31(_) => Version::V31,
            Self::V32(_) => Version::V32,
        }
    }

    /// The runtime ID of the TEMP it patches.
    pub fn factory(&self) -> u64 {
        match self {
            Self::V31(patch) => u64::from(super::meta::parse_hash(&patch.factory_hash)),
            Self::V32(patch) => u64::from(patch.factory),
        }
    }

    /// The runtime ID of the TBLU it patches.
    pub fn blueprint(&self) -> u64 {
        match self {
            Self::V31(patch) => u64::from(super::meta::parse_hash(&patch.blueprint_hash)),
            Self::V32(patch) => u64::from(patch.blueprint),
        }
    }
}

pub fn parse_entity(data: &[u8]) -> Result<Entity, String> {
    let value = json::parse(data)?;
    let version = match value.get("quickEntityVersion").and_then(Value::as_f64) {
        Some(found) => ENTITY_VERSIONS
            .iter()
            // As f32, which QuickEntity 3.2 keeps it in and writes out as
            // 3.200000047683716.
            .find(|(known, _)| *known as f32 == found as f32)
            .map(|(_, version)| *version)
            .ok_or_else(|| {
                format!("it's for QuickEntity {found}, and patchwork only supports 3.1 and 3.2")
            })?,
        None => return Err("it has no quickEntityVersion".to_owned()),
    };
    Ok(match version {
        Version::V31 => Entity::V31(from_value(value)?),
        Version::V32 => Entity::V32(from_value(value)?),
    })
}

pub fn parse_patch(data: &[u8]) -> Result<Patch, String> {
    let value = json::parse(data)?;
    let version = match value.get("patchVersion").and_then(Value::as_u64) {
        Some(found) => PATCH_VERSIONS
            .iter()
            .find(|(known, _)| *known == found)
            .map(|(_, version)| *version)
            .ok_or_else(|| {
                format!("it's patch version {found}, and patchwork only supports 6 and 7")
            })?,
        None => return Err("it has no patchVersion".to_owned()),
    };
    Ok(match version {
        Version::V31 => Patch::V31(from_value(value)?),
        Version::V32 => Patch::V32(from_value(value)?),
    })
}

/// An entity's two resources, by runtime ID.
pub struct Resources {
    pub factory: (u64, Loaded),
    pub blueprint: (u64, Loaded),
    /// Enum values the game has no name for, written as 0 instead.
    pub unknown: Vec<UnknownName>,
}

/// An enum value given by a name the game's type doesn't have. ResourceLib,
/// which SMF 2 builds entities with, quietly writes these as 0; patchwork
/// does the same for QuickEntity 3.1 entities, but says so.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct UnknownName {
    /// The enum, such as `EActorVoiceVariation`.
    pub enum_type: String,
    pub name: String,
    /// What 0 is called, if anything (`eAVV_Undefined`).
    pub zero: Option<String>,
}

impl Resources {
    pub fn into_built(self) -> Built {
        Built {
            resources: vec![self.factory, self.blueprint],
            unknown: self.unknown,
        }
    }
}

/// Builds the game's resources for an entity.
pub fn generate(entity: &Entity) -> Result<Resources, String> {
    match entity {
        Entity::V31(entity) => generate_31(entity),
        Entity::V32(entity) => generate_32(entity),
    }
}

fn generate_31(entity: &qn31::qn_structs::Entity) -> Result<Resources, String> {
    let (factory, factory_meta, blueprint, blueprint_meta) =
        qn31::convert_to_rt(entity).map_err(|e| format!("{e:#}"))?;
    let mut unknown = Vec::new();
    let factory: STemplateEntityFactory = convert_lenient(&factory, &mut unknown)?;
    let blueprint: STemplateEntityBlueprint = convert_lenient(&blueprint, &mut unknown)?;
    unknown.sort();
    unknown.dedup();
    let factory =
        glacier_bin1::serialize(&factory).map_err(|e| format!("couldn't write the TEMP: {e}"))?;
    let blueprint =
        glacier_bin1::serialize(&blueprint).map_err(|e| format!("couldn't write the TBLU: {e}"))?;
    Ok(Resources {
        factory: loaded(&factory_meta, factory)?,
        blueprint: loaded(&blueprint_meta, blueprint)?,
        unknown,
    })
}

fn generate_32(entity: &qn32::entity::Entity) -> Result<Resources, String> {
    use glacier_bin1::game::h3;
    let (factory, factory_meta, blueprint, blueprint_meta): (
        h3::STemplateEntityFactory,
        ResourceMetadata,
        h3::STemplateEntityBlueprint,
        ResourceMetadata,
    ) = entity.to_game().map_err(|e| format!("{e:#}"))?;
    let factory =
        glacier_bin1::serialize(&factory).map_err(|e| format!("couldn't write the TEMP: {e}"))?;
    let blueprint =
        glacier_bin1::serialize(&blueprint).map_err(|e| format!("couldn't write the TBLU: {e}"))?;
    Ok(Resources {
        factory: loaded_32(&factory_meta, factory)?,
        blueprint: loaded_32(&blueprint_meta, blueprint)?,
        unknown: Vec::new(),
    })
}

/// Reads an entity, in the given QuickEntity version, from the game's
/// resources for it.
pub fn decode(
    version: Version,
    factory: (u64, &Loaded),
    blueprint: (u64, &Loaded),
) -> Result<Entity, String> {
    match version {
        Version::V31 => decode_31(factory, blueprint).map(Entity::V31),
        Version::V32 => decode_32(factory, blueprint).map(Entity::V32),
    }
}

fn decode_31(
    factory: (u64, &Loaded),
    blueprint: (u64, &Loaded),
) -> Result<qn31::qn_structs::Entity, String> {
    let factory_meta = rpkg_meta(factory.0, factory.1)?;
    let blueprint_meta = rpkg_meta(blueprint.0, blueprint.1)?;
    let factory: STemplateEntityFactory = glacier_bin1::deserialize(&factory.1.data)
        .map_err(|e| format!("couldn't read the TEMP: {e}"))?;
    let blueprint: STemplateEntityBlueprint = glacier_bin1::deserialize(&blueprint.1.data)
        .map_err(|e| format!("couldn't read the TBLU: {e}"))?;
    let factory: EntityFactory = convert(&factory)?;
    let blueprint: EntityBlueprint = convert(&blueprint)?;
    // Lossless, as SMF converts entities to patch them, so nothing a patch
    // doesn't touch changes.
    qn31::convert_to_qn(&factory, &factory_meta, &blueprint, &blueprint_meta, true)
        .map_err(|e| format!("{e:#}"))
}

fn decode_32(
    factory: (u64, &Loaded),
    blueprint: (u64, &Loaded),
) -> Result<qn32::entity::Entity, String> {
    use glacier_bin1::game::h3;
    let factory_meta = metadata_32(factory.0, factory.1)?;
    let blueprint_meta = metadata_32(blueprint.0, blueprint.1)?;
    let factory: h3::STemplateEntityFactory = glacier_bin1::deserialize(&factory.1.data)
        .map_err(|e| format!("couldn't read the TEMP: {e}"))?;
    let blueprint: h3::STemplateEntityBlueprint = glacier_bin1::deserialize(&blueprint.1.data)
        .map_err(|e| format!("couldn't read the TBLU: {e}"))?;
    // Lossless, as for 3.1.
    qn32::entity::Entity::from_game(&factory, &factory_meta, &blueprint, &blueprint_meta, true)
        .map_err(|e| format!("{e:#}"))
}

/// Applies a patch the way SMF does: permissively, so operations on things
/// that aren't there are skipped rather than failing. An entity in the other
/// QuickEntity version is converted to the patch's first, through the game's
/// form; enum names that turns into 0 are added to `unknown`.
pub fn apply(
    entity: &mut Entity,
    patch: Patch,
    unknown: &mut Vec<UnknownName>,
) -> Result<(), String> {
    if entity.version() != patch.version() {
        let built = generate(entity)?;
        unknown.extend(built.unknown);
        *entity = decode(
            patch.version(),
            (built.factory.0, &built.factory.1),
            (built.blueprint.0, &built.blueprint.1),
        )?;
    }
    match (entity, patch) {
        (Entity::V31(entity), Patch::V31(patch)) => {
            qn31::apply_patch(entity, patch, true).map_err(|e| format!("{e:#}"))
        }
        // QuickEntity 3.2 is always permissive; what 3.1 skipped quietly it
        // reports as diagnostics, which SMF shows mod authors rather than
        // users, so they're dropped.
        (Entity::V32(entity), Patch::V32(patch)) => qn32::apply_patch(entity, patch, |_| {})
            .map(|_| ())
            .map_err(|e| format!("{e:#}")),
        _ => unreachable!("converted to the patch's version above"),
    }
}

/// Converts between types that share a JSON form.
fn convert<T: Serialize, U: DeserializeOwned>(value: &T) -> Result<U, String> {
    let value = serde_json::to_value(value).map_err(|e| e.to_string())?;
    from_value(value)
}

/// [`convert`], with enum names the game doesn't have written as 0, as
/// ResourceLib does, and noted in `unknown`.
fn convert_lenient<T: Serialize, U: DeserializeOwned>(
    value: &T,
    unknown: &mut Vec<UnknownName>,
) -> Result<U, String> {
    let mut value = serde_json::to_value(value).map_err(|e| e.to_string())?;
    zero_unknown_names(&mut value, unknown);
    from_value(value)
}

/// The variants of one of the game's enums, such as `EActorSoundDefs`, as
/// `(name, value)`.
pub fn enum_variants(enum_type: &str) -> Option<&'static [(&'static str, i64)]> {
    ENUMS.get(enum_type).map(Vec::as_slice)
}

/// The variants of each enum the game has, by its type name, as
/// `(name, value)`.
static ENUMS: LazyLock<HashMap<&'static str, Vec<(&'static str, i64)>>> = LazyLock::new(|| {
    VARIANT_TYPES
        .values()
        .filter_map(|(type_id, _, variants)| {
            let variants = variants.as_ref()?;
            Some((
                *type_id,
                variants
                    .iter()
                    .map(|(_, name, value)| (*name, *value))
                    .collect(),
            ))
        })
        .collect()
});

/// Rewrites every enum value in a resource's JSON (a `ZVariant`, as
/// `{"$type", "$val"}`, holding an enum or a `TArray` of one) that names a
/// variant its enum doesn't have to 0. Enums inside a variant's struct
/// fields are left alone, and still fail if they're wrong.
fn zero_unknown_names(value: &mut Value, unknown: &mut Vec<UnknownName>) {
    match value {
        Value::Array(items) => {
            for item in items {
                zero_unknown_names(item, unknown);
            }
        }
        Value::Object(fields) => {
            let enum_type = fields.get("$type").and_then(Value::as_str).map(|ty| {
                ty.strip_prefix("TArray<")
                    .and_then(|ty| ty.strip_suffix('>'))
                    .unwrap_or(ty)
                    .to_owned()
            });
            let variants = enum_type.as_deref().and_then(|ty| ENUMS.get(ty));
            if let (Some(enum_type), Some(variants), Some(val)) =
                (enum_type.as_deref(), variants, fields.get_mut("$val"))
            {
                let vals = match val {
                    Value::Array(items) => items.iter_mut().collect(),
                    one => vec![one],
                };
                for val in vals {
                    let Some(name) = val.as_str() else { continue };
                    if variants.iter().any(|(known, _)| *known == name) {
                        continue;
                    }
                    unknown.push(UnknownName {
                        enum_type: enum_type.to_owned(),
                        name: name.to_owned(),
                        zero: variants
                            .iter()
                            .find(|(_, value)| *value == 0)
                            .map(|(zero, _)| (*zero).to_owned()),
                    });
                    *val = Value::from(0);
                }
                return;
            }
            for field in fields.values_mut() {
                zero_unknown_names(field, unknown);
            }
        }
        _ => {}
    }
}

fn from_value<T: DeserializeOwned>(value: Value) -> Result<T, String> {
    serde_path_to_error::deserialize(value).map_err(|e| match e.path().to_string().as_str() {
        "." => e.inner().to_string(),
        path => format!("{path}: {}", e.inner()),
    })
}

/// A resource with the header QuickEntity's meta for it gives, which is
/// what SMF packs.
fn loaded(meta: &RpkgResourceMeta, data: Vec<u8>) -> Result<(u64, Loaded), String> {
    let hash = meta.hash_value.as_u64();
    let text = serde_json::to_string(meta).map_err(|e| e.to_string())?;
    let meta = Meta::from_json(&text)?;
    let header = meta.header(data.len() as u32);
    Ok((
        hash,
        Loaded {
            resource_type: meta.resource_type,
            data,
            header,
        },
    ))
}

/// What QuickEntity needs to know of a resource's header: its references,
/// since the entity refers to them by index.
fn rpkg_meta(hash: u64, loaded: &Loaded) -> Result<RpkgResourceMeta, String> {
    let Header { references, .. } = &loaded.header;
    let references: Vec<_> = references
        .iter()
        .map(|(rrid, flag)| {
            json!({ "hash": format!("{:016X}", u64::from(*rrid)), "flag": format!("{flag:02X}") })
        })
        .collect();
    from_value(json!({
        "hash_value": format!("{hash:016X}"),
        "hash_offset": 0,
        "hash_size": 0,
        "hash_resource_type": loaded.resource_type,
        "hash_reference_table_size": 0,
        "hash_reference_table_dummy": 0,
        "hash_size_final": 0,
        "hash_size_in_memory": 0,
        "hash_size_in_video_memory": 0,
        "hash_reference_data": references,
    }))
}

/// The memory needs QuickEntity 3.1 gives every TEMP and TBLU it builds, as
/// `(size_in_memory, size_final)`; a built resource's are scaled from them.
/// 3.2 gives none, so its entities get the same.
const QN_MEMORY: (u32, u32) = (1525, 2377);

/// [`loaded`] for QuickEntity 3.2's metadata.
fn loaded_32(meta: &ResourceMetadata, data: Vec<u8>) -> Result<(u64, Loaded), String> {
    let references = meta
        .references
        .iter()
        .map(|reference| {
            let flag = reference.flags.as_modern(&[]).ok_or_else(|| {
                format!(
                    "reference to {} has a language, which entities can't",
                    reference.id
                )
            })?;
            Ok((RuntimeResourceID::from(u64::from(reference.id)), flag))
        })
        .collect::<Result<_, String>>()?;
    let size = data.len() as u32;
    Ok((
        u64::from(meta.id),
        Loaded {
            resource_type: meta.resource_type.to_string(),
            header: Header {
                references,
                compressed: meta.compressed,
                scrambled: meta.scrambled,
                system_memory: scale_memory(QN_MEMORY.0, QN_MEMORY.1, size),
                video_memory: u32::MAX,
            },
            data,
        },
    ))
}

/// [`rpkg_meta`] for QuickEntity 3.2.
fn metadata_32(hash: u64, loaded: &Loaded) -> Result<ResourceMetadata, String> {
    let id = |hash: u64| RuntimeID::try_from(hash).map_err(|e| format!("{hash:016X}: {e}"));
    let references = loaded
        .header
        .references
        .iter()
        .map(|(rrid, flag)| {
            Ok(ResourceReference {
                id: id(u64::from(*rrid))?,
                flags: ReferenceFlags::from_modern(*flag, &[]).ok_or_else(|| {
                    format!(
                        "reference to {:016X} has a language, which entities can't",
                        u64::from(*rrid)
                    )
                })?,
            })
        })
        .collect::<Result<_, String>>()?;
    Ok(ResourceMetadata {
        id: id(hash)?,
        resource_type: ResourceType::try_from(loaded.resource_type.as_str())
            .map_err(|e| e.to_string())?,
        compressed: loaded.header.compressed,
        scrambled: loaded.header.scrambled,
        references,
    })
}
