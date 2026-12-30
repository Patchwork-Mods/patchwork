//! Staged resources: where each one's data comes from, reading it back so
//! a later mod can change it, and packing them into an archive.

use patchwork_core::cancel::Cancel;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use lzzzz::{lz4, lz4_hc};
use rayon::prelude::*;
use rpkg_rs::resource::package_builder::{PackageBuilder, PackageResourceBuilder};
use rpkg_rs::resource::pdefs::PartitionId;
use rpkg_rs::resource::resource_info::ResourceInfo;
use rpkg_rs::resource::resource_package::{
    PackageVersion, ResourcePackage, ResourceReferenceFlags, ResourceReferenceFlagsStandard,
};
use rpkg_rs::resource::resource_partition::PatchId;
use rpkg_rs::resource::runtime_resource_id::RuntimeResourceID;

use super::meta::Meta;

/// LZ4 HC level for resources that are compressed here rather than copied.
/// Low, since building happens on every deploy and a better ratio barely
/// matters.
pub const COMPRESSION_LEVEL: i32 = 4;

/// What the game XORs stored resource data with when it's scrambled.
const SCRAMBLE_KEY: [u8; 8] = [0xdc, 0x45, 0xa6, 0x9c, 0xd3, 0x72, 0x4c, 0xab];

/// Where a staged resource's data comes from.
#[derive(Clone)]
pub enum Resource {
    /// A raw resource from a mod, like `00123456789ABCDE.TEMP`.
    File {
        path: PathBuf,
        resource_type: String,
        meta: Option<Meta>,
    },
    /// A resource in an archive: from a plain RPKG mod, or the game's own.
    Packaged {
        archive: PathBuf,
        info: ResourceInfo,
    },
    /// A resource made while deploying, such as a patched JSON file.
    Built(Loaded),
    /// A resource made while deploying and already packed, such as a
    /// converted entity from the cache.
    Packed(Packed),
}

impl Resource {
    /// About how large it is unpacked.
    pub fn raw_size(&self) -> u64 {
        match self {
            Resource::Packaged { info, .. } => u64::from(info.size()),
            Resource::Packed(packed) => u64::from(packed.size),
            _ => self.size_hint(),
        }
    }

    /// About how many bytes it takes up while its archive's being written:
    /// its size as stored, or before it's compressed if it's compressed
    /// then.
    pub fn size_hint(&self) -> u64 {
        match self {
            Resource::File { path, .. } => fs::metadata(path).map_or(0, |m| m.len()),
            Resource::Packaged { info, .. } => {
                u64::from(info.compressed_size().unwrap_or(info.size()))
            }
            Resource::Built(loaded) => loaded.data.len() as u64,
            Resource::Packed(packed) => packed.stored.len() as u64,
        }
    }
}

/// What a resource's entry in an archive says besides its data.
#[derive(Debug, Clone, PartialEq)]
pub struct Header {
    /// Referenced resources and their flags, in order.
    pub references: Vec<(RuntimeResourceID, u8)>,
    pub compressed: bool,
    pub scrambled: bool,
    pub system_memory: u32,
    pub video_memory: u32,
}

impl Header {
    /// What RPKG Tool uses for a raw resource without a meta file.
    pub fn default_for(size: u32) -> Self {
        Self {
            references: Vec::new(),
            compressed: true,
            scrambled: true,
            system_memory: size,
            video_memory: u32::MAX,
        }
    }

    pub fn of(info: &ResourceInfo) -> Self {
        Self {
            references: info
                .references()
                .iter()
                .map(|(rrid, flags)| (*rrid, flags.to_standard().into_bits()))
                .collect(),
            compressed: info.is_compressed(),
            scrambled: info.is_scrambled(),
            system_memory: info.system_memory_requirement(),
            video_memory: info.video_memory_requirement(),
        }
    }

    /// Adds a reference unless it's there already.
    pub fn reference(&mut self, rrid: RuntimeResourceID, flag: u8) {
        if !self.references.iter().any(|(r, _)| *r == rrid) {
            self.references.push((rrid, flag));
        }
    }
}

/// A resource read into memory.
#[derive(Debug, Clone, PartialEq)]
pub struct Loaded {
    pub resource_type: String,
    pub data: Vec<u8>,
    pub header: Header,
}

impl Loaded {
    /// The same resource with different data, its memory needs scaled to
    /// match.
    pub fn with_data(self, data: Vec<u8>) -> Self {
        let system_memory = scale_memory(
            self.header.system_memory,
            self.data.len() as u32,
            data.len() as u32,
        );
        Self {
            data,
            header: Header {
                system_memory,
                ..self.header
            },
            ..self
        }
    }
}

/// Scales the memory a resource of `original` bytes needed to one of `size`
/// bytes, the way RPKG Tool does.
pub fn scale_memory(memory: u32, original: u32, size: u32) -> u32 {
    if memory == u32::MAX || original == 0 {
        return memory;
    }
    let ratio = f64::from(memory) / f64::from(original);
    let scaled = (f64::from(size) * ratio) as u32;
    let rounding = memory.wrapping_sub((f64::from(original) * ratio) as u32);
    scaled.wrapping_add(rounding)
}

