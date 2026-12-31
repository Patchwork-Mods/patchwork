//! FTL: Faster Than Light support as a WebAssembly extension: the built-in
//! `patchwork-ftl` deployer, written against `patchwork-ext`. It's step 3
//! of the WebAssembly plan (docs/design/extensions.md): a build that does
//! real work (reading the game's archive, patching XML, writing an archive
//! the size of the game's), to see how its speed compares with native.
//!
//! It keeps as close to the built-in one as it can, and the comments that
//! explain the game are there. `xml`, `patch` and `bps` are the built-in
//! crate's own files; `pkg` is too, but with mods' files read through
//! patchwork. What's different here:
//!
//! - The game's files are read with `GameFiles::open` and mods' with
//!   `InstalledMod::open`, a piece at a time, rather than from their
//!   paths, which the extension can't see.
//! - `.ftl` files in mods are unpacked into `/cache` as before, and read
//!   from there.
//! - The `data/FTL` script it writes is made executable by patchwork
//!   (`BuildContext::set_executable`), since WASI can't.

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufReader, Read, Write as _};
use std::path::{Path, PathBuf};

use patchwork_ext::{
    BuildContext, ContentHash, DeployContext, Deployer, DesiredState, Dest, Error, Extension,
    GameFiles, HostFile, InstalledMod, ModFile, Placement, Registrar, RelPath, Result, Src, tr,
};

#[path = "../../../crates/patchwork-ftl/src/bps.rs"]
pub mod bps;
#[path = "../../../crates/patchwork-ftl/src/patch.rs"]
pub mod patch;
pub mod pkg;
#[path = "../../../crates/patchwork-ftl/src/xml.rs"]
pub mod xml;

use patch::Doc;
use pkg::Data;

pub struct Ftl;

impl Extension for Ftl {
    fn id(&self) -> &'static str {
        "ftl"
    }

    fn messages(&self) -> &'static [(&'static str, &'static str)] {
        &[(
            "en-US",
            include_str!("../../../crates/patchwork-ftl/locales/en-US/ftl.ftl"),
        )]
    }

    fn register(&self, ext: &mut Registrar) {
        ext.deployer(FtlDeployer);
    }
}

patchwork_ext::export!(Ftl);

pub struct FtlDeployer;

/// Where the game keeps its archive: Linux, Windows and macOS.
const ARCHIVES: [&str; 3] = [
    "data/ftl.dat",
    "ftl.dat",
    "FTL.app/Contents/Resources/ftl.dat",
];

/// The folders of a mod that go into the archive.
const INSTALLED: [&str; 4] = ["data", "audio", "fonts", "img"];

/// The folder of a mod with its description, which isn't installed.
const APPENDIX: &str = "mod-appendix";

/// Shown as the mod the archive comes from.
const BUILT_BY: &str = "FTL mods";

/// The built archive, in the build's output.
const BUILT: &str = "ftl.dat";

/// The Windows game's exe, which Hyperspace's DLLs go next to.
const WINDOWS_EXE: &str = "FTLGame.exe";

/// The Linux game's 64-bit binary, which Hyperspace's `.so`s go next to,
/// and the script that starts it.
const LINUX_BINARY: &str = "data/FTL.amd64";
const LINUX_SCRIPT: &str = "data/FTL";

/// The size of Steam's `FTL.amd64`, which is 1.6.13; GOG's and Humble's
/// are 1.6.12.
const STEAM_LINUX_SIZE: u64 = 72_443_660;

/// Where Hyperspace's rollback patches can be downloaded as a mod.
const ROLLBACK_URL: &str =
    "https://github.com/FTL-Hyperspace/FTL-Version-Rollback/archive/refs/heads/main.zip";

/// The size and CRC32 of each `FTLGame.exe` the rollback patches make:
/// Steam's, GOG's, Epic's, EA's and Humble's 1.6.9, then Origin's and the
/// Microsoft Store's.
const ROLLED_BACK: [(u64, u32); 6] = [
    (5_168_640, 0xb0d0_39f4),
    (5_168_640, 0x413c_9ddd),
    (5_168_640, 0xaef1_bef7),
    (5_168_640, 0x99fb_6231),
    (24_762_981, 0x7036_a765),
    (125_087_845, 0x3770_2bf9),
];

