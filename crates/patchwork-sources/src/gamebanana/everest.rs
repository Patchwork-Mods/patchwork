//! What Celeste's mods need, from the Everest update checker
//! (maddie480.ovh), which Olympus and Everest itself use.
//!
//! An Everest mod says what it needs in the `everest.yaml` in its zip, by
//! the names mods give themselves there (`MaxHelpingHand`), not by
//! GameBanana's numbers. The update checker reads every Celeste mod's files
//! and publishes:
//!
//! - `everest_update.yaml`: each Everest mod's newest version, and the
//!   GameBanana file it's in;
//! - `mod_dependency_graph.yaml`: what each of them needs, and may use;
//! - `mod_search_database.yaml`: each GameBanana mod (or tool, or WIP) and
//!   its files, which is how a file is traced back to its mod.
//!
//! They're fetched together, and kept for half an hour. Only mods' newest
//! files are in them, so an older file has no dependencies from here.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use patchwork_core::Result;
use patchwork_core::source::url_parts;
use serde::Deserialize;
use serde::de::DeserializeOwned;

use super::{canonical_id, error, line};

const UPDATES: &str = "https://maddie480.ovh/celeste/everest_update.yaml";
const GRAPH: &str = "https://maddie480.ovh/celeste/mod_dependency_graph.yaml?format=everestyaml";
const SEARCH: &str = "https://maddie480.ovh/celeste/mod_search_database.yaml";
const FRESH_FOR: Duration = Duration::from_secs(30 * 60);

/// What mods list as needed that aren't mods: Everest itself, and the game.
const NOT_MODS: &[&str] = &["Everest", "EverestCore", "Celeste"];

#[derive(Debug, Deserialize)]
struct UpdateEntry {
    #[serde(rename = "Version", default)]
    version: String,
    #[serde(rename = "URL")]
    url: String,
}

#[derive(Debug, Default, Deserialize)]
struct GraphEntry {
    #[serde(rename = "Dependencies", default)]
    dependencies: Vec<Need>,
    #[serde(rename = "OptionalDependencies", default)]
    optional: Vec<Need>,
}

/// Something an Everest mod needs, at least at `version`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(super) struct Need {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Version", default)]
    pub version: String,
}

#[derive(Debug, Deserialize)]
struct SearchEntry {
    #[serde(rename = "PageURL")]
    page: String,
    #[serde(rename = "Files", default)]
    files: Vec<SearchFile>,
}

#[derive(Debug, Deserialize)]
struct SearchFile {
    #[serde(rename = "URL")]
    url: String,
    #[serde(rename = "Name", default)]
    name: String,
    /// `ARCHIVED - <version> - <description>` for a file the author has
    /// archived.
    #[serde(rename = "Description", default)]
    description: String,
}

impl SearchFile {
    /// Whether it's been archived, so GameBanana doesn't list it.
    fn archived(&self) -> bool {
        self.description.starts_with("ARCHIVED")
    }
}

/// The GameBanana item a file is in.
#[derive(Debug, Clone)]
struct Owner {
    /// Its sort, as in its page's address: `mods`, `tools` or `wips`.
    kind: String,
    number: u64,
    page: String,
    /// How many lines of files the item has (see [`super::line`]).
    lines: usize,
    /// The file's name.
    file: String,
}

/// Where an Everest mod is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Located {
    /// A GameBanana mod, by the id the source keeps it by.
    Mod { id: String },
    /// Some other sort of GameBanana item, which the source can't install.
    Elsewhere { url: String, kind: String },
}

#[derive(Debug, Default)]
pub(super) struct Everest {
    /// Each Everest mod's newest version, and the file it's in.
    mods: HashMap<String, (String, u64)>,
    /// The Everest mods in each file.
    in_file: HashMap<u64, Vec<String>>,
    graph: HashMap<String, GraphEntry>,
    owners: HashMap<u64, Owner>,
}

/// The catalog, and when it was fetched.
type Fetched = (Instant, Arc<Everest>);

/// The number at the end of a file's link (`.../mmdl/1691049`).
fn file_number(url: &str) -> Option<u64> {
    url.trim_end_matches('/').rsplit('/').next()?.parse().ok()
}

impl Everest {
    /// The catalog, fetched if it hasn't been lately.
    pub async fn get() -> Result<Arc<Everest>> {
        static KNOWN: LazyLock<tokio::sync::Mutex<Option<Fetched>>> =
            LazyLock::new(Default::default);
        // held while fetching, so mods resolved at once share one fetch
        let mut known = KNOWN.lock().await;
        if let Some((at, catalog)) = known.as_ref()
            && at.elapsed() < FRESH_FOR
        {
            return Ok(catalog.clone());
        }
        let updates = fetch(UPDATES).await?;
        let graph = fetch(GRAPH).await?;
        let search = fetch(SEARCH).await?;
        let catalog = tokio::task::spawn_blocking(move || -> Result<Everest> {
            Ok(Everest::new(
                parse(UPDATES, &updates)?,
                parse(GRAPH, &graph)?,
                parse(SEARCH, &search)?,
            ))
        })
        .await
        .map_err(|e| error(format!("reading the Everest catalog failed: {e}")))??;
        let catalog = Arc::new(catalog);
        *known = Some((Instant::now(), catalog.clone()));
        Ok(catalog)
    }

