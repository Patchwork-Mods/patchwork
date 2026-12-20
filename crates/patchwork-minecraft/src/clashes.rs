//! The mods a profile's jars say they don't work with (`minecraft.clashes`):
//! what a Fabric mod's `fabric.mod.json` lists under `breaks` and
//! `conflicts`, a Quilt mod's `quilt.mod.json` under `breaks`, and a Forge
//! or NeoForge mod's `mods.toml` as dependencies of type `incompatible` or
//! `discouraged`. Modrinth only knows what authors told it, and plenty only
//! say it in the jar, where the mod loader reads it: a `breaks` (or an
//! `incompatible`) one stops the game starting at all.
//!
//! What a jar says is read once per file and kept ([`Jars`], which the
//! `minecraft.needs` check shares), since checks run each time a profile
//! is shown.

use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap};
use std::fs::File;
use std::io::{BufReader, Cursor, Read, Seek};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use patchwork_core::check::{Check, CheckContext, Problem};
use patchwork_core::deploy::InstalledMod;
use serde_json::Value;

/// The `minecraft.clashes` check.
#[derive(Default)]
pub struct Clashes {
    jars: Arc<Jars>,
}

impl Clashes {
    /// The check, reading jars through `jars`.
    pub(crate) fn new(jars: Arc<Jars>) -> Self {
        Self { jars }
    }
}

/// What mods' jars say, read once per file and kept, by where it is in the
/// store.
#[derive(Default)]
pub(crate) struct Jars {
    known: Mutex<HashMap<PathBuf, Arc<Jar>>>,
}

/// What a jar says.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Jar {
    /// What each of its metadata files says.
    pub(crate) metas: Vec<Meta>,
    /// The ids of the mods in the jars it carries inside it (Fabric's
    /// `META-INF/jars`, Forge's and NeoForge's `META-INF/jarjar`, or any
    /// other, which a mod may load itself), and in theirs, which are loaded
    /// with it.
    pub(crate) bundled: Vec<String>,
}

/// Which mod loader reads a metadata file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Loader {
    Fabric,
    Quilt,
    /// `META-INF/mods.toml`, which NeoForge reads too when there's no
    /// `neoforge.mods.toml`.
    Forge,
    NeoForge,
}

/// What one of a jar's metadata files says: a jar for several loaders has
/// one for each.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Meta {
    /// Which loader reads it.
    pub(crate) loader: Loader,
    /// The mod's id and the ids it provides.
    pub(crate) ids: Vec<String>,
    /// Its version, if it says one (and not a placeholder its build didn't
    /// fill in).
    version: Option<String>,
    /// The mods it doesn't work with.
    against: Vec<Against>,
    /// The ids of the mods it needs, without which the mod loader won't
    /// start the game (the game and the loader's own included).
    pub(crate) needs: Vec<String>,
}

/// A mod a [`Meta`] says it doesn't work with.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Against {
    id: String,
    versions: Versions,
    /// Whether the mod loader won't start the game with both (`breaks`,
    /// `incompatible`), rather than only warning (`conflicts`,
    /// `discouraged`).
    hard: bool,
}

/// Which of a mod's versions an [`Against`] is about.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Versions {
    Any,
    /// Fabric's and Quilt's: any of these, each a predicate like `>=1.2
    /// <2` (all of its parts).
    Predicates(Vec<String>),
    /// Forge's: a Maven version range like `[1.2,2.0)`, or several.
    Maven(String),
}