/// Archives opened for reading, kept so each is only parsed once.
#[derive(Default)]
pub struct Archives {
    open: HashMap<PathBuf, ResourcePackage>,
}

impl Archives {
    fn get(&mut self, path: &Path) -> Result<&ResourcePackage, String> {
        if !self.open.contains_key(path) {
            let package = read_package(path).map_err(|e| format!("{}: {e}", path.display()))?;
            self.open.insert(path.to_owned(), package);
        }
        Ok(&self.open[path])
    }

    /// Reads a staged resource back.
    pub fn load(&mut self, resource: &Resource) -> Result<Loaded, String> {
        self.open_one(resource)?;
        self.load_open(resource)
    }

    /// [`Self::load`], for a resource whose archive (if it's from one) is
    /// already open, so it can be done side by side.
    pub fn load_open(&self, resource: &Resource) -> Result<Loaded, String> {
        match resource {
            Resource::File {
                path,
                resource_type,
                meta,
            } => load_file(path, resource_type, meta.as_ref()),
            Resource::Packaged { archive, info } => {
                let package = self
                    .open
                    .get(archive)
                    .ok_or_else(|| format!("{} isn't open", archive.display()))?;
                load_packaged(package, info).map_err(|e| format!("{}: {e}", archive.display()))
            }
            Resource::Built(loaded) => Ok(loaded.clone()),
            Resource::Packed(packed) => packed.unpack(),
        }
    }

    /// Opens the archive a resource's copied from, if it is, for
    /// [`Self::load_open`].
    pub fn open_one(&mut self, resource: &Resource) -> Result<(), String> {
        if let Resource::Packaged { archive, .. } = resource {
            self.get(archive)?;
        }
        Ok(())
    }

    /// Opens the archives `resources` are copied from, which [`Self::write`]
    /// needs open.
    pub fn open_for(&mut self, resources: &BTreeMap<u64, Resource>) -> Result<(), String> {
        resources.values().try_for_each(|r| self.open_one(r))
    }

    /// Packs `resources` into a new archive at `out`, once [`Self::open_for`]
    /// has opened what they're copied from. Compressing them is most of the
    /// work, so they're packed on every core, and the archive is only
    /// written out once they all are.
    pub fn write(
        &self,
        partition: PartitionId,
        patch: PatchId,
        resources: BTreeMap<u64, Resource>,
        out: &Path,
        cancel: &Cancel,
    ) -> Result<(), String> {
        let open = &self.open;
        let packed = resources
            .into_par_iter()
            .map(|(hash, resource)| {
                super::stop_if_cancelled(cancel)?;
                let rrid = RuntimeResourceID::from(hash);
                match resource {
                    Resource::File {
                        path,
                        resource_type,
                        meta,
                    } => file_resource(rrid, &path, &resource_type, meta.as_ref()),
                    Resource::Packaged { archive, info } => {
                        let package = open
                            .get(&archive)
                            .ok_or_else(|| format!("{} isn't open", archive.display()))?;
                        copy(package, &archive, info)
                    }
                    Resource::Built(loaded) => built_resource(rrid, loaded),
                    Resource::Packed(packed) => packed.into_builder(rrid),
                }
            })
            .collect::<Result<Vec<_>, String>>()?;
        super::stop_if_cancelled(cancel)?;
        let mut builder = PackageBuilder::new_with_patch_id(partition, patch);
        builder.with_resources(packed);
        builder
            .build_to_file(PackageVersion::RPKGv2, out)
            .map_err(|e| format!("couldn't write {}: {e}", out.display()))
    }
}

/// A resource copied from an archive.
fn copy(
    package: &ResourcePackage,
    archive: &Path,
    info: ResourceInfo,
) -> Result<PackageResourceBuilder, String> {
    let err = |e: &dyn std::fmt::Display| format!("{}: {e}", archive.display());
    if info.is_compressed() {
        // Copied as it's stored, without decompressing and compressing
        // it again.
        let size = info.compressed_size().unwrap_or(info.size());
        let mut data = vec![0; size as usize];
        let mut file = fs::File::open(archive).map_err(|e| err(&e))?;
        file.seek(SeekFrom::Start(info.data_offset()))
            .map_err(|e| err(&e))?;
        file.read_exact(&mut data).map_err(|e| err(&e))?;
        return PackageResourceBuilder::from_resource_info(info, data, true).map_err(|e| err(&e));
    }
    // rpkg-rs would take stored data that isn't compressed to be, so it's
    // read out (descrambled) and stored again instead.
    let data = package.read_resource(info.rrid()).map_err(|e| err(&e))?;
    PackageResourceBuilder::from_resource_info(info, data, false).map_err(|e| err(&e))
}

/// Reads a resource out of an archive that's already open.
pub fn load_packaged(package: &ResourcePackage, info: &ResourceInfo) -> Result<Loaded, String> {
    let data = package
        .read_resource(info.rrid())
        .map_err(|e| e.to_string())?;
    Ok(Loaded {
        resource_type: info.data_type(),
        data,
        header: Header::of(info),
    })
}

