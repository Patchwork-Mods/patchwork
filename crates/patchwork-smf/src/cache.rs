//! Resources converted while building, kept in the deployer's cache so the
//! next build needn't convert them again.
//!
//! Patching entities and converting textures is most of the time a build
//! takes, and a whole build is only reused when nothing at all has changed
//! (and not after undeploying), so each conversion is kept on its own, by
//! everything it's made from. Anything wrong with the cache just means
//! converting again.

use std::fs;
use std::path::{Path, PathBuf};

use rayon::prelude::*;

use patchwork_core::hash::ContentHash;
use rpkg_rs::resource::runtime_resource_id::RuntimeResourceID;

use super::entity::UnknownName;
use super::resource::{Header, Loaded, Packed};

/// Bumped whenever what's kept, or how it's made, changes, so earlier
/// conversions aren't used. That includes updating what does the
/// converting (either quickentity-rs, glacier-bin1, glacier-commons,
/// hitman-commons, glacier-texture). Patchwork's own version isn't part of the key, since a
/// cold cache makes a deploy take many minutes, and most releases don't
/// change any of this.
///
/// 3: resources are kept packed (compressed and scrambled).
/// 4: glacier-bin1 updated for QuickEntity 3.2.
const VERSION: u32 = 4;
const MAGIC: &[u8; 4] = b"PWRC";

/// What a conversion is made from, hashed a field at a time so large
/// resources needn't be copied.
pub struct Key(Vec<u8>);

impl Key {
    /// A key for a kind of conversion, such as `entity`.
    pub fn new(kind: &str) -> Self {
        let mut key = Self(Vec::new());
        key.field(&VERSION.to_le_bytes());
        key.field(kind.as_bytes());
        key
    }

    pub fn field(&mut self, bytes: &[u8]) -> &mut Self {
        self.0
            .extend_from_slice(ContentHash::of(bytes).to_string().as_bytes());
        self
    }

    pub fn hash(&mut self, hash: u64) -> &mut Self {
        self.field(&hash.to_le_bytes())
    }

    pub fn resource(&mut self, hash: u64, loaded: &Loaded) -> &mut Self {
        self.hash(hash)
            .field(loaded.resource_type.as_bytes())
            .field(&header(&loaded.header))
            .field(&loaded.data)
    }

    /// [`Key::resource`] for a resource copied from an archive, found by
    /// `location` (from [`super::reuse::location`]) in `dir` so it's only
    /// read with `load` the first time. The key comes out the same as
    /// [`Key::resource`]'s, so conversions kept before still count.
    pub fn located(
        &mut self,
        dir: &Path,
        hash: u64,
        location: &blake3::Hash,
        load: impl FnOnce() -> Result<Loaded, String>,
    ) -> Result<&mut Self, String> {
        let path = dir
            .join("located")
            .join(format!("{}.key", location.to_hex()));
        if let Ok(part) = fs::read(&path)
            && part.len() == 4 * HASH_LEN
        {
            self.0.extend_from_slice(&part);
            return Ok(self);
        }
        let mut part = Self(Vec::new());
        part.resource(hash, &load()?);
        write_whole(&path, &part.0);
        self.0.extend_from_slice(&part.0);
        Ok(self)
    }

    fn path(&self, dir: &Path) -> PathBuf {
        dir.join("resources")
            .join(format!("{}.bin", ContentHash::of(&self.0)))
    }
}

/// What a conversion made: its resources, and what to warn about each time
/// they're used.
#[derive(Default)]
pub struct Built {
    pub resources: Vec<(u64, Loaded)>,
    pub unknown: Vec<UnknownName>,
}

/// A conversion as it's kept: its resources packed the way an archive
/// stores them, since packing them is much of what writing archives takes.
pub struct Kept {
    pub resources: Vec<(u64, Packed)>,
    pub unknown: Vec<UnknownName>,
}

impl Built {
    pub fn pack(self) -> Result<Kept, String> {
        let resources = self
            .resources
            .into_par_iter()
            .map(|(hash, loaded)| {
                Packed::new(loaded)
                    .map(|packed| (hash, packed))
                    .map_err(|e| format!("{hash:016X}: {e}"))
            })
            .collect::<Result<_, _>>()?;
        Ok(Kept {
            resources,
            unknown: self.unknown,
        })
    }
}

/// Deletes the conversions in `dir` kept by an earlier [`VERSION`], which
/// can't be used any more and can take gigabytes. Only looked for once per
/// version: a `version` file next to them says it's been done.
pub fn sweep(dir: &Path) {
    let dir = dir.join("resources");
    let marker = dir.join("version");
    let swept = fs::read_to_string(&marker)
        .ok()
        .and_then(|v| v.trim().parse::<u32>().ok());
    if swept == Some(VERSION) {
        return;
    }
    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path != marker && !is_current(&path) {
                let _ = fs::remove_file(&path);
            }
        }
    }
    write_whole(&marker, VERSION.to_string().as_bytes());
}

/// Whether the file at `path` was kept by this [`VERSION`], going by its
/// first bytes.
fn is_current(path: &Path) -> bool {
    let mut start = [0; 8];
    fs::File::open(path)
        .and_then(|mut file| std::io::Read::read_exact(&mut file, &mut start))
        .is_ok_and(|()| start[..4] == MAGIC[..] && start[4..] == VERSION.to_le_bytes())
}