impl Check for Clashes {
    fn check(&self, _: &CheckContext<'_>, mods: &[InstalledMod]) -> Vec<Problem> {
        let all: Vec<(&InstalledMod, Vec<Arc<Jar>>)> =
            mods.iter().map(|m| (m, self.jars.of(m))).collect();
        // which mods have each id, with their versions
        let mut by_id: HashMap<&str, Vec<(usize, Option<&str>)>> = HashMap::new();
        for (i, (m, jars)) in all.iter().enumerate() {
            for meta in jars.iter().flat_map(|j| &j.metas) {
                let version = meta.version.as_deref().or(m.version.as_deref());
                for id in &meta.ids {
                    by_id.entry(id).or_default().push((i, version));
                }
            }
        }
        let mut problems = Vec::new();
        let mut seen = BTreeSet::new();
        // hard ones first, so a pair that's both is said as the worse
        for hard in [true, false] {
            for (i, (m, jars)) in all.iter().enumerate() {
                let metas = jars.iter().flat_map(|j| &j.metas);
                for against in metas.flat_map(|meta| &meta.against) {
                    if against.hard != hard {
                        continue;
                    }
                    for &(j, version) in by_id.get(against.id.as_str()).into_iter().flatten() {
                        if i == j || !against.versions.matches(version) {
                            continue;
                        }
                        if !seen.insert((i.min(j), i.max(j))) {
                            continue;
                        }
                        let with = &all[j].0.name;
                        let version = match against.versions {
                            Versions::Any => None,
                            _ => version,
                        };
                        problems.push(problem(&m.name, with, version, hard));
                    }
                }
            }
        }
        problems
    }
}

/// `name` says it doesn't work with `with`, or with its `version`.
fn problem(name: &str, with: &str, version: Option<&str>, hard: bool) -> Problem {
    let message = match (hard, version) {
        (true, Some(version)) => tr!(
            "clashes-breaks-version",
            name = name,
            with = with,
            version = version
        ),
        (true, None) => tr!("clashes-breaks", name = name, with = with),
        (false, Some(version)) => tr!(
            "clashes-conflicts-version",
            name = name,
            with = with,
            version = version
        ),
        (false, None) => tr!("clashes-conflicts", name = name, with = with),
    };
    let problem = match hard {
        true => Problem::error(message),
        false => Problem::warning(message),
    };
    problem.about_mod(name).about_mod(with).as_clash()
}

impl Jars {
    /// What each of mod `m`'s jars says, read once.
    pub(crate) fn of(&self, m: &InstalledMod) -> Vec<Arc<Jar>> {
        let mut all = Vec::new();
        for file in &m.files {
            if !file.rel.as_str().to_ascii_lowercase().ends_with(".jar") {
                continue;
            }
            let known = self.known.lock().unwrap().get(&file.src).cloned();
            let jar = known.unwrap_or_else(|| {
                let read = Arc::new(read_jar(&file.src));
                self.known
                    .lock()
                    .unwrap()
                    .insert(file.src.clone(), read.clone());
                read
            });
            all.push(jar);
        }
        all
    }
}

/// How deep jars inside jars are looked into.
const BUNDLED_DEPTH: usize = 3;

/// What the jar at `path` says, or nothing if it can't be read.
fn read_jar(path: &Path) -> Jar {
    let Ok(file) = File::open(path) else {
        return Jar::default();
    };
    read_zip(BufReader::new(file), BUNDLED_DEPTH)
}

/// What the jar `reader` reads says, looking `depth` jars deep into the
/// jars it carries.
fn read_zip(reader: impl Read + Seek, depth: usize) -> Jar {
    let Ok(mut zip) = zip::ZipArchive::new(reader) else {
        return Jar::default();
    };
    let mut read = |name: &str| -> Option<String> {
        let mut entry = zip.by_name(name).ok()?;
        let mut text = String::new();
        entry.read_to_string(&mut text).ok()?;
        Some(text)
    };
    let mut metas = Vec::new();
    metas.extend(read("fabric.mod.json").and_then(|t| fabric(&t)));
    metas.extend(read("quilt.mod.json").and_then(|t| quilt(&t)));
    let manifest = read("META-INF/MANIFEST.MF");
    for (name, loader) in [
        ("META-INF/neoforge.mods.toml", Loader::NeoForge),
        ("META-INF/mods.toml", Loader::Forge),
    ] {
        if let Some(text) = read(name) {
            metas.extend(forge(&text, manifest.as_deref(), loader));
        }
    }
    let mut bundled = Vec::new();
    if depth > 0 {
        let inside: Vec<String> = zip
            .file_names()
            .filter_map(|n| Some(n.ok()?.into_owned()))
            // anywhere: besides where the loaders look, some mods (like
            // Essential) are a small jar that loads the real one from inside
            .filter(|n| n.to_ascii_lowercase().ends_with(".jar"))
            .collect();
        for name in inside {
            let mut bytes = Vec::new();
            let Ok(mut entry) = zip.by_name(&name) else {
                continue;
            };
            if entry.read_to_end(&mut bytes).is_err() {
                continue;
            }
            let jar = read_zip(Cursor::new(bytes), depth - 1);
            bundled.extend(jar.metas.into_iter().flat_map(|m| m.ids));
            bundled.extend(jar.bundled);
        }
    }
    Jar { metas, bundled }
}

