//! The `manifest.json` that mods made for the community's HELLDIVERS 2 mod
//! manager have, which says which of a mod's folders to use: a transform
//! that keeps the patches picked, as the built-in extension's
//! `helldivers.manifest` (see `crates/patchwork-helldivers/src/manifest.rs`
//! for the format). The options to pick with aren't ported yet.

use std::collections::{BTreeMap, HashSet};

use patchwork_ext::{
    Error, InstalledMod, ModContext, ModFile, ModPeek, ModTransform, RelPath, Result, Transformed,
    tr,
};
use serde::{Deserialize, Serialize};

use crate::{PARTS, PatchName};

const MANIFEST: &str = "manifest.json";

pub struct Manifest;

/// What the extension keeps for a mod.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Saved {
    /// Options turned off, by name. Kept as the ones that are off, so
    /// options a newer version of the mod adds are on.
    #[serde(default)]
    off: Vec<String>,
    /// The sub-option picked for each option, by name, and the folder
    /// picked from an older manifest's under "".
    #[serde(default)]
    picks: BTreeMap<String, String>,
}

/// A manifest, as read.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Raw {
    #[serde(default)]
    version: Option<u32>,
    #[serde(default)]
    options: Vec<RawOption>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum RawOption {
    Folder(String),
    Full(Choice),
}

/// Something to pick: an option or a sub-option.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Choice {
    #[serde(default)]
    name: String,
    #[serde(default)]
    include: Vec<String>,
    #[serde(default)]
    sub_options: Vec<Choice>,
}

/// What a manifest offers.
#[derive(Debug)]
enum Layout {
    /// No options: the patches next to the manifest.
    Plain,
    /// The older format: one of these folders.
    OneOf(Vec<Choice>),
    /// Options to turn on and off, each with sub-options to pick one of.
    Options(Vec<Choice>),
}

struct Read {
    /// The folder the manifest is in, which its paths are relative to.
    base: String,
    layout: Layout,
}

impl Read {
    fn from(m: &InstalledMod) -> Result<Option<Self>> {
        let Some(file) = find(&m.files) else {
            return Ok(None);
        };
        let bytes = m.read(file)?;
        let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
        // Through a `Value`, which keeps the last of a key that's there
        // twice, as the community's mod manager does; some manifests have
        // an option's "Name" twice.
        let raw: Raw = serde_json::from_slice(bytes)
            .and_then(serde_json::from_value)
            .map_err(|e| error(tr!("helldivers-bad-manifest", error = e.to_string())))?;
        let one_of = raw.version.is_none()
            && raw
                .options
                .iter()
                .all(|o| matches!(o, RawOption::Folder(_)));
        let choices: Vec<Choice> = raw
            .options
            .into_iter()
            .map(|o| match o {
                RawOption::Folder(folder) => Choice {
                    name: folder.clone(),
                    include: vec![folder],
                    ..Choice::default()
                },
                RawOption::Full(choice) => choice,
            })
            .collect();
        let layout = if choices.is_empty() {
            Layout::Plain
        } else if one_of {
            Layout::OneOf(choices)
        } else {
            Layout::Options(choices)
        };
        let base = file.rel.parent().map(|p| p.to_string()).unwrap_or_default();
        Ok(Some(Self { base, layout }))
    }

