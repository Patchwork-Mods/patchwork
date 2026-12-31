//! Mods from files and folders on this computer. A jar says what mod it
//! is (see [`jar`]), so one added from a file is named for that, with its
//! version.
use std::path::PathBuf;

use async_trait::async_trait;
use patchwork_core::source::{
    ArtifactFormat, ArtifactLocation, ResolvedMod, Source, SourceContext,
};
use patchwork_core::{Error, Result};

mod jar;

/// Mods from the local filesystem: a folder, an archive (zip, 7z or RAR), or
/// any other single file (deployed as-is).
pub struct LocalSource;

#[async_trait]
impl Source for LocalSource {
    fn id(&self) -> &str {
        "local"
    }

    async fn resolve(
        &self,
        _ctx: &SourceContext<'_>,
        id: &str,
        version: Option<&str>,
    ) -> Result<ResolvedMod> {
        let error = |message: String| Error::Source {
            source_id: "local".to_owned(),
            message,
        };
        if version.is_some() {
            return Err(error(tr!("local-no-versions")));
        }
        let path = expand_home(id)
            .canonicalize()
            .map_err(|e| error(format!("{id}: {e}")))?;
        let format = ArtifactFormat::of_path(&path);
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .ok_or_else(|| error(tr!("local-no-file-name", path = path.display().to_string())))?;
        let is_jar = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("jar"));
        let info = match is_jar && path.is_file() {
            true => jar::read(&path),
            false => jar::JarInfo::default(),
        };
        Ok(ResolvedMod {
            size: None,
            id: path.to_string_lossy().into_owned(),
            name: info.name.unwrap_or(stem),
            version: info.version,
            artifact: ArtifactLocation::Path { path },
            format,
            dependencies: Vec::new(),
            soft_dependencies: Vec::new(),
            incompatible: Default::default(),
            game_versions: None,
            env: Default::default(),
            kind: None,
        })
    }
}

fn expand_home(path: &str) -> PathBuf {
    if let Some(rest) = path.strip_prefix("~/")
        && let Some(home) = std::env::var_os("HOME")
    {
        return PathBuf::from(home).join(rest);
    }
    PathBuf::from(path)
}