/// A version, unless it's a placeholder a build didn't fill in, like
/// `${version}`.
fn real_version(version: &str) -> Option<String> {
    let version = version.trim();
    (!version.is_empty() && !version.contains("${")).then(|| version.to_owned())
}

/// What a `fabric.mod.json` says.
pub(crate) fn fabric(text: &str) -> Option<Meta> {
    let json: Value = serde_json::from_str(text).ok()?;
    let mut ids = vec![json.get("id")?.as_str()?.to_owned()];
    ids.extend(
        json.get("provides")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|v| Some(v.as_str()?.to_owned())),
    );
    let needs = json
        .get("depends")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .map(|(id, _)| id.clone())
        .collect();
    let mut against = Vec::new();
    for (key, hard) in [("breaks", true), ("conflicts", false)] {
        let Some(listed) = json.get(key).and_then(Value::as_object) else {
            continue;
        };
        for (id, versions) in listed {
            against.push(Against {
                id: id.clone(),
                versions: predicates(versions),
                hard,
            });
        }
    }
    Some(Meta {
        loader: Loader::Fabric,
        ids,
        version: json
            .get("version")
            .and_then(Value::as_str)
            .and_then(real_version),
        against,
        needs,
    })
}

/// Fabric's (or Quilt's) version predicates: one, or a list of them.
fn predicates(versions: &Value) -> Versions {
    let list: Vec<String> = match versions {
        Value::String(s) => vec![s.clone()],
        Value::Array(a) => a
            .iter()
            .filter_map(|v| Some(v.as_str()?.to_owned()))
            .collect(),
        _ => return Versions::Any,
    };
    if list.is_empty() || list.iter().any(|p| matches!(p.trim(), "*" | "" | "any")) {
        Versions::Any
    } else {
        Versions::Predicates(list)
    }
}

/// What a `quilt.mod.json` says.
fn quilt(text: &str) -> Option<Meta> {
    let json: Value = serde_json::from_str(text).ok()?;
    let loader = json.get("quilt_loader")?;
    let mut ids = vec![loader.get("id")?.as_str()?.to_owned()];
    let named = |v: &Value| -> Option<String> {
        match v {
            Value::String(s) => Some(s.clone()),
            v => Some(v.get("id")?.as_str()?.to_owned()),
        }
    };
    ids.extend(
        loader
            .get("provides")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(named),
    );
    // one, or a list of them
    let listed = |key: &str| -> Vec<&Value> {
        match loader.get(key) {
            Some(Value::Array(a)) => a.iter().collect(),
            Some(v) => vec![v],
            None => Vec::new(),
        }
    };
    // a Maven-style `group:id` names it by its id alone
    let bare = |id: String| id.rsplit(':').next().unwrap_or(&id).to_owned();
    let needs = listed("depends")
        .into_iter()
        // one that's optional, or only needed without some other mod,
        // isn't always needed
        .filter(|d| {
            d.get("optional").and_then(Value::as_bool) != Some(true) && d.get("unless").is_none()
        })
        .filter_map(|d| Some(bare(named(d)?)))
        .collect();
    let breaks = listed("breaks");
    let against = breaks
        .into_iter()
        .filter_map(|b| {
            // one with `unless` only breaks it without some other mod;
            // patchwork can't tell, so it says nothing
            if b.get("unless").is_some() {
                return None;
            }
            Some(Against {
                id: bare(named(b)?),
                versions: b.get("versions").map_or(Versions::Any, predicates),
                hard: true,
            })
        })
        .collect();
    Some(Meta {
        loader: Loader::Quilt,
        ids,
        version: loader
            .get("version")
            .and_then(Value::as_str)
            .and_then(real_version),
        against,
        needs,
    })
}

