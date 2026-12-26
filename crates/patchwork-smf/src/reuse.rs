//! Archives from earlier builds, kept so a build can reuse a partition's
//! archive when everything staged in it is as it was, rather than packing
//! and writing it again. Changing one mod usually changes only a few
//! partitions, and writing the others (chunk0 most of all) is most of the
//! time a build takes once its conversions are cached.
//!
//! An archive is kept as a hard link to the one a build wrote, so it takes
//! no room of its own until that build's deleted. Only the last few for each
//! archive name are kept. Anything wrong with what's kept just means
//! writing the archive again.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use patchwork_core::hash::ContentHash;
use rayon::prelude::*;
use rpkg_rs::resource::resource_info::ResourceInfo;

use super::cache;
use super::resource::{Header, Resource};

/// Bumped whenever the same resources would be written differently, such
/// as when packing them changes (or rpkg-rs is updated).
///
/// 2: a game resource's location is hashed on its own first.
const VERSION: u32 = 2;

/// How many archives to keep for each archive name: enough to switch
/// between a couple of profiles without writing every archive again.
const KEEP: usize = 2;

/// What an archive named `name` with `resources` in it is made from, or
/// `None` if a file it's made from can't be looked at (then it's written,
/// and not kept).
pub fn key(name: &str, resources: &BTreeMap<u64, Resource>) -> Option<ContentHash> {
    let digests = resources
        .par_iter()
        .map(|(hash, resource)| digest(*hash, resource))
        .collect::<Option<Vec<_>>>()?;
    let mut hasher = blake3::Hasher::new();
    hasher.update(&VERSION.to_le_bytes());
    field(&mut hasher, name.as_bytes());
    hasher.update(&(digests.len() as u64).to_le_bytes());
    for digest in &digests {
        hasher.update(digest.as_bytes());
    }
    Some(hasher.finalize().into())
}

/// Puts the archive kept for `key` at `out`, if there is one.
pub fn get(cache: &Path, name: &str, key: &ContentHash, out: &Path) -> bool {
    let kept = path(cache, name, key);
    if !kept.is_file() {
        return false;
    }
    let placed = fs::hard_link(&kept, out).is_ok() || fs::copy(&kept, out).is_ok();
    if placed {
        remember(cache, name, key);
    } else {
        let _ = fs::remove_file(out);
    }
    placed
}

/// Keeps the archive just written at `out` for `key`. Best effort: if it
/// can't be linked (the cache is on another drive), it isn't kept, since a
/// copy of every archive would take as much room as the game's mods.
pub fn put(cache: &Path, name: &str, key: &ContentHash, out: &Path) {
    let kept = path(cache, name, key);
    let Some(dir) = kept.parent() else {
        return;
    };
    let tmp = kept.with_extension(format!("tmp{}", std::process::id()));
    let _ = fs::remove_file(&tmp);
    let linked = fs::create_dir_all(dir)
        .and_then(|()| fs::hard_link(out, &tmp))
        .and_then(|()| fs::rename(&tmp, &kept));
    if linked.is_err() {
        let _ = fs::remove_file(&tmp);
        return;
    }
    remember(cache, name, key);
}

/// Moves `key` to the front of the archives kept for `name`, and deletes
/// those past the first [`KEEP`].
fn remember(cache: &Path, name: &str, key: &ContentHash) {
    let dir = dir(cache, name);
    let order = dir.join("order");
    let key = key.to_string();
    let mut keys = vec![key.clone()];
    if let Ok(text) = fs::read_to_string(&order) {
        keys.extend(text.lines().filter(|k| *k != key).map(str::to_owned));
    }
    for old in keys.drain(KEEP.min(keys.len())..) {
        let _ = fs::remove_file(dir.join(format!("{old}.rpkg")));
    }
    let tmp = order.with_extension(format!("tmp{}", std::process::id()));
    if fs::write(&tmp, keys.join("\n")).is_err() || fs::rename(&tmp, &order).is_err() {
        let _ = fs::remove_file(&tmp);
    }
}

fn dir(cache: &Path, name: &str) -> PathBuf {
    cache.join("archives").join(name)
}

fn path(cache: &Path, name: &str, key: &ContentHash) -> PathBuf {
    dir(cache, name).join(format!("{key}.rpkg"))
}

/// What goes into a resource's entry in an archive. Raw files are read
/// (hashing is quick next to compressing them), but resources copied from
/// an archive are told apart by where they are in it, and the archive by
/// its path, size and modification time, since the game's are large.
fn digest(hash: u64, resource: &Resource) -> Option<blake3::Hash> {
    let mut hasher = blake3::Hasher::new();
    hasher.update(&hash.to_le_bytes());
    match resource {
        Resource::File {
            path,
            resource_type,
            meta,
        } => {
            let file = fs::File::open(path).ok()?;
            let len = file.metadata().ok()?.len();
            hasher.update(b"file");
            hasher.update(&len.to_le_bytes());
            hasher.update_reader(file).ok()?;
            field(&mut hasher, resource_type.as_bytes());
            match meta {
                Some(meta) => {
                    let size = u32::try_from(len).ok()?;
                    hasher.update(b"meta");
                    header(&mut hasher, &meta.header(size));
                }
                None => {
                    hasher.update(b"none");
                }
            }
        }
        Resource::Packaged { archive, info } => {
            hasher.update(b"packaged");
            hasher.update(location(hash, archive, info)?.as_bytes());
        }
        Resource::Built(loaded) => {
            hasher.update(b"built");
            field(&mut hasher, loaded.resource_type.as_bytes());
            header(&mut hasher, &loaded.header);
            field(&mut hasher, &loaded.data);
        }
        Resource::Packed(packed) => {
            hasher.update(b"packed");
            field(&mut hasher, packed.resource_type.as_bytes());
            header(&mut hasher, &packed.header);
            hasher.update(&packed.size.to_le_bytes());
            field(&mut hasher, &packed.stored);
        }
    }
    Some(hasher.finalize())
}

/// Where a resource copied from an archive sits: the archive by its path,
/// size and modification time, and the resource by its place in it. If
/// none of that has changed, neither has the resource, and telling so
/// needn't read the archive, which for the game's can be gigabytes.
pub fn location(hash: u64, archive: &Path, info: &ResourceInfo) -> Option<blake3::Hash> {
    let (len, modified) = stamp(archive)?;
    let mut hasher = blake3::Hasher::new();
    hasher.update(&hash.to_le_bytes());
    field(&mut hasher, archive.as_os_str().as_encoded_bytes());
    hasher.update(&len.to_le_bytes());
    hasher.update(&modified.to_le_bytes());
    hasher.update(&info.data_offset().to_le_bytes());
    hasher.update(&info.size().to_le_bytes());
    hasher.update(&info.compressed_size().unwrap_or(u32::MAX).to_le_bytes());
    field(&mut hasher, info.data_type().as_bytes());
    header(&mut hasher, &Header::of(info));
    Some(hasher.finalize())
}

/// A file's size and modification time.
fn stamp(path: &Path) -> Option<(u64, u128)> {
    let meta = fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some((meta.len(), modified.as_nanos()))
}

fn header(hasher: &mut blake3::Hasher, header: &Header) {
    field(hasher, &cache::header(header));
}

/// Bytes with their length first, so neighbouring fields can't run into
/// each other.
fn field(hasher: &mut blake3::Hasher, bytes: &[u8]) {
    hasher.update(&(bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
}