fn rel(path: &str) -> RelPath {
    RelPath::new(path).unwrap()
}

/// The copy of the game a mod's own code (Hyperspace's) has to be for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Platform {
    Windows,
    /// The native Linux build, with its version.
    Linux(&'static str),
}

impl Platform {
    fn of(game: &GameFiles) -> Result<Option<Self>> {
        if game.info(&rel(WINDOWS_EXE))?.is_some() {
            return Ok(Some(Platform::Windows));
        }
        let Some(binary) = game.info(&rel(LINUX_BINARY))? else {
            return Ok(None);
        };
        let steam = binary.size == STEAM_LINUX_SIZE;
        Ok(Some(Platform::Linux(if steam {
            "1.6.13"
        } else {
            "1.6.12"
        })))
    }

    /// Which platform a mod's file (by its name) is code for, if it's code.
    fn of_file(name: &str) -> Option<Self> {
        let name = name.to_ascii_lowercase();
        if name.ends_with(".dll") {
            Some(Platform::Windows)
        } else if name.ends_with(".so") || name.contains(".so.") {
            Some(Platform::Linux(""))
        } else {
            None
        }
    }

    fn same_kind(self, other: Self) -> bool {
        matches!(
            (self, other),
            (Platform::Windows, Platform::Windows) | (Platform::Linux(_), Platform::Linux(_))
        )
    }

    fn name(self) -> &'static str {
        match self {
            Platform::Windows => "Windows",
            Platform::Linux(_) => "Linux",
        }
    }

    /// The folder its code goes in.
    fn dir(self) -> &'static str {
        match self {
            Platform::Windows => "",
            Platform::Linux(_) => "data/",
        }
    }
}

/// The game version a `Hyperspace.<version>.amd64.so` is for.
fn hyperspace_so_version(name: &str) -> Option<&str> {
    let lower = name.to_ascii_lowercase();
    if !lower.starts_with("hyperspace.") || !lower.ends_with(".amd64.so") {
        return None;
    }
    let version = &name["hyperspace.".len()..name.len() - ".amd64.so".len()];
    (!version.is_empty() && version.chars().all(|c| c.is_ascii_digit() || c == '.'))
        .then_some(version)
}

/// The game's `data/FTL` script, made to preload `preload` (a file next
/// to it). `None` if it has no `exec` line to put that before. See the
/// built-in extension for why it's done this way.
fn preloading_script(script: &str, preload: &str) -> Option<String> {
    let mut lines: Vec<&str> = script.split_inclusive('\n').collect();
    let at = lines
        .iter()
        .rposition(|l| l.trim_start().starts_with("exec "))?;
    let added = format!(
        "# Added by patchwork for Hyperspace.\n\
         patchwork_dir=\"$(dirname \"$(readlink -f \"$0\")\")\"\n\
         export LD_LIBRARY_PATH=\"$patchwork_dir${{LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}}\"\n\
         export LD_PRELOAD=\"{preload}${{LD_PRELOAD:+:$LD_PRELOAD}}\"\n"
    );
    lines.insert(at, &added);
    Some(lines.concat())
}

/// The game's archive: where it goes, and the unpatched copy to start
/// from (ftlman's `.vanilla` if there is one).
fn locate(game: &GameFiles) -> Result<Option<(RelPath, RelPath)>> {
    for path in ARCHIVES {
        let archive = rel(path);
        if game.info(&archive)?.is_none() {
            continue;
        }
        let vanilla = rel(&format!("{archive}.vanilla"));
        let base = if game.info(&vanilla)?.is_some() {
            vanilla
        } else {
            archive.clone()
        };
        return Ok(Some((archive, base)));
    }
    Ok(None)
}

fn io(e: std::io::Error) -> Error {
    Error(e.to_string())
}

impl Deployer for FtlDeployer {
    fn kind(&self) -> &str {
        "ftl"
    }