/// What's kept in `dir` for `key`, if it's there and whole.
pub fn get(dir: &Path, key: &Key) -> Option<Kept> {
    read_file(&key.path(dir))
}

/// What's kept in the file at `path`, if it's whole.
pub fn read_file(path: &Path) -> Option<Kept> {
    decode(&fs::read(path).ok()?)
}

/// A conversion as [`encode`] wrote it, if it's whole and of this
/// [`VERSION`].
pub fn decode(bytes: &[u8]) -> Option<Kept> {
    let mut r = Reader(bytes.strip_prefix(MAGIC)?);
    if r.u32()? != VERSION {
        return None;
    }
    let count = r.u32()?;
    let mut resources = Vec::new();
    for _ in 0..count {
        let hash = r.u64()?;
        let resource_type = r.string()?;
        let stored = r.bytes()?.to_vec();
        let size = r.u32()?;
        let header = r.header()?;
        resources.push((
            hash,
            Packed {
                resource_type,
                stored,
                size,
                header,
            },
        ));
    }
    let mut unknown = Vec::new();
    for _ in 0..r.u32()? {
        let enum_type = r.string()?;
        let name = r.string()?;
        let zero = match r.u8()? {
            0 => None,
            _ => Some(r.string()?),
        };
        unknown.push(UnknownName {
            enum_type,
            name,
            zero,
        });
    }
    r.0.is_empty().then_some(Kept { resources, unknown })
}

/// Keeps `kept` in `dir` for `key`, written whole or not at all. Best
/// effort: if it can't be, it's only converted again next time.
pub fn put(dir: &Path, key: &Key, kept: &Kept) {
    write_whole(&key.path(dir), &encode(kept));
}

/// `kept` as it's kept in a file, for [`decode`].
pub fn encode(kept: &Kept) -> Vec<u8> {
    let Kept { resources, unknown } = kept;
    let mut out = MAGIC.to_vec();
    out.extend_from_slice(&VERSION.to_le_bytes());
    out.extend_from_slice(&(resources.len() as u32).to_le_bytes());
    for (hash, packed) in resources {
        out.extend_from_slice(&hash.to_le_bytes());
        put_bytes(&mut out, packed.resource_type.as_bytes());
        put_bytes(&mut out, &packed.stored);
        out.extend_from_slice(&packed.size.to_le_bytes());
        out.extend_from_slice(&header(&packed.header));
    }
    out.extend_from_slice(&(unknown.len() as u32).to_le_bytes());
    for UnknownName {
        enum_type,
        name,
        zero,
    } in unknown
    {
        put_bytes(&mut out, enum_type.as_bytes());
        put_bytes(&mut out, name.as_bytes());
        match zero {
            None => out.push(0),
            Some(zero) => {
                out.push(1);
                put_bytes(&mut out, zero.as_bytes());
            }
        }
    }
    out
}

/// How long one field of a key is: a [`ContentHash`] as text.
const HASH_LEN: usize = 64;

/// Writes `bytes` to `path` whole or not at all, best effort.
fn write_whole(path: &Path, bytes: &[u8]) {
    let Some(parent) = path.parent() else {
        return;
    };
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    let written = fs::create_dir_all(parent)
        .and_then(|()| fs::write(&tmp, bytes))
        .and_then(|()| fs::rename(&tmp, path));
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
}

/// A resource's header, as kept.
pub fn header(header: &Header) -> Vec<u8> {
    let Header {
        references,
        compressed,
        scrambled,
        system_memory,
        video_memory,
    } = header;
    let mut out = Vec::new();
    out.extend_from_slice(&(references.len() as u32).to_le_bytes());
    for (rrid, flag) in references {
        out.extend_from_slice(&u64::from(*rrid).to_le_bytes());
        out.push(*flag);
    }
    out.push(u8::from(*compressed));
    out.push(u8::from(*scrambled));
    out.extend_from_slice(&system_memory.to_le_bytes());
    out.extend_from_slice(&video_memory.to_le_bytes());
    out
}

pub fn put_bytes(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
    out.extend_from_slice(bytes);
}

/// Reads what [`encode`], [`put_bytes`] and [`header`] wrote, a field at a
/// time; `None` once something's missing.
pub struct Reader<'a>(pub &'a [u8]);

impl<'a> Reader<'a> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (bytes, rest) = self.0.split_first_chunk::<N>()?;
        self.0 = rest;
        Some(*bytes)
    }

    pub fn u8(&mut self) -> Option<u8> {
        self.take::<1>().map(|[b]| b)
    }

    pub fn u32(&mut self) -> Option<u32> {
        self.take().map(u32::from_le_bytes)
    }

    pub fn u64(&mut self) -> Option<u64> {
        self.take().map(u64::from_le_bytes)
    }

    pub fn string(&mut self) -> Option<String> {
        String::from_utf8(self.bytes()?.to_vec()).ok()
    }

    pub fn header(&mut self) -> Option<Header> {
        let references = (0..self.u32()?)
            .map(|_| Some((RuntimeResourceID::from(self.u64()?), self.u8()?)))
            .collect::<Option<_>>()?;
        Some(Header {
            references,
            compressed: self.u8()? != 0,
            scrambled: self.u8()? != 0,
            system_memory: self.u32()?,
            video_memory: self.u32()?,
        })
    }

    pub fn bytes(&mut self) -> Option<&'a [u8]> {
        let len = usize::try_from(self.u64()?).ok()?;
        let (bytes, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        Some(bytes)
    }
}