/// What a Forge or NeoForge `mods.toml` says, one for each of its mods,
/// read by `loader`. `manifest` is the jar's `META-INF/MANIFEST.MF`, for a
/// version of `${file.jarVersion}`.
fn forge(text: &str, manifest: Option<&str>, loader: Loader) -> Vec<Meta> {
    let Ok(toml) = text.parse::<toml::Table>() else {
        return Vec::new();
    };
    let jar_version = manifest.and_then(|m| {
        m.lines()
            .find_map(|l| l.strip_prefix("Implementation-Version:"))
            .map(|v| v.trim().to_owned())
    });
    let dependencies = toml.get("dependencies").and_then(|d| d.as_table());
    toml.get("mods")
        .and_then(|m| m.as_array())
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let id = m.get("modId")?.as_str()?.to_owned();
            let version = match m.get("version").and_then(|v| v.as_str()) {
                Some("${file.jarVersion}") => jar_version.clone(),
                Some(v) => real_version(v),
                None => None,
            };
            let listed = dependencies
                .and_then(|d| d.get(&id))
                .and_then(|d| d.as_array())
                .into_iter()
                .flatten();
            let needs = listed
                .clone()
                .filter(|dep| {
                    // older ones say `mandatory`, newer ones `type`
                    let needed = match dep.get("type").and_then(|t| t.as_str()) {
                        Some(t) => t.eq_ignore_ascii_case("required"),
                        None => dep.get("mandatory").and_then(|m| m.as_bool()) == Some(true),
                    };
                    // the game here is a client, which a server-only one
                    // isn't needed on
                    let side = dep.get("side").and_then(|s| s.as_str()).unwrap_or("BOTH");
                    needed && !side.eq_ignore_ascii_case("server")
                })
                .filter_map(|dep| Some(dep.get("modId")?.as_str()?.to_owned()))
                .collect();
            let against = listed
                .filter_map(|dep| {
                    let kind = dep.get("type")?.as_str()?.to_ascii_lowercase();
                    let hard = match kind.as_str() {
                        "incompatible" => true,
                        "discouraged" => false,
                        _ => return None,
                    };
                    let range = dep.get("versionRange").and_then(|r| r.as_str());
                    Some(Against {
                        id: dep.get("modId")?.as_str()?.to_owned(),
                        versions: match range.map(str::trim) {
                            None | Some("") | Some("*") => Versions::Any,
                            Some(range) => Versions::Maven(range.to_owned()),
                        },
                        hard,
                    })
                })
                .collect();
            Some(Meta {
                loader,
                ids: vec![id],
                version,
                against,
                needs,
            })
        })
        .collect()
}

impl Versions {
    /// Whether `version` is one of these. One that can't be told (no
    /// version, or one that can't be compared) isn't taken for one, so
    /// nothing's said that might not be so.
    fn matches(&self, version: Option<&str>) -> bool {
        match self {
            Versions::Any => true,
            Versions::Predicates(list) => {
                let Some(version) = version else {
                    return false;
                };
                list.iter().any(|p| predicate(p, version) == Some(true))
            }
            Versions::Maven(range) => {
                let Some(version) = version else {
                    return false;
                };
                maven(range, version) == Some(true)
            }
        }
    }
}