    /// Everything's in [`Deployer::build`], since every mod ends up in the
    /// one archive.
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
        let mut desired = DesiredState::default();
        if mods.is_empty() {
            return Ok(desired);
        }
        let (archive, base) = locate(&build.game)?.ok_or_else(|| Error(tr!("ftl-no-dat")))?;
        build.building(tr!("ftl-reading-dat"));
        let mut base_file = build
            .game
            .open(&base)?
            .ok_or_else(|| Error(tr!("ftl-no-dat")))?;
        let index = pkg::read_index(&mut BufReader::with_capacity(1 << 20, &mut base_file))
            .map_err(|e| Error(format!("{base}: {e}")))?;
        let mut files = Files::new(base_file, index);
        let platform = Platform::of(&build.game)?;
        let mut preload = None;
        let mut rollbacks = Vec::new();
        let mut hyperspace = None;
        for m in mods {
            build.building(m.name.clone());
            let entries = mod_entries(m, build.cache)?;
            let before = desired.warnings.len();
            files
                .apply(&entries, &mut desired.warnings)
                .map_err(|e| Error(format!("{}: {e}", m.name)))?;
            for w in &mut desired.warnings[before..] {
                *w = format!("{}: {w}", m.name);
            }
            let code = code(m, platform, &mut desired, &mut preload);
            let patches = rollback_patches(m);
            if code
                && platform == Some(Platform::Windows)
                && m.files
                    .iter()
                    .any(|f| f.rel.file_name().eq_ignore_ascii_case("Hyperspace.dll"))
            {
                hyperspace = Some(m.name.clone());
            }
            let has_patches = !patches.is_empty();
            if has_patches {
                rollbacks.push((m, patches));
            }
            if !code && !has_patches && !entries.iter().any(|(rel, _)| installed(rel)) {
                desired
                    .warnings
                    .push(tr!("ftl-nothing", name = m.name.as_str()));
            }
        }
        build.building("writing ftl.dat");
        let out = build.out.join(BUILT);
        let (mut base_file, finished) = files.finish();
        pkg::write(&out, Some(&mut base_file), &finished)
            .map_err(|e| Error(format!("{}: {e}", out.display())))?;
        desired.placements.push(Placement {
            dst: Dest::game(archive),
            src: Src::Built(rel(BUILT)),
            mod_name: BUILT_BY.to_owned(),
        });
        if let Some((so, mod_name)) = preload {
            preload_script(build, &so, mod_name, &mut desired)?;
        }
        roll_back(build, platform, &rollbacks, hyperspace, &mut desired)?;
        Ok(desired)
    }

    /// The size and modification time of the archive mods are applied to.
    fn fingerprint(&self, _: &DeployContext, game: &GameFiles) -> Result<Option<ContentHash>> {
        let Some((archive, base)) = locate(game)? else {
            return Ok(None);
        };
        let mut key = format!("{archive} {}", stamp(game, &base)?);
        // Which copy of the game it is, for Hyperspace's code, and the
        // script that's changed to load it.
        for other in [WINDOWS_EXE, LINUX_BINARY, LINUX_SCRIPT] {
            if game.info(&rel(other))?.is_some() {
                key.push_str(&format!("\n{other} {}", stamp(game, &rel(other))?));
            }
        }
        Ok(Some(ContentHash::of(key.as_bytes())))
    }
}

/// The size and modification time of the game's file `path` (not where it
/// is; see the built-in extension).
fn stamp(game: &GameFiles, path: &RelPath) -> Result<String> {
    let info = game
        .info(path)?
        .ok_or_else(|| Error(format!("the game has no {path}")))?;
    Ok(format!("{} {}", info.size, info.modified))
}

