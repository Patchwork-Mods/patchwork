//! Mod loaders set up by an installer, as Forge and NeoForge are.
//!
//! Their installer is a jar with two files that say what it does. One,
//! `version.json`, is a profile in the same form as Mojang's, inheriting
//! from the vanilla one, like a Fabric-style loader's. The other,
//! `install_profile.json`, lists "processors": Java programs from Maven to
//! run, one after another, which patch the game's jar into the one the
//! loader runs. Each is given arguments that name files in the libraries
//! folder (`[group:artifact:version]`), files in the installer (`/data/…`,
//! put in the runtime folder first) and values from the profile's `data`
//! (`{KEY}`). patchwork does what the installer would: it downloads the
//! libraries, copies out what's in the installer, and runs the client's
//! processors as setup steps (see [`Step`]).
//!
//! That's the form of every installer since Forge for Minecraft 1.12.2
//! (14.23.5.2851) and of all of NeoForge's. Older ones aren't set up.

use std::collections::{BTreeMap, HashSet};
use std::io::{Cursor, Read};

use patchwork_core::provision::{JavaStep, Launch, RuntimeFile, Setup, Step};
use patchwork_core::relpath::RelPath;
use patchwork_core::{Error, Result};
use serde::Deserialize;

use super::{EnvValue, Library, VersionJson, error, get_json, maven_path, rel};

/// Which loader's installer it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Kind {
    Forge,
    Neoforge,
}

const FORGE_MAVEN: &str = "https://maven.minecraftforge.net";
const FORGE_VERSIONS: &str =
    "https://files.minecraftforge.net/net/minecraftforge/forge/maven-metadata.json";
const FORGE_PROMOTIONS: &str =
    "https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json";
const NEOFORGE_MAVEN: &str = "https://maven.neoforged.net/releases";
const NEOFORGE_VERSIONS: &str =
    "https://maven.neoforged.net/api/maven/versions/releases/net/neoforged/neoforge";

/// The side of the game processors are run for.
const SIDE: &str = "client";
/// What the runtime folder is in a step's arguments.
const RUNTIME: &str = "${runtime}";

impl Kind {
    pub(super) fn name(self) -> &'static str {
        match self {
            Kind::Forge => "Forge",
            Kind::Neoforge => "NeoForge",
        }
    }

    /// Its versions for Minecraft `mc`, newest first, noting Forge's
    /// `recommended` and `latest` and NeoForge's `newest stable` and
    /// betas.
    pub(super) async fn versions(self, mc: &str) -> Result<Vec<EnvValue>> {
        match self {
            Kind::Forge => {
                let all: BTreeMap<String, Vec<String>> = get_json(FORGE_VERSIONS).await?;
                let promotions: Promotions = get_json(FORGE_PROMOTIONS).await?;
                Ok(forge_values(mc, &all, &promotions.promos))
            }
            Kind::Neoforge => {
                let all: NeoForgeVersions = get_json(NEOFORGE_VERSIONS).await?;
                Ok(neoforge_values(mc, &all.versions))
            }
        }
    }

    /// The version used for Minecraft `mc` if none is picked: Forge's
    /// recommended one, or NeoForge's newest stable one, or else the
    /// newest.
    pub(super) async fn default_version(self, mc: &str) -> Result<String> {
        let versions = self.versions(mc).await?;
        let noted = |note: &str| versions.iter().find(|v| v.note.as_deref() == Some(note));
        noted("recommended")
            .or_else(|| noted("newest stable"))
            .or_else(|| noted("latest"))
            .or(versions.first())
            .map(|v| v.value.clone())
            .ok_or_else(|| {
                error(format!(
                    "{} doesn't have a version for Minecraft {mc}",
                    self.name()
                ))
            })
    }

    /// Where its installer for `version` (as [`Kind::versions`] gives it)
    /// of Minecraft `mc` is.
    fn installer_url(self, mc: &str, version: &str) -> String {
        match self {
            Kind::Forge => {
                let full = format!("{mc}-{version}");
                format!("{FORGE_MAVEN}/net/minecraftforge/forge/{full}/forge-{full}-installer.jar")
            }
            Kind::Neoforge => format!(
                "{NEOFORGE_MAVEN}/net/neoforged/neoforge/{version}/neoforge-{version}-installer.jar"
            ),
        }
    }
}

