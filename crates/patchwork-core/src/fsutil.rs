use std::fs::{self, File};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::error::IoContext;
use crate::{Error, Result};

/// Writes via a temporary file and a rename, so a crash never leaves a
/// half-written state file behind. Each write gets its own temporary file,
/// so two writing the same path at once can't rename each other's away.
pub fn atomic_write(path: &Path, contents: &[u8]) -> Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let dir = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(dir).at(dir)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!(".{name}.{}.{n}.tmp", std::process::id()));
    fs::write(&tmp, contents).at(&tmp)?;
    fs::rename(&tmp, path)
        .inspect_err(|_| {
            let _ = fs::remove_file(&tmp);
        })
        .at(path)
}

/// Copies a directory and everything in it to `dst`, which must not exist.
pub fn copy_dir(src: &Path, dst: &Path) -> Result<()> {
    fs::create_dir_all(dst).at(dst)?;
    for entry in fs::read_dir(src).at(src)? {
        let entry = entry.at(src)?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if entry.file_type().at(&from)?.is_dir() {
            copy_dir(&from, &to)?;
        } else {
            fs::copy(&from, &to).at(&from)?;
        }
    }
    Ok(())
}

/// Reads a TOML file, returning `None` if it doesn't exist.
pub fn read_toml<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    match fs::read_to_string(path) {
        Ok(text) => toml::from_str(&text)
            .map(Some)
            .map_err(|e| Error::parse(path, e)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).at(path),
    }
}

pub fn write_toml<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let text = toml::to_string_pretty(value).map_err(|e| Error::parse(path, e))?;
    atomic_write(path, text.as_bytes())
}

/// Reads a JSON file, returning `None` if it doesn't exist.
pub fn read_json<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|e| Error::parse(path, e)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).at(path),
    }
}

/// What tells one version of a file from another without reading it: its
/// size, modification time and, on Unix, which file it is, so a file
/// replaced by [`atomic_write`] never looks the same as before, even within
/// the filesystem's clock tick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileStamp {
    len: u64,
    modified: Option<std::time::SystemTime>,
    #[cfg(unix)]
    id: (u64, u64),
}

impl FileStamp {
    /// `None` if there's no file at `path` (or it can't be looked at).
    pub fn of(path: &Path) -> Option<Self> {
        let meta = fs::metadata(path).ok()?;
        #[cfg(unix)]
        let id = {
            use std::os::unix::fs::MetadataExt;
            (meta.dev(), meta.ino())
        };
        Some(FileStamp {
            len: meta.len(),
            modified: meta.modified().ok(),
            #[cfg(unix)]
            id,
        })
    }
}

pub fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|e| Error::parse(path, e))?;
    atomic_write(path, &bytes)
}

/// An exclusive lock on patchwork's state, held for the lifetime of the value.
#[derive(Debug)]
pub struct StateLock(#[allow(dead_code)] File);

impl StateLock {
    /// Waits a moment for a lock that's only just been let go of: a lock
    /// belongs to the open file, and a process another thread is starting
    /// holds a copy of every open file until it runs its program. So a lock
    /// dropped while another thread spawns stays held until that child gets
    /// that far, which under load (tests running side by side) can be a
    /// while.
    pub fn acquire(path: &Path) -> Result<Self> {
        const WAIT: std::time::Duration = std::time::Duration::from_millis(500);
        const EVERY: std::time::Duration = std::time::Duration::from_millis(10);
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).at(dir)?;
        }
        let file = File::create(path).at(path)?;
        let start = std::time::Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(Self(file)),
                Err(fs::TryLockError::WouldBlock) if start.elapsed() < WAIT => {
                    std::thread::sleep(EVERY)
                }
                Err(fs::TryLockError::WouldBlock) => return Err(Error::Busy(path.to_owned())),
                Err(fs::TryLockError::Error(e)) => return Err(e).at(path),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_written_again_never_stamps_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        assert_eq!(FileStamp::of(&path), None);
        atomic_write(&path, b"one").unwrap();
        let first = FileStamp::of(&path).unwrap();
        assert_eq!(FileStamp::of(&path), Some(first.clone()));
        // same size, and likely within the same clock tick
        atomic_write(&path, b"two").unwrap();
        assert_ne!(FileStamp::of(&path), Some(first));
    }
}