/// Replaces the game's `data/FTL` script with one that preloads `so`.
fn preload_script(
    build: &BuildContext,
    so: &str,
    mod_name: String,
    desired: &mut DesiredState,
) -> Result<()> {
    let script_rel = rel(LINUX_SCRIPT);
    let Some(mut file) = build.game.open(&script_rel)? else {
        desired.warnings.push(tr!(
            "ftl-no-script",
            name = mod_name.as_str(),
            script = LINUX_SCRIPT,
            library = so
        ));
        return Ok(());
    };
    let mut script = String::new();
    file.read_to_string(&mut script)
        .map_err(|e| Error(format!("{LINUX_SCRIPT}: {e}")))?;
    let Some(script) = preloading_script(&script, so) else {
        desired.warnings.push(format!(
            "{mod_name}: {LINUX_SCRIPT} isn't the script it's expected to be, \
             so it wasn't changed to load {so}"
        ));
        return Ok(());
    };
    let out = build.out.join("FTL");
    fs::write(&out, script).map_err(io)?;
    build.set_executable(&rel("FTL"))?;
    desired.placements.push(Placement {
        dst: Dest::game(script_rel),
        src: Src::Built(rel("FTL")),
        mod_name,
    });
    Ok(())
}

/// Rolls the Windows game's exe back to 1.6.9 with the first of the
/// `rollbacks` patches (by mod, then by name) that's for it, or warns that
/// `hyperspace` (the mod with Hyperspace's DLLs) needs it to be.
fn roll_back(
    build: &BuildContext,
    platform: Option<Platform>,
    rollbacks: &[(&InstalledMod, Vec<&ModFile>)],
    hyperspace: Option<String>,
    desired: &mut DesiredState,
) -> Result<()> {
    if rollbacks.is_empty() && hyperspace.is_none() {
        return Ok(());
    }
    if platform != Some(Platform::Windows) {
        for (m, _) in rollbacks {
            desired.warnings.push(match platform {
                Some(platform) => tr!(
                    "ftl-rollback-unused",
                    name = m.name.as_str(),
                    system = platform.name()
                ),
                None => tr!("ftl-rollback-unused-other", name = m.name.as_str()),
            });
        }
        return Ok(());
    }
    let exe_rel = rel(WINDOWS_EXE);
    let Some(mut file) = build.game.open(&exe_rel)? else {
        return Ok(());
    };
    let mut exe = Vec::new();
    file.read_to_end(&mut exe)
        .map_err(|e| Error(format!("{WINDOWS_EXE}: {e}")))?;
    let (size, crc) = (exe.len() as u64, crc32fast::hash(&exe));
    if ROLLED_BACK.contains(&(size, crc)) {
        return Ok(());
    }
    for (m, patches) in rollbacks {
        let mut made = None;
        for file in patches {
            let bytes = m.read(file)?;
            let patch = match bps::Patch::parse(&bytes) {
                Ok(patch) => patch,
                Err(e) => {
                    desired
                        .warnings
                        .push(format!("{}: {}: {e}", m.name, file.rel));
                    continue;
                }
            };
            if patch.target_size == size && patch.target_crc == crc {
                // Already what this patch makes, if it's not in the list
                // above.
                return Ok(());
            }
            if made.is_none() && patch.applies_to(&exe) {
                build.building(tr!(
                    "ftl-rolling-back",
                    exe = WINDOWS_EXE,
                    patch = file.rel.file_name()
                ));
                made = Some(
                    patch
                        .apply(&exe)
                        .map_err(|e| Error(format!("{}: {}: {e}", m.name, file.rel)))?,
                );
            }
        }
        if let Some(made) = made {
            let out = build.out.join(WINDOWS_EXE);
            fs::write(&out, made).map_err(io)?;
            desired.placements.push(Placement {
                dst: Dest::game(exe_rel),
                src: Src::Built(rel(WINDOWS_EXE)),
                mod_name: m.name.clone(),
            });
            return Ok(());
        }
        desired.warnings.push(tr!(
            "ftl-no-rollback-patch",
            name = m.name.as_str(),
            exe = WINDOWS_EXE
        ));
    }
    if rollbacks.is_empty()
        && let Some(hyperspace) = hyperspace
    {
        desired.warnings.push(tr!(
            "ftl-needs-rollback",
            name = hyperspace.as_str(),
            exe = WINDOWS_EXE,
            url = ROLLBACK_URL
        ));
    }
    Ok(())
}