/// Reads an archive's resource table. rpkg-rs goes by the file name to tell
/// patch archives (which have a list of removed resources) from base ones,
/// but RPKG mods are often renamed, so the other layout is tried too.
pub fn read_package(path: &Path) -> Result<ResourcePackage, String> {
    match ResourcePackage::from_file(path) {
        Ok(package) => Ok(package),
        Err(e) => {
            let named_patch = path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.contains("patch"));
            let data = fs::read(path).map_err(|e| e.to_string())?;
            ResourcePackage::from_memory(data, !named_patch).map_err(|_| e.to_string())
        }
    }
}

fn with_header(resource: &mut PackageResourceBuilder, header: &Header) {
    resource.with_memory_requirements(header.system_memory, header.video_memory);
    for (reference, flag) in &header.references {
        resource.with_reference(
            *reference,
            ResourceReferenceFlags::Standard(ResourceReferenceFlagsStandard::from_bits(*flag)),
        );
    }
}

fn file_resource(
    rrid: RuntimeResourceID,
    path: &Path,
    resource_type: &str,
    meta: Option<&Meta>,
) -> Result<PackageResourceBuilder, String> {
    let loaded = load_file(path, resource_type, meta)?;
    Packed::new(loaded)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .into_builder(rrid)
}

/// A raw resource file from a mod, with the header its meta file gives it.
/// Without a meta file RPKG Tool compresses and scrambles everything, and
/// adds no references.
fn load_file(path: &Path, resource_type: &str, meta: Option<&Meta>) -> Result<Loaded, String> {
    let data = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let size = u32::try_from(data.len())
        .ok()
        .filter(|&size| size < u32::MAX)
        .ok_or_else(|| format!("{} is too large", path.display()))?;
    let header = match meta {
        Some(meta) => meta.header(size),
        None => Header::default_for(size),
    };
    Ok(Loaded {
        resource_type: resource_type.to_owned(),
        data,
        header,
    })
}

/// A resource stored as an archive keeps it: compressed and scrambled if
/// its header says so. Conversions are cached like this, so a build that
/// reuses them needn't compress them again.
#[derive(Debug, Clone, PartialEq)]
pub struct Packed {
    pub resource_type: String,
    pub stored: Vec<u8>,
    /// Its size before it was compressed.
    pub size: u32,
    pub header: Header,
}

impl Packed {
    pub fn new(loaded: Loaded) -> Result<Self, String> {
        let Loaded {
            resource_type,
            data,
            header,
        } = loaded;
        let size = u32::try_from(data.len()).map_err(|_| "it's too large".to_owned())?;
        let stored = store(data, header.compressed, header.scrambled)?;
        Ok(Self {
            resource_type,
            stored,
            size,
            header,
        })
    }

    /// The resource read back, as a later mod changing it needs it.
    pub fn unpack(&self) -> Result<Loaded, String> {
        let mut data = self.stored.clone();
        if self.header.scrambled {
            scramble(&mut data);
        }
        if self.header.compressed {
            let mut raw = vec![0; self.size as usize];
            let len = lz4::decompress(&data, &mut raw).map_err(|e| e.to_string())?;
            if len != raw.len() {
                return Err("its data is cut short".to_owned());
            }
            data = raw;
        }
        Ok(Loaded {
            resource_type: self.resource_type.clone(),
            data,
            header: self.header.clone(),
        })
    }

    fn into_builder(self, rrid: RuntimeResourceID) -> Result<PackageResourceBuilder, String> {
        let mut resource = PackageResourceBuilder::from_compressed_memory(
            rrid,
            &self.resource_type,
            self.stored,
            self.header.compressed.then_some(self.size),
            self.header.scrambled,
        )
        .map_err(|e| format!("{rrid}: {e}"))?;
        with_header(&mut resource, &self.header);
        Ok(resource)
    }
}

fn built_resource(
    rrid: RuntimeResourceID,
    loaded: Loaded,
) -> Result<PackageResourceBuilder, String> {
    Packed::new(loaded)
        .map_err(|e| format!("{rrid}: {e}"))?
        .into_builder(rrid)
}

/// `data` as an archive stores it: compressed and scrambled here, as
/// rpkg-rs would while writing the archive, so it can be done in parallel.
fn store(data: Vec<u8>, compress: bool, scramble: bool) -> Result<Vec<u8>, String> {
    let mut stored = if compress {
        let mut compressed = vec![0; lz4::max_compressed_size(data.len())];
        let len = lz4_hc::compress(&data, &mut compressed, COMPRESSION_LEVEL)
            .map_err(|e| e.to_string())?;
        compressed.truncate(len);
        compressed
    } else {
        data
    };
    if scramble {
        self::scramble(&mut stored);
    }
    Ok(stored)
}

/// Scrambles data, or unscrambles it: it's the same XOR either way.
fn scramble(data: &mut [u8]) {
    for (i, byte) in data.iter_mut().enumerate() {
        *byte ^= SCRAMBLE_KEY[i % SCRAMBLE_KEY.len()];
    }
}