/// Compares two versions part by part (`1.10.2` is after `1.9`), with a
/// pre-release (`1.0-beta`) before the release; build metadata (`+mc1.21`)
/// is ignored. `None` if either doesn't start with a number.
fn compare(a: &str, b: &str) -> Option<Ordering> {
    let split = |v: &str| -> (Vec<String>, Option<String>) {
        let v = v.trim().trim_start_matches('v');
        let v = v.split('+').next().unwrap_or(v);
        let (release, pre) = match v.split_once('-') {
            Some((release, pre)) => (release, Some(pre.to_owned())),
            None => (v, None),
        };
        (release.split('.').map(str::to_owned).collect(), pre)
    };
    let (a, a_pre) = split(a);
    let (b, b_pre) = split(b);
    if a.first()?.parse::<u64>().is_err() || b.first()?.parse::<u64>().is_err() {
        return None;
    }
    for i in 0..a.len().max(b.len()) {
        let x = a.get(i).map_or("0", String::as_str);
        let y = b.get(i).map_or("0", String::as_str);
        let order = match (x.parse::<u64>(), y.parse::<u64>()) {
            (Ok(x), Ok(y)) => x.cmp(&y),
            _ => x.cmp(y),
        };
        if order != Ordering::Equal {
            return Some(order);
        }
    }
    Some(match (a_pre, b_pre) {
        (None, None) => Ordering::Equal,
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (Some(x), Some(y)) => x.cmp(&y),
    })
}

/// Whether `version` meets Fabric predicate `p`: parts separated by spaces,
/// all of which it has to meet, each an operator (`>=`, `<=`, `>`, `<`,
/// `=`, `~`, `^` or none) and a version, which may end in `.x` for any.
fn predicate(p: &str, version: &str) -> Option<bool> {
    let mut all = true;
    for part in p.split_whitespace() {
        let (op, wanted) = ["<=", ">=", "<", ">", "=", "~", "^"]
            .into_iter()
            .find_map(|op| Some((op, part.strip_prefix(op)?)))
            .unwrap_or(("", part));
        let met = if wanted == "*" {
            true
        } else if let Some(prefix) = wanted
            .strip_suffix(".x")
            .or_else(|| wanted.strip_suffix(".*"))
        {
            // the parts before the wildcard have to be the same
            let want: Vec<&str> = prefix.split('.').collect();
            let have: Vec<&str> = version.split(['.', '-', '+']).collect();
            have.len() >= want.len() && have[..want.len()] == want[..]
        } else {
            let order = compare(version, wanted)?;
            match op {
                ">=" => order != Ordering::Less,
                "<=" => order != Ordering::Greater,
                ">" => order == Ordering::Greater,
                "<" => order == Ordering::Less,
                "" | "=" => order == Ordering::Equal,
                // the same major and minor version, at least as new
                "~" => order != Ordering::Less && same_parts(version, wanted, 2),
                // the same major version, at least as new
                _ => order != Ordering::Less && same_parts(version, wanted, 1),
            }
        };
        all &= met;
    }
    Some(all)
}

/// Whether `a` and `b` have the same first `n` parts.
fn same_parts(a: &str, b: &str, n: usize) -> bool {
    let parts = |v: &str| -> Vec<u64> {
        v.split(['.', '-', '+'])
            .take(n)
            .map(|p| p.parse().unwrap_or(0))
            .collect()
    };
    parts(a) == parts(b)
}

/// Whether `version` is in Maven range `range`: `[1.0,2.0)` and the like,
/// several separated by commas between them, or a bare version, which
/// Maven takes as any.
fn maven(range: &str, version: &str) -> Option<bool> {
    let range = range.trim();
    if !range.starts_with(['[', '(']) {
        return Some(true);
    }
    let mut rest = range;
    let mut any = false;
    while !rest.is_empty() {
        rest = rest.trim_start_matches([',', ' ']);
        if rest.is_empty() {
            break;
        }
        let open = rest.chars().next()?;
        let close_at = rest.find([']', ')'])?;
        let close = rest[close_at..].chars().next()?;
        let inner = &rest[1..close_at];
        rest = &rest[close_at + 1..];
        let (low, high) = match inner.split_once(',') {
            Some((low, high)) => (low.trim(), high.trim()),
            // `[1.0]` is exactly it
            None => (inner.trim(), inner.trim()),
        };
        let above = match low {
            "" => true,
            low => {
                let order = compare(version, low)?;
                order == Ordering::Greater || (open == '[' && order == Ordering::Equal)
            }
        };
        let below = match high {
            "" => true,
            high => {
                let order = compare(version, high)?;
                order == Ordering::Less || (close == ']' && order == Ordering::Equal)
            }
        };
        any |= above && below;
    }
    Some(any)
}

#[cfg(test)]
pub(crate) mod tests;