/// `m`'s BPS patches (which roll the game back), by name, if it has any
/// outside the folders that go into the archive.
fn rollback_patches(m: &InstalledMod) -> Vec<&ModFile> {
    let mut patches: Vec<&ModFile> = m
        .files
        .iter()
        .filter(|f| !installed(f.rel.as_str()))
        .filter(|f| f.rel.file_name().to_ascii_lowercase().ends_with(".bps"))
        .collect();
    patches.sort_by(|a, b| a.rel.as_str().cmp(b.rel.as_str()));
    patches
}

/// Places `m`'s code (Hyperspace's DLLs or `.so`s) that's for `platform`,
/// noting the Hyperspace `.so` for the game's `data/FTL` to preload.
/// Returns whether anything was placed, and warns if the mod only has code
/// for another platform.
fn code(
    m: &InstalledMod,
    platform: Option<Platform>,
    desired: &mut DesiredState,
    preload: &mut Option<(String, String)>,
) -> bool {
    let mut placed = false;
    let mut other = None;
    let mut versions = Vec::new();
    for file in &m.files {
        let path = file.rel.as_str();
        let name = file.rel.file_name();
        let Some(kind) = Platform::of_file(name) else {
            continue;
        };
        if installed(path) {
            continue;
        }
        let Some(platform) = platform else {
            continue;
        };
        if !kind.same_kind(platform) {
            other = Some(kind);
            continue;
        }
        if let Platform::Linux(game) = platform
            && let Some(version) = hyperspace_so_version(name)
        {
            versions.push(version.to_owned());
            if version != game {
                continue;
            }
            *preload = Some((name.to_owned(), m.name.clone()));
        }
        let dst = format!("{}{name}", platform.dir());
        desired.placements.push(Placement {
            dst: Dest::game(rel(&dst)),
            src: m.src(file),
            mod_name: m.name.clone(),
        });
        placed = true;
    }
    if let Some(Platform::Linux(game)) = platform
        && !versions.is_empty()
        && !versions.iter().any(|v| v == game)
    {
        desired.warnings.push(tr!(
            "ftl-hyperspace-version",
            name = m.name.as_str(),
            versions = patchwork_ext::or_list(&versions),
            version = game.to_string()
        ));
    }
    if let (Some(platform), Some(other), false) = (platform, other, placed) {
        desired.warnings.push(tr!(
            "ftl-other-system",
            name = m.name.as_str(),
            other = other.name(),
            system = platform.name()
        ));
    }
    placed
}

/// Whether a mod's file (by its path in the mod) goes into the archive.
fn installed(rel: &str) -> bool {
    rel.split_once('/')
        .is_some_and(|(top, _)| INSTALLED.iter().any(|i| top.eq_ignore_ascii_case(i)))
}

/// A mod's files, as their paths from the mod's top and where they are.
/// `.ftl` files at the mod's top are unpacked (into `cache`) and their
/// files included, and if the rest are all in one folder without any mod
/// folders, they're taken from inside it.
fn mod_entries(m: &InstalledMod, cache: &Path) -> Result<Vec<(String, Data)>> {
    let mut nested = Vec::new();
    let mut plain = Vec::new();
    for file in &m.files {
        let path = file.rel.as_str();
        if !path.contains('/') && path.to_ascii_lowercase().ends_with(".ftl") {
            let dir = cache.join("unpacked").join(&m.hash).join(path);
            unpack(m.open(file)?, path, &dir)?;
            for (rel, src) in walk(&dir)? {
                nested.push((rel, Data::File(src)));
            }
        } else {
            plain.push((
                path.to_owned(),
                Data::Mod {
                    hash: m.hash.clone(),
                    rel: file.rel.clone(),
                },
            ));
        }
    }
    let is_mod_folder = |rel: &str| {
        installed(rel)
            || rel
                .split_once('/')
                .is_some_and(|(top, _)| top.eq_ignore_ascii_case(APPENDIX))
    };
    if !plain.iter().any(|(rel, _)| is_mod_folder(rel)) {
        let top = |rel: &str| rel.split_once('/').map(|(t, _)| t.to_owned());
        if let Some(Some(first)) = plain.first().map(|(rel, _)| top(rel))
            && plain
                .iter()
                .all(|(rel, _)| top(rel).as_deref() == Some(&first))
        {
            for (rel, _) in &mut plain {
                *rel = rel[first.len() + 1..].to_owned();
            }
        }
    }
    nested.extend(plain);
    Ok(nested)
}