    fn new(
        updates: HashMap<String, UpdateEntry>,
        graph: HashMap<String, GraphEntry>,
        search: Vec<SearchEntry>,
    ) -> Self {
        let mut mods = HashMap::new();
        let mut in_file: HashMap<u64, Vec<String>> = HashMap::new();
        for (name, entry) in updates {
            let Some(file) = file_number(&entry.url) else {
                continue;
            };
            in_file.entry(file).or_default().push(name.clone());
            mods.insert(name, (entry.version, file));
        }
        for names in in_file.values_mut() {
            names.sort();
        }
        let mut owners = HashMap::new();
        for item in search {
            let Some((_, segments)) = url_parts(&item.page) else {
                continue;
            };
            let [kind, number, ..] = segments.as_slice() else {
                continue;
            };
            let Ok(number) = number.parse() else {
                continue;
            };
            // counted as the source does, from the files GameBanana lists,
            // so a mod's id is the same both ways
            let lines = item
                .files
                .iter()
                .filter(|f| !f.archived())
                .map(|f| line(&f.name))
                .collect::<HashSet<_>>()
                .len();
            for file in item.files {
                if let Some(id) = file_number(&file.url) {
                    owners.insert(
                        id,
                        Owner {
                            kind: kind.to_string(),
                            number,
                            page: item.page.clone(),
                            lines,
                            file: file.name,
                        },
                    );
                }
            }
        }
        Everest {
            mods,
            in_file,
            graph,
            owners,
        }
    }

    /// Whether the catalog has `file`, so knows what it needs.
    pub fn knows(&self, file: u64) -> bool {
        self.in_file.contains_key(&file)
    }

    /// The version of the Everest mod in `file`, if the catalog knows it.
    pub fn version_of(&self, file: u64) -> Option<&str> {
        let name = self.in_file.get(&file)?.first()?;
        self.mods
            .get(name)
            .map(|(version, _)| version.as_str())
            .filter(|v| !v.trim().is_empty())
    }

    /// What the Everest mods in `file` need, and what they may use, leaving
    /// out Everest itself and each other.
    pub fn needs(&self, file: u64) -> (Vec<Need>, Vec<Need>) {
        let own = self
            .in_file
            .get(&file)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let skip = |n: &Need| {
            NOT_MODS.iter().any(|m| m.eq_ignore_ascii_case(&n.name)) || own.contains(&n.name)
        };
        let mut needed: Vec<Need> = Vec::new();
        let mut optional: Vec<Need> = Vec::new();
        for name in own {
            let Some(entry) = self.graph.get(name) else {
                continue;
            };
            for need in entry.dependencies.iter().filter(|n| !skip(n)) {
                if !needed.iter().any(|n| n.name == need.name) {
                    needed.push(need.clone());
                }
            }
            for need in entry.optional.iter().filter(|n| !skip(n)) {
                if !optional.iter().any(|n| n.name == need.name) {
                    optional.push(need.clone());
                }
            }
        }
        optional.retain(|o| !needed.iter().any(|n| n.name == o.name));
        (needed, optional)
    }

    /// Where the Everest mod called `name` is. `None` if the catalog doesn't
    /// know it.
    pub fn locate(&self, name: &str) -> Option<Located> {
        let (_, file) = self.mods.get(name)?;
        let owner = self.owners.get(file)?;
        Some(match owner.kind.as_str() {
            "mods" => Located::Mod {
                id: canonical_id(owner.number, owner.lines, &owner.file),
            },
            kind => Located::Elsewhere {
                url: owner.page.clone(),
                kind: kind.trim_end_matches('s').to_owned(),
            },
        })
    }
}

async fn fetch(url: &str) -> Result<Vec<u8>> {
    let reqwest_error = |result: reqwest::Error| patchwork_core::Error::Reqwest {
        url: url.to_owned(),
        result: result.without_url(),
    };
    patchwork_core::http()
        .get(url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(reqwest_error)?
        .bytes()
        .await
        .map(|b| b.to_vec())
        .map_err(reqwest_error)
}

fn parse<T: DeserializeOwned>(url: &str, bytes: &[u8]) -> Result<T> {
    serde_norway::from_slice(bytes).map_err(|e| error(format!("couldn't read {url}: {e}")))
}

#[cfg(test)]
pub(super) fn from_yaml(updates: &str, graph: &str, search: &str) -> Everest {
    Everest::new(
        serde_norway::from_str(updates).unwrap(),
        serde_norway::from_str(graph).unwrap(),
        serde_norway::from_str(search).unwrap(),
    )
}