    /// The options that are on, each with the sub-option picked for it, if
    /// it has any.
    fn chosen<'a>(&'a self, picked: &Saved) -> Vec<(&'a Choice, Option<&'a Choice>)> {
        let pick = |key: &str, of: &'a [Choice]| {
            picked
                .picks
                .get(key)
                .and_then(|name| of.iter().find(|c| c.name == *name))
                .or(of.first())
        };
        match &self.layout {
            Layout::Plain => Vec::new(),
            Layout::OneOf(folders) => pick("", folders).map(|c| (c, None)).into_iter().collect(),
            Layout::Options(options) => options
                .iter()
                .filter(|o| !picked.off.contains(&o.name))
                .map(|o| (o, pick(&o.name, &o.sub_options)))
                .collect(),
        }
    }

    /// The folders `picked` includes, in order, lowercased and relative to
    /// the mod.
    fn folders(&self, picked: &Saved) -> Vec<String> {
        let folders: Vec<&String> = match &self.layout {
            Layout::Plain => return vec![self.base.to_lowercase()],
            _ => self
                .chosen(picked)
                .into_iter()
                .flat_map(|(o, sub)| {
                    o.include
                        .iter()
                        .chain(sub.into_iter().flat_map(|s| &s.include))
                })
                .collect(),
        };
        let mut seen = HashSet::new();
        folders
            .into_iter()
            .map(|f| self.under_base(f).to_lowercase())
            .filter(|f| seen.insert(f.clone()))
            .collect()
    }

    /// `path`, a path in the manifest, relative to the mod.
    fn under_base(&self, path: &str) -> String {
        let path = path.replace('\\', "/");
        let path = path.trim_matches('/');
        match (self.base.is_empty(), path.is_empty()) {
            (true, _) => path.to_owned(),
            (false, true) => self.base.clone(),
            (false, false) => format!("{}/{path}", self.base),
        }
    }
}

/// The mod's manifest: the one nearest its top, at the top or in a folder
/// at the top.
pub(crate) fn find(files: &[ModFile]) -> Option<&ModFile> {
    files
        .iter()
        .filter(|f| f.rel.file_name().eq_ignore_ascii_case(MANIFEST))
        .filter(|f| f.rel.as_str().matches('/').count() <= 1)
        .min_by_key(|f| f.rel.as_str().matches('/').count())
}

/// `m`'s patches in `folders` (lowercased), renumbered so they're one after
/// another for each archive, in the order of `folders`, as `(destination,
/// file in the mod)`.
fn renumbered(m: &InstalledMod, folders: &[String]) -> Vec<(RelPath, RelPath)> {
    let mut next: BTreeMap<String, u32> = BTreeMap::new();
    let mut files = Vec::new();
    for folder in folders {
        // Each patch's parts, by archive and number, so they stay together.
        let mut patches: BTreeMap<(String, u32), [Option<&RelPath>; 3]> = BTreeMap::new();
        for f in &m.files {
            let parent = f.rel.parent().map(|p| p.as_str().to_lowercase());
            if parent.as_deref().unwrap_or("") != folder {
                continue;
            }
            if let Some(name) = PatchName::parse(f.rel.file_name()) {
                patches.entry((name.archive, name.index)).or_default()[name.part]
                    .get_or_insert(&f.rel);
            }
        }
        for ((archive, _), parts) in patches {
            let n = next.entry(archive.clone()).or_insert(0);
            for (suffix, rel) in PARTS.iter().zip(parts) {
                if let Some(rel) = rel
                    && let Ok(dst) = RelPath::new(&format!("{archive}.patch_{n}{suffix}"))
                {
                    files.push((dst, rel.clone()));
                }
            }
            *n += 1;
        }
    }
    files
}

impl ModTransform for Manifest {
    fn applies(&self, _: &ModContext, m: &ModPeek) -> bool {
        m.has_near_top(MANIFEST)
    }

    fn transform(&self, ctx: &ModContext, m: &InstalledMod) -> Result<Transformed> {
        let Some(read) = Read::from(m)? else {
            return Ok(as_packed(m));
        };
        let picked: Saved = ctx.state()?;
        Ok(Transformed {
            files: renumbered(m, &read.folders(&picked)),
            warnings: Vec::new(),
        })
    }
}

/// `m`'s files, untouched.
fn as_packed(m: &InstalledMod) -> Transformed {
    Transformed {
        files: m
            .files
            .iter()
            .map(|f| (f.rel.clone(), f.rel.clone()))
            .collect(),
        warnings: Vec::new(),
    }
}

fn error(message: String) -> Error {
    Error(message)
}