/// Unpacks the zip `archive` (`name` in its mod) into `dir`, unless that's
/// been done.
fn unpack(archive: HostFile, name: &str, dir: &Path) -> Result<()> {
    if dir.is_dir() {
        return Ok(());
    }
    let tmp = dir.with_extension("partial");
    let _ = fs::remove_dir_all(&tmp);
    let bad = |e: zip::result::ZipError| Error(format!("{name}: {e}"));
    let mut zip = zip::ZipArchive::new(BufReader::with_capacity(1 << 20, archive)).map_err(bad)?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(bad)?;
        let Some(path) = entry.enclosed_name() else {
            continue;
        };
        if entry.is_dir() {
            continue;
        }
        let path = tmp.join(path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(io)?;
        }
        let mut out = fs::File::create(&path).map_err(io)?;
        std::io::copy(&mut entry, &mut out).map_err(|e| Error(format!("{name}: {e}")))?;
        out.flush().map_err(io)?;
    }
    fs::create_dir_all(&tmp).map_err(io)?;
    fs::rename(&tmp, dir).map_err(io)?;
    Ok(())
}

/// Every file under `dir`, by its path from there with `/`s.
fn walk(dir: &Path) -> Result<Vec<(String, PathBuf)>> {
    let mut files = Vec::new();
    let mut dirs = vec![dir.to_owned()];
    while let Some(d) = dirs.pop() {
        for entry in fs::read_dir(&d).map_err(io)? {
            let path = entry.map_err(io)?.path();
            if path.is_dir() {
                dirs.push(path);
            } else if let Ok(rel) = path.strip_prefix(dir) {
                let rel: Vec<_> = rel
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy())
                    .collect();
                files.push((rel.join("/"), path));
            }
        }
    }
    files.sort();
    Ok(files)
}

/// What a file in the archive will have.
enum Content {
    Data(Data),
    /// A file being patched.
    Doc(Doc),
}

/// What a mod's file does.
enum Change<'a> {
    Replace(String, Data),
    Append(String, &'a Data),
    RawAppend(String, &'a Data),
}

/// The suffixes a mod's file can have, after the `.xml` its target has.
const APPEND: [&str; 2] = [".xml.append", ".append.xml"];
const RAW_APPEND: [&str; 2] = [".xml.rawappend", ".rawappend.xml"];
const RAW_CLOBBER: [&str; 2] = [".xml.rawclobber", ".rawclobber.xml"];

/// `rel` without one of `suffixes` (ignoring case), with `.xml` instead.
fn target(rel: &str, suffixes: &[&str]) -> Option<String> {
    let lower = rel.to_ascii_lowercase();
    suffixes
        .iter()
        .find(|s| lower.ends_with(*s))
        .map(|s| format!("{}.xml", &rel[..rel.len() - s.len()]))
}

fn change<'a>(rel: &str, src: &'a Data) -> std::result::Result<Option<Change<'a>>, String> {
    if !installed(rel)
        || rel
            .rsplit('/')
            .next()
            .is_some_and(|n| n.eq_ignore_ascii_case(".DS_Store"))
    {
        return Ok(None);
    }
    Ok(Some(if let Some(t) = target(rel, &APPEND) {
        Change::Append(t, src)
    } else if let Some(t) = target(rel, &RAW_APPEND) {
        Change::RawAppend(t, src)
    } else if let Some(t) = target(rel, &RAW_CLOBBER) {
        Change::Replace(t, src.clone())
    } else if rel.to_ascii_lowercase().ends_with(".txt") {
        let bytes = src.read().map_err(|e| format!("{}: {e}", src.name()))?;
        let text = xml::decode(&bytes);
        Change::Replace(rel.to_owned(), Data::Bytes(crlf(text.as_bytes())))
    } else {
        Change::Replace(rel.to_owned(), src.clone())
    }))
}