#[derive(Debug, Deserialize)]
struct Promotions {
    promos: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
struct NeoForgeVersions {
    versions: Vec<String>,
}

/// Forge's versions for Minecraft `mc` out of `all` (Minecraft version →
/// full versions, oldest first), without the `<mc>-` they start with.
fn forge_values(
    mc: &str,
    all: &BTreeMap<String, Vec<String>>,
    promos: &BTreeMap<String, String>,
) -> Vec<EnvValue> {
    let prefix = format!("{mc}-");
    let recommended = promos.get(&format!("{mc}-recommended"));
    let latest = promos.get(&format!("{mc}-latest"));
    all.get(mc)
        .into_iter()
        .flatten()
        .rev()
        .filter_map(|full| full.strip_prefix(&prefix))
        .map(|v| {
            let value = EnvValue::new(v);
            if recommended.is_some_and(|r| r == v) {
                value.note("recommended")
            } else if latest.is_some_and(|l| l == v) {
                value.note("latest")
            } else {
                value
            }
        })
        .collect()
}

/// The start of NeoForge's versions for Minecraft `mc`. They're named
/// after it without the `1.`, padded to two numbers (`21.1.` for 1.21.1,
/// `21.0.` for 1.21), and after Minecraft's year-based versions, padded to
/// three (`26.1.0.` for 26.1). Snapshots have none.
fn neoforge_prefix(mc: &str) -> Option<String> {
    let numbers = |s: &str| {
        s.split('.')
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
    };
    if !numbers(mc) {
        return None;
    }
    let (rest, len) = match mc.strip_prefix("1.") {
        Some(rest) => (rest, 2),
        None => (mc, 3),
    };
    let mut parts: Vec<&str> = rest.split('.').collect();
    if parts.len() > len {
        return None;
    }
    parts.resize(len, "0");
    Some(format!("{}.", parts.join(".")))
}

/// NeoForge's versions for Minecraft `mc` out of `all` (oldest first).
/// Betas are named so, as in `21.4.0-beta`.
fn neoforge_values(mc: &str, all: &[String]) -> Vec<EnvValue> {
    let Some(prefix) = neoforge_prefix(mc) else {
        return Vec::new();
    };
    let mut newest_stable = true;
    all.iter()
        .rev()
        .filter(|v| v.starts_with(&prefix))
        .map(|v| {
            let value = EnvValue::new(v);
            if v.contains('-') {
                value.note("beta")
            } else if std::mem::take(&mut newest_stable) {
                value.note("newest stable")
            } else {
                value
            }
        })
        .collect()
}

/// An installer, as far as setting up from it goes.
pub(super) struct Installer {
    kind: Kind,
    /// The loader's version, as picked.
    version: String,
    url: String,
    size: u64,
    profile: InstallProfile,
    /// Its `version.json`.
    pub(super) json: VersionJson,
    /// The files in its `maven/` folder, by their path in a Maven
    /// repository: libraries it brings itself.
    maven: HashSet<String>,
}

#[derive(Debug, Deserialize)]
struct InstallProfile {
    /// The Minecraft version it's for.
    minecraft: String,
    /// Where its version file is in the installer.
    json: String,
    /// A library it brings to be put in the libraries folder as it is.
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    data: BTreeMap<String, Sided>,
    #[serde(default)]
    processors: Vec<Processor>,
    /// What the processors need.
    #[serde(default)]
    libraries: Vec<Library>,
}

#[derive(Debug, Deserialize)]
struct Sided {
    client: String,
}

#[derive(Debug, Deserialize)]
struct Processor {
    /// Which sides it's for; both if it doesn't say.
    #[serde(default)]
    sides: Option<Vec<String>>,
    jar: String,
    #[serde(default)]
    classpath: Vec<String>,
    #[serde(default)]
    args: Vec<String>,
    /// Files it makes and their sha1s, both as arguments are.
    #[serde(default)]
    outputs: BTreeMap<String, String>,
}

/// Downloads the installer of `kind`'s `version` for Minecraft `mc` and
/// reads what it does.
pub(super) async fn fetch(kind: Kind, mc: &str, version: &str) -> Result<Installer> {
    let url = kind.installer_url(mc, version);
    let bytes = get_bytes(&url).await?;
    let bad = |e: zip::result::ZipError| error(format!("{url} isn't an installer: {e}"));
    let mut zip = zip::ZipArchive::new(Cursor::new(&bytes)).map_err(bad)?;
    let read = |zip: &mut zip::ZipArchive<_>, name: &str| -> Result<Vec<u8>> {
        let mut out = Vec::new();
        zip.by_name(name)
            .map_err(|e| error(format!("{url} has no {name}: {e}")))?
            .read_to_end(&mut out)
            .map_err(|e| error(format!("{url}: {name}: {e}")))?;
        Ok(out)
    };
    let raw: serde_json::Value = serde_json::from_slice(&read(&mut zip, "install_profile.json")?)?;
    if raw.get("install").is_some() || raw.get("json").is_none() {
        return Err(error(format!(
            "{} {version}'s installer is too old for patchwork to set up; pick a newer version, \
             or set the game up in a launcher like Prism and point patchwork at it",
            kind.name()
        )));
    }
    let profile: InstallProfile = serde_json::from_value(raw)?;
    if profile.minecraft != mc {
        return Err(error(format!(
            "{} {version} is for Minecraft {}, not {mc}",
            kind.name(),
            profile.minecraft
        )));
    }
    let json = serde_json::from_slice(&read(&mut zip, profile.json.trim_start_matches('/'))?)?;
    let maven = zip
        .file_names()
        .filter_map(|n| Some(n.ok()?.strip_prefix("maven/")?.to_owned()))
        .filter(|n| !n.is_empty() && !n.ends_with('/'))
        .collect();
    Ok(Installer {
        kind,
        version: version.to_owned(),
        url,
        size: bytes.len() as u64,
        profile,
        json,
        maven,
    })
}

/// Adds what `installer` does to `setup`, which was put together with its
/// version file on top of Minecraft's: getting the libraries it brings
/// and needs, and running its processors for the client. `client_jar` is
/// Minecraft's jar, which they patch.
pub(super) fn add(setup: &mut Setup, installer: &Installer, client_jar: &RelPath) -> Result<()> {
    let kind = installer.kind;
    let java = match &setup.launch {
        Launch::Java(launch) => launch.java,
        _ => None,
    };
    // Where the installer goes, among the loader's own files.
    let installer_path = rel(&format!(
        "installers/{}/{}",
        setup.id,
        installer.url.rsplit('/').next().unwrap_or("installer.jar")
    ))?;
    let mut present: HashSet<RelPath> = setup.files.iter().map(|f| f.path.clone()).collect();
    setup.files.push(RuntimeFile {
        path: installer_path.clone(),
        url: installer.url.clone(),
        size: Some(installer.size),
        sha1: None,
        unpack: None,
        executable: false,
    });

    // Libraries without a URL, in the version file and the install
    // profile, are either in the installer or made by a processor.
    let mut extracts = Vec::new();
    let mut made = Vec::new();
    let mut place = |path: RelPath| {
        let maven = path.as_str().trim_start_matches("libraries/");
        if installer.maven.contains(maven) {
            extracts.push(Step::Extract {
                from: installer_path.clone(),
                entry: format!("maven/{maven}"),
                to: path,
            });
        } else {
            made.push(path);
        }
    };
    let (local, remote): (Vec<RuntimeFile>, Vec<RuntimeFile>) = std::mem::take(&mut setup.files)
        .into_iter()
        .partition(|f| f.url.is_empty());
    setup.files = remote;
    for file in local {
        place(file.path);
    }
    let processors: Vec<&Processor> = installer
        .profile
        .processors
        .iter()
        .filter(|p| p.sides.as_ref().is_none_or(|s| s.iter().any(|s| s == SIDE)))
        .collect();
    if !processors.is_empty() {
        for library in &installer.profile.libraries {
            let Some(file) = library.artifact()? else {
                continue;
            };
            if !present.insert(file.path.clone()) {
                continue;
            }
            if file.url.is_empty() {
                place(file.path);
            } else {
                setup.files.push(file);
            }
        }
    }
    if let Some(coords) = &installer.profile.path {
        let path = library_path(coords)?;
        if present.insert(path.clone()) {
            place(path);
        }
    }

    // What the processors' arguments are made of.
    let mut data: BTreeMap<String, String> = BTreeMap::from([
        ("SIDE".to_owned(), SIDE.to_owned()),
        ("MINECRAFT_JAR".to_owned(), under_runtime(client_jar)),
        (
            "MINECRAFT_VERSION".to_owned(),
            installer.profile.minecraft.clone(),
        ),
        ("ROOT".to_owned(), RUNTIME.to_owned()),
        ("INSTALLER".to_owned(), under_runtime(&installer_path)),
        ("LIBRARY_DIR".to_owned(), format!("{RUNTIME}/libraries")),
    ]);
    for (key, value) in &installer.profile.data {
        let value = &value.client;
        let resolved = if let Some(coords) = bracketed(value) {
            library_arg(coords)?
        } else if let Some(literal) = value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')) {
            literal.to_owned()
        } else if let Some(entry) = value.strip_prefix('/') {
            let to = rel(&format!("installers/{}/{entry}", setup.id))?;
            extracts.push(Step::Extract {
                from: installer_path.clone(),
                entry: entry.to_owned(),
                to: to.clone(),
            });
            under_runtime(&to)
        } else {
            value.clone()
        };
        data.insert(key.clone(), resolved);
    }

