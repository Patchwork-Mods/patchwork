//! Converting entities in a helper process (see
//! [`patchwork_core::worker`]). glacier-bin1 keeps every value it reads in
//! a table that never empties (`VARIANT_POOL`), so converting in the main
//! process ran it out of memory over a long deploy: 2.4 GB of it after nine
//! of the Community Patch's entities. Each conversion has a helper of its
//! own, and the table goes when the helper does. Textures don't use
//! glacier-bin1, so they're converted in the main process.

use patchwork_core::cancel::Cancel;
use patchwork_core::worker::{self, Worker};

use super::cache::{self, Kept, Reader, put_bytes};
use super::entity;
use super::resource::Loaded;

/// The worker frontends serve, through `patchwork_builtin::workers`.
pub const WORKER: Worker = Worker {
    name: "smf-convert",
    run: serve,
};

/// A conversion that reads or writes entities with glacier-bin1.
pub enum Job {
    /// A whole entity, from its QuickEntity JSON.
    Entity(Vec<u8>),
    /// Patches applied in order to an entity's TEMP and TBLU (with their
    /// hashes): each as the file it's from, for messages, and its contents.
    Patch {
        factory: (u64, Loaded),
        blueprint: (u64, Loaded),
        patches: Vec<(String, Vec<u8>)>,
    },
}

const ENTITY: u8 = 0;
const PATCH: u8 = 1;

impl Job {
    /// Does the job in a helper process, or in this one where there are no
    /// helpers (as in tests). Calling it off with `cancel` kills the
    /// helper.
    pub fn run(self, cancel: &Cancel) -> Result<Kept, String> {
        match worker::run(WORKER.name, &self.encode(), cancel) {
            Some(Ok(bytes)) => cache::decode(&bytes).ok_or_else(|| {
                "a helper process gave back a conversion that couldn't be read".to_owned()
            }),
            Some(Err(e)) => Err(e),
            None => self.make(),
        }
    }

    fn make(self) -> Result<Kept, String> {
        let built = match self {
            Job::Entity(data) => {
                let entity = entity::parse_entity(&data)?;
                entity::generate(&entity)?.into_built()
            }
            Job::Patch {
                factory,
                blueprint,
                patches,
            } => patch(factory, blueprint, patches)?.into_built(),
        };
        built.pack()
    }

    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        match self {
            Job::Entity(data) => {
                out.push(ENTITY);
                put_bytes(&mut out, data);
            }
            Job::Patch {
                factory,
                blueprint,
                patches,
            } => {
                out.push(PATCH);
                for (hash, loaded) in [factory, blueprint] {
                    out.extend_from_slice(&hash.to_le_bytes());
                    put_bytes(&mut out, loaded.resource_type.as_bytes());
                    out.extend_from_slice(&cache::header(&loaded.header));
                    put_bytes(&mut out, &loaded.data);
                }
                out.extend_from_slice(&(patches.len() as u32).to_le_bytes());
                for (file, source) in patches {
                    put_bytes(&mut out, file.as_bytes());
                    put_bytes(&mut out, source);
                }
            }
        }
        out
    }

    fn decode(bytes: &[u8]) -> Option<Job> {
        let (&kind, rest) = bytes.split_first()?;
        let mut r = Reader(rest);
        let job = match kind {
            ENTITY => Job::Entity(r.bytes()?.to_vec()),
            PATCH => {
                let mut resource = || {
                    let hash = r.u64()?;
                    let resource_type = r.string()?;
                    let header = r.header()?;
                    let data = r.bytes()?.to_vec();
                    Some((
                        hash,
                        Loaded {
                            resource_type,
                            data,
                            header,
                        },
                    ))
                };
                let (factory, blueprint) = (resource()?, resource()?);
                let patches = (0..r.u32()?)
                    .map(|_| Some((r.string()?, r.bytes()?.to_vec())))
                    .collect::<Option<_>>()?;
                Job::Patch {
                    factory,
                    blueprint,
                    patches,
                }
            }
            _ => return None,
        };
        r.0.is_empty().then_some(job)
    }
}

/// What a helper does with a job.
fn serve(input: Vec<u8>) -> Result<Vec<u8>, String> {
    let job = Job::decode(&input).ok_or("the job couldn't be read")?;
    drop(input);
    job.make().map(|kept| cache::encode(&kept))
}

/// Applies a group of patches to the same entity, given its resources.
fn patch(
    (factory_hash, factory): (u64, Loaded),
    (blueprint_hash, blueprint): (u64, Loaded),
    patches: Vec<(String, Vec<u8>)>,
) -> Result<entity::Resources, String> {
    let patches = patches
        .into_iter()
        .map(|(file, source)| {
            let patch = entity::parse_patch(&source).map_err(|e| format!("{file}: {e}"))?;
            Ok((file, patch))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let Some((first_file, first)) = patches.first() else {
        return Err("no patches to apply".to_owned());
    };
    let first_file = first_file.clone();
    // Read in the first patch's QuickEntity version; a later patch in the
    // other converts it again (see entity::apply).
    let mut entity = entity::decode(
        first.version(),
        (factory_hash, &factory),
        (blueprint_hash, &blueprint),
    )
    .map_err(|e| format!("{first_file}: couldn't read entity {factory_hash:016X}: {e}"))?;
    drop((factory, blueprint));
    let mut unknown = Vec::new();
    for (file, patch) in patches {
        entity::apply(&mut entity, patch, &mut unknown).map_err(|e| format!("{file}: {e}"))?;
    }
    let mut built = entity::generate(&entity)
        .map_err(|e| format!("{first_file}: couldn't rebuild entity {factory_hash:016X}: {e}"))?;
    built.unknown.extend(unknown);
    built.unknown.sort();
    built.unknown.dedup();
    Ok(built)
}

#[cfg(test)]
mod tests {
    use super::Job;
    use crate::resource::{Header, Loaded};

    #[test]
    fn jobs_round_trip() {
        let loaded = |data: &[u8]| Loaded {
            resource_type: "TEMP".to_owned(),
            data: data.to_vec(),
            header: Header {
                references: vec![(7u64.into(), 0x1f)],
                compressed: true,
                scrambled: false,
                system_memory: 3,
                video_memory: 0,
            },
        };
        let job = Job::Patch {
            factory: (1, loaded(b"factory")),
            blueprint: (2, loaded(b"blueprint")),
            patches: vec![("a.entity.patch.json".to_owned(), b"{}".to_vec())],
        };
        let encoded = job.encode();
        assert_eq!(Job::decode(&encoded).unwrap().encode(), encoded);
        let entity = Job::Entity(b"{\"x\":1}".to_vec()).encode();
        assert_eq!(Job::decode(&entity).unwrap().encode(), entity);
        assert!(Job::decode(&encoded[..encoded.len() - 1]).is_none());
    }
}
