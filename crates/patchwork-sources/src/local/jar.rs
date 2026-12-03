//! What a Java mod's jar says it is: its name and version, from the
//! metadata each Minecraft mod loader reads (Fabric's `fabric.mod.json`,
//! Quilt's `quilt.mod.json`, NeoForge's `META-INF/neoforge.mods.toml` and
//! Forge's `META-INF/mods.toml`), so a jar added from a file shows as what
//! it is rather than by its file name.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use serde::Deserialize;

/// The most of an entry that's read, so a strange jar can't make it read
/// something huge.
const MAX_ENTRY: u64 = 1 << 20;

/// A mod's name and version, as its jar has them.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct JarInfo {
    pub name: Option<String>,
    pub version: Option<String>,
}

/// What the jar at `path` says it is. Anything it doesn't say, or that
/// can't be read, is left out.
pub(crate) fn read(path: &Path) -> JarInfo {
    let Ok(file) = File::open(path) else {
        return JarInfo::default();
    };
    let Ok(mut zip) = zip::ZipArchive::new(file) else {
        return JarInfo::default();
    };
    let mut entry = |name: &str| -> Option<String> {
        let entry = zip.by_name(name).ok()?;
        let mut text = String::new();
        entry.take(MAX_ENTRY).read_to_string(&mut text).ok()?;
        Some(text)
    };
    let info = if let Some(text) = entry("fabric.mod.json") {
        fabric(&text)
    } else if let Some(text) = entry("quilt.mod.json") {
        quilt(&text)
    } else if let Some(text) =
        entry("META-INF/neoforge.mods.toml").or_else(|| entry("META-INF/mods.toml"))
    {
        let mut info = forge(&text);
        // `${file.jarVersion}` is the version the jar's manifest has
        if info.version.as_deref() == Some("${file.jarVersion}") {
            info.version = entry("META-INF/MANIFEST.MF").and_then(|m| manifest_version(&m));
        }
        info
    } else {
        JarInfo::default()
    };
    JarInfo {
        name: filled(info.name),
        version: filled(info.version),
    }
}

/// `value`, unless it's empty or a placeholder a build didn't fill in,
/// like `${version}`.
fn filled(value: Option<String>) -> Option<String> {
    value
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty() && !v.contains("${"))
}

fn fabric(text: &str) -> JarInfo {
    #[derive(Deserialize)]
    struct Fabric {
        name: Option<String>,
        version: Option<String>,
    }
    // Fabric reads it leniently, and some have stray control characters
    let cleaned: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    match serde_json::from_str::<Fabric>(&cleaned) {
        Ok(f) => JarInfo {
            name: f.name,
            version: f.version,
        },
        Err(_) => JarInfo::default(),
    }
}

fn quilt(text: &str) -> JarInfo {
    #[derive(Deserialize)]
    struct Quilt {
        quilt_loader: Loader,
    }
    #[derive(Deserialize)]
    struct Loader {
        version: Option<String>,
        metadata: Option<Metadata>,
    }
    #[derive(Deserialize)]
    struct Metadata {
        name: Option<String>,
    }
    match serde_json::from_str::<Quilt>(text) {
        Ok(q) => JarInfo {
            name: q.quilt_loader.metadata.and_then(|m| m.name),
            version: q.quilt_loader.version,
        },
        Err(_) => JarInfo::default(),
    }
}

/// The first mod a `mods.toml` lists: the jar's own, ahead of any it
/// bundles.
fn forge(text: &str) -> JarInfo {
    #[derive(Deserialize)]
    struct ModsToml {
        #[serde(default)]
        mods: Vec<Mod>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Mod {
        display_name: Option<String>,
        version: Option<String>,
    }
    match toml::from_str::<ModsToml>(text) {
        Ok(t) => t
            .mods
            .into_iter()
            .next()
            .map(|m| JarInfo {
                name: m.display_name,
                version: m.version,
            })
            .unwrap_or_default(),
        Err(_) => JarInfo::default(),
    }
}

/// The `Implementation-Version` a jar's manifest has.
fn manifest_version(manifest: &str) -> Option<String> {
    manifest.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        (key.trim() == "Implementation-Version").then(|| value.trim().to_owned())
    })
}

#[cfg(test)]
mod tests;