    let name = format!("{} {}", kind.name(), installer.version);
    let mut steps = extracts;
    for processor in processors {
        let jar = library_path(&processor.jar)?;
        let classpath = processor
            .classpath
            .iter()
            .map(|c| library_path(c))
            .collect::<Result<Vec<_>>>()?;
        let args = processor
            .args
            .iter()
            .map(|a| match bracketed(a) {
                Some(coords) => library_arg(coords),
                None => Ok(fill(a, &data)),
            })
            .collect::<Result<Vec<_>>>()?;
        let mut outputs = BTreeMap::new();
        for (path, sha1) in &processor.outputs {
            let path = fill(path, &data);
            let sha1 = fill(sha1, &data);
            let path = runtime_path(&path).ok_or_else(|| {
                error(format!(
                    "{name}'s installer makes {path}, outside patchwork's folder"
                ))
            })?;
            outputs.insert(path, Some(sha1.trim_matches('\'').to_owned()));
        }
        steps.push(Step::Java(JavaStep {
            name: name.clone(),
            java,
            java_exe: None,
            jar,
            classpath,
            args,
            outputs,
        }));
    }
    // The libraries no processor says it makes are checked for after the
    // last one, so they're made again if they go missing.
    if let Some(Step::Java(last)) = steps.last_mut() {
        let patched = data.get("PATCHED").and_then(|p| runtime_path(p));
        for path in made.into_iter().chain(patched) {
            last.outputs.entry(path).or_insert(None);
        }
    } else if let Some(path) = made.first() {
        return Err(error(format!(
            "{name} needs {path}, which isn't in its installer or anywhere to download"
        )));
    }
    setup.steps = steps;
    Ok(())
}

