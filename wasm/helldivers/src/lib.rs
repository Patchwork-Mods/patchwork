//! HELLDIVERS 2 support as a WebAssembly extension: the same deployer,
//! check and manifest transform as the built-in `patchwork-helldivers`,
//! written against `patchwork-ext`. It's the first extension ported, to try
//! the WebAssembly interface out (see docs/design/extensions.md), so it
//! keeps as close to the built-in one as it can; the comments that explain
//! the game are there.
//!
//! Not ported yet: the manifest's options form (`ModOptions`), which the
//! interface doesn't have. The transform still uses whatever picks are
//! saved, and the first of everything otherwise.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;

use patchwork_ext::{
    BuildContext, Check, CheckContext, ContentHash, DeployContext, Deployer, DesiredState, Dest,
    Error, Extension, GameFiles, InstalledMod, ModFile, Placement, Problem, Registrar, RelPath,
    Result, Src, tr,
};

mod manifest;

pub struct Helldivers;

impl Extension for Helldivers {
    fn id(&self) -> &'static str {
        "helldivers"
    }

    fn messages(&self) -> &'static [(&'static str, &'static str)] {
        &[("en-US", include_str!("../locales/en-US/helldivers.ftl"))]
    }

    fn register(&self, ext: &mut Registrar) {
        ext.deployer(HelldiversDeployer)
            .mod_transform("manifest", manifest::Manifest)
            .check("variants", Variants);
    }
}

patchwork_ext::export!(Helldivers);

pub struct HelldiversDeployer;

/// Where the game's archives are, in its folder.
const DATA: &str = "data";

/// The empty file placed for a patch's missing parts, in the build's output.
const EMPTY: &str = "empty";

/// The three files a patch is made of, in the order they're placed.
const PARTS: [&str; 3] = ["", ".gpu_resources", ".stream"];

/// A patch file's name, taken apart.
#[derive(Debug, PartialEq, Eq)]
struct PatchName {
    /// The archive it patches, lowercased.
    archive: String,
    index: u32,
    /// Which of [`PARTS`] it is.
    part: usize,
}

impl PatchName {
    /// `<archive>.patch_<n>`, optionally followed by `.gpu_resources` or
    /// `.stream`, where the archive's name is 16 letters or digits.
    fn parse(name: &str) -> Option<Self> {
        let name = name.to_ascii_lowercase();
        let (archive, rest) = name.split_once('.')?;
        if archive.len() != 16 || !archive.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return None;
        }
        let rest = rest.strip_prefix("patch_")?;
        let (digits, part) = match rest.split_once('.') {
            Some((digits, suffix)) => {
                let part = PARTS[1..].iter().position(|p| &p[1..] == suffix)? + 1;
                (digits, part)
            }
            None => (rest, 0),
        };
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        Some(Self {
            archive: archive.to_owned(),
            index: digits.parse().ok()?,
            part,
        })
    }
}

fn data() -> RelPath {
    RelPath::new(DATA).unwrap()
}

/// The patches the game ships itself, as the number each archive's first
/// mod patch has to have.
fn game_patches(game: &GameFiles) -> Result<HashMap<String, u32>> {
    let mut next = HashMap::new();
    for rel in game.list(Some(&data()))? {
        if let Some(name) = PatchName::parse(rel.file_name()) {
            let n = next.entry(name.archive).or_insert(0);
            *n = (*n).max(name.index + 1);
        }
    }
    Ok(next)
}

/// One of a mod's patches: its files, by part.
type Patch<'a> = [Option<&'a ModFile>; 3];

/// A mod's patches, by the folder they're in, the archive and their own
/// number, so iterating gives the order they're deployed in.
fn patches(m: &InstalledMod) -> BTreeMap<(String, String, u32), Patch<'_>> {
    let mut patches: BTreeMap<_, Patch<'_>> = BTreeMap::new();
    for file in &m.files {
        let Some(name) = PatchName::parse(file.rel.file_name()) else {
            continue;
        };
        let folder = file.rel.parent().map(|p| p.to_string()).unwrap_or_default();
        let patch = patches
            .entry((folder, name.archive, name.index))
            .or_default();
        patch[name.part].get_or_insert(file);
    }
    patches
}