/// `bytes` with every line ending as `\r\n`.
fn crlf(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len() + bytes.len() / 32);
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\r' => {
                out.extend_from_slice(b"\r\n");
                if bytes.get(i + 1) == Some(&b'\n') {
                    i += 1;
                }
            }
            b'\n' => out.extend_from_slice(b"\r\n"),
            b => out.push(b),
        }
        i += 1;
    }
    out
}

/// The archive being built: each file by its lowercased path, with its
/// path as spelled.
struct Files {
    base: HostFile,
    files: BTreeMap<String, (String, Content)>,
}

impl Files {
    fn new(base: HostFile, index: Vec<pkg::Entry>) -> Self {
        let files = index
            .into_iter()
            .map(|e| {
                let data = Data::Base {
                    offset: e.offset,
                    size: e.size,
                };
                (e.path.to_ascii_lowercase(), (e.path, Content::Data(data)))
            })
            .collect();
        Self { base, files }
    }

    fn set(&mut self, path: String, content: Content) {
        let key = path.to_ascii_lowercase();
        match self.files.get_mut(&key) {
            Some(existing) => existing.1 = content,
            None => {
                self.files.insert(key, (path, content));
            }
        }
    }

    /// The text of the file at `path`, if there is one.
    fn text(&mut self, path: &str) -> std::result::Result<Option<String>, String> {
        let Some((_, content)) = self.files.get(&path.to_ascii_lowercase()) else {
            return Ok(None);
        };
        let bytes = match content {
            Content::Doc(doc) => return Ok(Some(doc.write())),
            Content::Data(Data::Base { offset, size }) => {
                pkg::read_entry(&mut self.base, *offset, *size).map_err(|e| e.to_string())?
            }
            Content::Data(data) => data.read().map_err(|e| format!("{}: {e}", data.name()))?,
        };
        Ok(Some(xml::decode(&bytes)))
    }

    /// Applies one mod's files: first the ones that replace files, then the
    /// ones that patch them.
    fn apply(
        &mut self,
        entries: &[(String, Data)],
        warnings: &mut Vec<String>,
    ) -> std::result::Result<(), String> {
        let mut changes = Vec::new();
        for (rel, src) in entries {
            if let Some(change) = change(rel, src)? {
                changes.push((rel, change));
            }
        }
        changes.sort_by_key(|(_, c)| !matches!(c, Change::Replace(..)));
        for (rel, change) in changes {
            let read = |src: &Data| {
                src.read()
                    .map(|b| xml::decode(&b))
                    .map_err(|e| format!("{rel}: {e}"))
            };
            match change {
                Change::Replace(path, data) => self.set(path, Content::Data(data)),
                Change::Append(path, src) => {
                    let patch = read(src)?;
                    let key = path.to_ascii_lowercase();
                    let mut doc = match self.files.get_mut(&key) {
                        Some((_, content @ Content::Doc(_))) => {
                            let empty = Content::Data(Data::Bytes(Vec::new()));
                            let Content::Doc(doc) = std::mem::replace(content, empty) else {
                                unreachable!()
                            };
                            doc
                        }
                        _ => Doc::parse(&self.text(&path)?.unwrap_or_default()),
                    };
                    let mut found = Vec::new();
                    doc.append(&patch, &mut found)
                        .map_err(|e| format!("{rel}: {e}"))?;
                    warnings.extend(found.into_iter().map(|w| format!("{rel}: {w}")));
                    self.set(path, Content::Doc(doc));
                }
                Change::RawAppend(path, src) => {
                    let patch = read(src)?;
                    let base = self.text(&path)?.unwrap_or_default();
                    let text = patch::raw_append(&base, &patch);
                    self.set(path, Content::Data(Data::Bytes(text.into_bytes())));
                }
            }
        }
        Ok(())
    }

    /// The base archive, and every file, ready to [`pkg::write`].
    fn finish(self) -> (HostFile, Vec<(String, Data)>) {
        let files = self
            .files
            .into_values()
            .map(|(path, content)| match content {
                Content::Data(data) => (path, data),
                Content::Doc(doc) => (path, Data::Bytes(doc.write().into_bytes())),
            })
            .collect();
        (self.base, files)
    }
}