/// `[group:artifact:version]`'s coordinates.
fn bracketed(arg: &str) -> Option<&str> {
    arg.strip_prefix('[')?.strip_suffix(']')
}

/// Where library `coords` is in the runtime folder.
fn library_path(coords: &str) -> Result<RelPath> {
    let path = maven_path(coords, None)
        .ok_or_else(|| error(format!("can't tell where library `{coords}` is")))?;
    rel(&format!("libraries/{path}"))
}

/// Library `coords` as an argument.
fn library_arg(coords: &str) -> Result<String> {
    Ok(under_runtime(&library_path(coords)?))
}

fn under_runtime(path: &RelPath) -> String {
    format!("{RUNTIME}/{path}")
}

/// The path in the runtime folder of an argument that's one.
fn runtime_path(arg: &str) -> Option<RelPath> {
    RelPath::new(arg.strip_prefix(RUNTIME)?.trim_start_matches('/')).ok()
}

/// `arg` with each `{KEY}` in `data` filled in, as the installer does.
/// Others are left as they are.
fn fill(arg: &str, data: &BTreeMap<String, String>) -> String {
    let mut out = String::with_capacity(arg.len());
    let mut rest = arg;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after
            .find('}')
            .and_then(|end| Some((end, data.get(&after[..end])?)))
        {
            Some((end, value)) => {
                out.push_str(value);
                rest = &after[end + 1..];
            }
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

async fn get_bytes(url: &str) -> Result<Vec<u8>> {
    let reqwest_error = |result| Error::Reqwest {
        url: url.to_owned(),
        result,
    };
    let bytes = patchwork_core::http_get(url)
        .await
        .and_then(|r| r.error_for_status())
        .map_err(reqwest_error)?
        .bytes()
        .await
        .map_err(reqwest_error)?;
    Ok(bytes.to_vec())
}

#[cfg(test)]
mod tests;