impl Deployer for HelldiversDeployer {
    fn kind(&self) -> &str {
        "helldivers"
    }

    /// Everything's done in [`Deployer::build`], since the numbers depend
    /// on the patches the game already has.
    fn plan(&self, _: &DeployContext, _: &[InstalledMod]) -> Result<DesiredState> {
        Ok(DesiredState::default())
    }

    fn builds(&self, _: &DeployContext) -> bool {
        true
    }

    fn build(
        &self,
        _: &DeployContext,
        build: &BuildContext,
        mods: &[InstalledMod],
    ) -> Result<DesiredState> {
        let mut next = game_patches(&build.game)?;
        let mut desired = DesiredState::default();
        let mut empty = false;
        for m in mods {
            let patches = patches(m);
            if patches.is_empty() {
                desired
                    .warnings
                    .push(tr!("helldivers-no-patches", name = m.name.as_str()));
                continue;
            }
            for ((_, archive, _), files) in &patches {
                let n = next.entry(archive.clone()).or_insert(0);
                for (part, file) in PARTS.iter().zip(files) {
                    let dst = RelPath::new(&format!("{DATA}/{archive}.patch_{n}{part}"))?;
                    let src = match file {
                        Some(file) => m.src(file),
                        None => {
                            empty = true;
                            Src::Built(RelPath::new(EMPTY).unwrap())
                        }
                    };
                    desired.placements.push(Placement {
                        dst: Dest::game(dst),
                        src,
                        mod_name: m.name.clone(),
                    });
                }
                *n += 1;
            }
        }
        if empty {
            let path = build.out.join(EMPTY);
            fs::write(&path, []).map_err(|e| Error(format!("{}: {e}", path.display())))?;
        }
        Ok(desired)
    }

    /// The names of the patches the game ships itself, which decide where
    /// mods' numbering starts.
    fn fingerprint(&self, _: &DeployContext, game: &GameFiles) -> Result<Option<ContentHash>> {
        let mut names: Vec<_> = game
            .list(Some(&data()))?
            .into_iter()
            .filter(|rel| PatchName::parse(rel.file_name()).is_some())
            .map(|rel| rel.file_name().to_owned())
            .collect();
        names.sort();
        Ok(Some(ContentHash::of(names.join("\n").as_bytes())))
    }
}

/// Mods with the same patches in more than one folder and no manifest to
/// pick between them with: they're all deployed.
pub struct Variants;

impl Check for Variants {
    fn check(&self, _: &CheckContext, mods: &[InstalledMod]) -> Vec<Problem> {
        mods.iter()
            .filter(|m| manifest::find(&m.files).is_none())
            .filter_map(|m| {
                let mut by_archive: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
                for (folder, archive, _) in patches(m).into_keys() {
                    by_archive.entry(archive).or_default().insert(folder);
                }
                let folders: BTreeSet<String> = by_archive
                    .into_values()
                    .filter(|f| f.len() > 1)
                    .flatten()
                    .collect();
                if folders.is_empty() {
                    return None;
                }
                // Patches are numbered by folder, so the last one wins.
                let last = folders.last()?;
                let quoted = |f: &str| match f.is_empty() {
                    true => tr!("helldivers-top-folder"),
                    false => tr!("helldivers-folder", name = f),
                };
                const SHOWN: usize = 4;
                let names: Vec<String> = folders.iter().map(|f| quoted(f)).collect();
                Some(
                    Problem::warning(tr!(
                        "helldivers-variants",
                        name = m.name.as_str(),
                        folders = patchwork_ext::and_list_more(&names, SHOWN),
                        last = quoted(last)
                    ))
                    .about_mod(&m.name),
                )
            })
            .collect()
    }
}
