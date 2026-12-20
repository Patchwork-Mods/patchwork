//! Adding a mod a profile's mods need that their sources didn't say they
//! do: a check found it in their own files, by the id the game knows it by
//! (see [`Problem::needs`](crate::check::Problem::needs)), so it's looked
//! for by that id on the game's sources, and added to them as a
//! dependency (see [`Profile::with`](crate::profile::Profile::with)).
//!
//! An id is looked up first among the mods whose files have been seen
//! going by it (see [`Check::ids`]), which patchwork learns as checks run
//! on any profile of the game, so a library whose name says nothing of its
//! id (`cloth-config2` is Cloth Config API) is found once anything has
//! brought it in. Then the sources are searched for the id's words.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::Patchwork;
use super::local::LOCAL;
use crate::check::Check;
use crate::deploy::InstalledMod;
use crate::environment::GameEnv;
use crate::fix::{Fix, NeededMatch};
use crate::fsutil;
use crate::issue::Issue;
use crate::lock::mod_key;
use crate::profile::{Profile, ProfileMod, ProfileRef};
use crate::search::{HiddenMods, ModSummary, SearchQuery};
use crate::source::ModSpec;
use crate::{Error, Result, tr};

/// How many of each source's results are looked at.
const SEARCHED: usize = 10;

/// How many mods are remembered going by each id.
const KNOWN_PER_ID: usize = 4;

/// The mods whose files were seen going by each id the game knows mods by
/// (see [`Check::ids`]), by id, the first seen first. Kept per game in
/// patchwork's cache (`mod-ids/<game>.json`), since it can be learned
/// again.
type KnownIds = BTreeMap<String, Vec<Candidate>>;

/// What [`Patchwork::add_needed`] added.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NeededAdded {
    /// What it's called on its source.
    pub name: String,
    pub source: String,
    pub id: String,
    /// The mods it was added to as a dependency. Empty if nothing in the
    /// profile was found needing it, so it was added as one of the
    /// profile's own mods.
    pub needed_by: Vec<String>,
}

/// A mod found on a source for an id the game knows a mod by.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Candidate {
    pub(super) source: String,
    pub(super) id: String,
    pub(super) name: String,
}

impl Candidate {
    fn spec(&self) -> ModSpec {
        ModSpec {
            source: self.source.clone(),
            id: self.id.clone(),
            version: None,
        }
    }
}

/// What the ids a profile's mods need were found as, kept in its state
/// (`needed.json`) so its issues can say what adding each would add
/// without going online. Only on this PC: another one looks for itself.
#[derive(Debug, Default, Serialize, Deserialize)]
struct NeededFound {
    /// What the profile ran on when they were looked for (its game
    /// version and `[env]` picks): a mod that fitted then may not now.
    #[serde(default)]
    env: Option<GameEnv>,
    /// By id: what was found, or `None` if nothing that fits was.
    #[serde(default)]
    found: BTreeMap<String, Option<Candidate>>,
    /// By id found as nothing: the mods (as `source:id`) seen going by it
    /// then (see [`KnownIds`]), so it's looked for again once another is.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    tried: BTreeMap<String, BTreeSet<String>>,
}

/// The part of `env` a mod fitting or not goes by: not the Steam build.
pub(super) fn fit_env(env: Option<&GameEnv>) -> Option<GameEnv> {
    env.map(|env| GameEnv {
        version: env.version.clone(),
        axes: env.axes.clone(),
        ..GameEnv::default()
    })
}

/// What [`Patchwork::find_needed`] made of the sources.
struct Search {
    found: Option<Candidate>,
    /// Whether every source could be searched, so nothing being found
    /// means there's nothing to find.
    complete: bool,
    /// The mods seen going by the id that were tried, as `source:id`.
    tried: BTreeSet<String>,
}

impl Patchwork {
    /// Finds the mod the game knows as `id` (a Minecraft mod's `modId`,
    /// like `irons_lib`), which `profile`'s mods named `mods` need (the
    /// ones its checks say do, if none are named), and adds it to them as
    /// a dependency, or to the profile if nothing needs it. It isn't
    /// locked: the caller does that. What [`Patchwork::look_for_needed`]
    /// found for it is used if it still fits; if not, it's looked for (see
    /// [`Patchwork::find_needed`]). If nothing's found, it's a blocker
    /// offering [`Fix::SearchMods`].
    pub async fn add_needed(
        &self,
        profile: &ProfileRef,
        id: &str,
        mods: &[String],
    ) -> Result<NeededAdded> {
        let found;
        let mods = match mods {
            [] => {
                found = self.needing(profile, id)?;
                &found[..]
            }
            mods => mods,
        };
        let loaded = self.load_profile(profile)?;
        let env = fit_env(self.env_of(&loaded)?.as_ref());
        let known = self
            .needed_found(profile, env.as_ref())?
            .remove(id)
            .flatten();
        let item = match known {
            Some(c) if self.resolve(&loaded, &c.spec()).await.is_ok() => Some(c),
            _ => {
                let search = self.find_needed(&loaded, id, mods).await?;
                if search.found.is_some() || search.complete {
                    let tried = BTreeMap::from([(id.to_owned(), search.tried)]);
                    self.record_needed(
                        profile,
                        env,
                        [(id.to_owned(), search.found.clone())],
                        &tried,
                        None,
                    )?;
                }
                search.found
            }
        };
        if let Some(item) = item {
            let keys = self.keys_of(profile, mods)?;
            if keys.is_empty() {
                let added: ProfileMod = self.add_mod(profile, item.spec(), None, true).await?;
                return Ok(NeededAdded {
                    name: added.name,
                    source: added.source,
                    id: added.id,
                    needed_by: Vec::new(),
                });
            }
            let key = mod_key(&item.source, &item.id);
            self.set_with(profile, &keys, &key, true)?;
            return Ok(NeededAdded {
                name: item.name,
                source: item.source,
                id: item.id,
                needed_by: mods.to_vec(),
            });
        }
        let mods: Vec<&str> = mods.iter().map(String::as_str).collect();
        Err(Error::blocked(
            tr!("needed-not-found", id = id),
            tr!("needed-not-found-title", id = id),
            tr!(
                "needed-not-found-detail",
                id = id,
                mods = crate::i18n::and_list_more(&mods, 3),
                count = mods.len()
            ),
            Fix::SearchMods {
                text: search_text(id),
            },
        ))
    }

    /// Looks for each mod `profile`'s checks say its mods need that hasn't
    /// been looked for yet (for what it runs on now), so its issues can say
    /// what adding it would add ([`Fix::AddNeeded`]'s `found`), or offer a
    /// search ([`Fix::SearchMods`]) if nothing that fits goes by that id.
    /// Whether it found out anything new. A source that can't be searched
    /// now (offline, say) leaves an id it didn't find to be looked for
    /// again next time.
    pub async fn look_for_needed(&self, profile: &ProfileRef) -> Result<bool> {
        let loaded = self.load_profile(profile)?;
        let Some(lock) = self.load_lock(profile)? else {
            return Ok(false);
        };
        let wanted = needs_in(&self.known_found_issues(&loaded, &lock)?);
        let env = fit_env(self.env_of(&loaded)?.as_ref());
        let (known, tried) = self.needed_looked(profile, env.as_ref())?;
        let seen = self.known_ids(&loaded.game);
        let mut learned = Vec::new();
        let mut now_tried = BTreeMap::new();
        for (id, mods) in &wanted {
            match known.get(id) {
                Some(Some(_)) => continue,
                // nothing was found then: only worth looking again if
                // there's a mod going by it that wasn't tried
                Some(None) => {
                    let before = tried.get(id);
                    let new = seen.get(id).into_iter().flatten().any(|c| {
                        !before.is_some_and(|keys| keys.contains(&mod_key(&c.source, &c.id)))
                    });
                    if !new {
                        continue;
                    }
                }
                None => {}
            }
            let search = self.find_needed(&loaded, id, mods).await?;
            if search.found.is_some() || search.complete {
                learned.push((id.clone(), search.found));
                now_tried.insert(id.clone(), search.tried);
            }
        }
        let needed: HashSet<&String> = wanted.iter().map(|(id, _)| id).collect();
        let stale = known.keys().any(|id| !needed.contains(id));
        if learned.is_empty() && !stale {
            return Ok(false);
        }
        let new = !learned.is_empty();
        self.record_needed(profile, env, learned, &now_tried, Some(&needed))?;
        Ok(new)
    }

    /// Fills in `issues`' [`Fix::AddNeeded`]s with what
    /// [`Patchwork::look_for_needed`] found for them on `env`, and has those
    /// it found nothing for offer [`Fix::SearchMods`] instead.
    pub(super) fn with_needed_found(
        &self,
        profile: &ProfileRef,
        env: Option<&GameEnv>,
        issues: &mut [Issue],
    ) -> Result<()> {
        let needs = |i: &Issue| matches!(i.fix, Some(Fix::AddNeeded { .. }));
        if !issues.iter().any(needs) {
            return Ok(());
        }
        let known = self.needed_found(profile, fit_env(env).as_ref())?;
        for issue in issues.iter_mut() {
            let Some(Fix::AddNeeded { id, found, .. }) = &mut issue.fix else {
                continue;
            };
            match known.get(id.as_str()) {
                None => {}
                Some(Some(c)) => {
                    *found = Some(NeededMatch {
                        source: c.source.clone(),
                        id: c.id.clone(),
                        name: c.name.clone(),
                        source_name: self
                            .sources
                            .get(&c.source)
                            .map_or_else(|| c.source.clone(), |s| s.name()),
                    });
                }
                Some(None) => {
                    issue.fix = Some(Fix::SearchMods {
                        text: search_text(id),
                    });
                }
            }
        }
        Ok(())
    }

    /// Looks for the mod the game knows as `id`, which `loaded`'s mods
    /// named `mods` need, that isn't in the profile already and has a file
    /// for what it runs on: one whose files have been seen going by it (see
    /// [`Patchwork::known_ids`]), or else one on the game's sources, the
    /// needing mods' own first, whose name or page goes by the id, give or
    /// take case, spaces and punctuation (`Iron's Lib`, `irons-lib`).
    async fn find_needed(&self, loaded: &Profile, id: &str, mods: &[String]) -> Result<Search> {
        let taken: HashSet<String> = loaded
            .mods
            .iter()
            .map(|m| mod_key(&m.source, &m.id))
            .collect();
        let mut tried = BTreeSet::new();
        let mut seen = self.known_ids(&loaded.game).remove(id).unwrap_or_default();
        let theirs: HashSet<&str> = loaded
            .mods
            .iter()
            .filter(|m| mods.contains(&m.name))
            .map(|m| m.source.as_str())
            .collect();
        // a mod on the needing mods' own source first (a Modrinth mod's
        // library from Modrinth rather than CurseForge)
        seen.sort_by_key(|c| !theirs.contains(c.source.as_str()));
        for c in seen {
            let key = mod_key(&c.source, &c.id);
            if taken.contains(&key) || !tried.insert(key) {
                continue;
            }
            if self.resolve(loaded, &c.spec()).await.is_ok() {
                return Ok(Search {
                    found: Some(c),
                    complete: true,
                    tried,
                });
            }
        }
        let mut search = self.search_needed(loaded, id, &theirs, &taken).await?;
        search.tried = tried;
        Ok(search)
    }

    /// [`Patchwork::find_needed`]'s search of the game's sources, those of
    /// `theirs` first, for a mod that isn't one of those `taken`.
    async fn search_needed(
        &self,
        loaded: &Profile,
        id: &str,
        theirs: &HashSet<&str>,
        taken: &HashSet<String>,
    ) -> Result<Search> {
        let mut sources: Vec<String> = self
            .search_sources(&loaded.game)?
            .into_iter()
            .map(str::to_owned)
            .collect();
        sources.sort_by_key(|s| !theirs.contains(s.as_str()));
        let query = SearchQuery {
            text: Some(search_text(id)),
            ..SearchQuery::default()
        };
        let env = self.env_of(loaded)?;
        let mut complete = true;
        let mut candidates = Vec::new();
        for source in &sources {
            // a source that's offline or wants an API key is passed over
            let Ok(page) = self
                .search_on(&loaded.game, source, &query, env.as_ref())
                .await
            else {
                complete = false;
                continue;
            };
            let hidden = HiddenMods::of(&self.registry(), source).unwrap_or_default();
            for item in page.items.into_iter().take(SEARCHED) {
                if taken.contains(&mod_key(&item.source, &item.id)) {
                    continue;
                }
                if let Some(rank) = goes_by(id, &item) {
                    // a hidden one (a loader, say) is only taken by its name
                    if hidden.hides(&item.id) && rank > 0 {
                        continue;
                    }
                    candidates.push((rank, candidates.len(), item));
                }
            }
        }
        candidates.sort_by_key(|(rank, order, _)| (*rank, *order));
        for (_, _, item) in candidates {
            // only one with a file for what the profile runs on
            if self.resolve(loaded, &item.spec()).await.is_err() {
                continue;
            }
            return Ok(Search {
                found: Some(Candidate {
                    source: item.source,
                    id: item.id,
                    name: item.name,
                }),
                complete,
                tried: BTreeSet::new(),
            });
        }
        Ok(Search {
            found: None,
            complete,
            tried: BTreeSet::new(),
        })
    }

    pub(super) fn known_ids_file(&self, game: &str) -> PathBuf {
        self.paths
            .cache
            .join("mod-ids")
            .join(format!("{game}.json"))
    }

    /// The mods whose files have been seen going by each id the game knows
    /// mods by, on any profile of game `game`; see [`Check::ids`].
    pub(super) fn known_ids(&self, game: &str) -> KnownIds {
        fsutil::read_json(&self.known_ids_file(game))
            .ok()
            .flatten()
            .unwrap_or_default()
    }

    /// Remembers what `check` says `mods` (installed for a profile of game
    /// `game`) go by, for [`Patchwork::find_needed`]. Local mods aren't
    /// remembered: they're only in the profile they were added to. It's
    /// only a cache, so it's not an error if it can't be kept.
    pub(super) fn learn_ids(&self, game: &str, check: &dyn Check, mods: &[InstalledMod]) {
        let ids = check.ids(mods);
        if ids.is_empty() {
            return;
        }
        let mut known = self.known_ids(game);
        let mut changed = false;
        for (i, ids) in ids {
            let Some(m) = mods.get(i).filter(|m| m.source != LOCAL) else {
                continue;
            };
            for id in ids {
                let seen = known.entry(id).or_default();
                let full = seen.len() >= KNOWN_PER_ID;
                match seen
                    .iter_mut()
                    .find(|c| c.source == m.source && c.id == m.id)
                {
                    Some(c) if c.name == m.name => {}
                    Some(c) => {
                        c.name.clone_from(&m.name);
                        changed = true;
                    }
                    None if !full => {
                        seen.push(Candidate {
                            source: m.source.clone(),
                            id: m.id.clone(),
                            name: m.name.clone(),
                        });
                        changed = true;
                    }
                    None => {}
                }
            }
        }
        if changed && let Err(e) = fsutil::write_json(&self.known_ids_file(game), &known) {
            eprintln!("couldn't keep the ids mods go by: {e}");
        }
    }

    fn needed_file(&self, profile: &ProfileRef) -> PathBuf {
        self.profile_state_dir(profile).join("needed.json")
    }

    /// What [`Patchwork::look_for_needed`] found for `profile` running on
    /// `env` (from [`fit_env`]), by id; nothing if it ran on something else
    /// then.
    pub(super) fn needed_found(
        &self,
        profile: &ProfileRef,
        env: Option<&GameEnv>,
    ) -> Result<BTreeMap<String, Option<Candidate>>> {
        Ok(self.needed_looked(profile, env)?.0)
    }

    /// [`Patchwork::needed_found`], with the mods tried for each id found
    /// as nothing (see [`NeededFound::tried`]).
    #[allow(clippy::type_complexity)]
    pub(super) fn needed_looked(
        &self,
        profile: &ProfileRef,
        env: Option<&GameEnv>,
    ) -> Result<(
        BTreeMap<String, Option<Candidate>>,
        BTreeMap<String, BTreeSet<String>>,
    )> {
        let known: NeededFound = fsutil::read_json(&self.needed_file(profile))?.unwrap_or_default();
        Ok(match known.env.as_ref() == env {
            true => (known.found, known.tried),
            false => Default::default(),
        })
    }

    /// Keeps what `learned` says was found for each id, and what `tried`
    /// says was tried for it, for `profile` running on `env` (from
    /// [`fit_env`]), forgetting what was found for any other `env`, and for
    /// ids not in `needed`, if given.
    pub(super) fn record_needed(
        &self,
        profile: &ProfileRef,
        env: Option<GameEnv>,
        learned: impl IntoIterator<Item = (String, Option<Candidate>)>,
        tried: &BTreeMap<String, BTreeSet<String>>,
        needed: Option<&HashSet<&String>>,
    ) -> Result<()> {
        let (mut found, mut was_tried) = self.needed_looked(profile, env.as_ref())?;
        if let Some(needed) = needed {
            found.retain(|id, _| needed.contains(id));
        }
        for (id, item) in learned {
            match (&item, tried.get(&id)) {
                (None, Some(keys)) if !keys.is_empty() => {
                    was_tried.insert(id.clone(), keys.clone());
                }
                _ => {
                    was_tried.remove(&id);
                }
            }
            found.insert(id, item);
        }
        was_tried.retain(|id, _| matches!(found.get(id), Some(None)));
        let tried = was_tried;
        fsutil::write_json(
            &self.needed_file(profile),
            &NeededFound { env, found, tried },
        )
    }
}

/// The ids [`Fix::AddNeeded`] offers to add in `issues`, with the mods
/// that need each.
fn needs_in(issues: &[Issue]) -> Vec<(String, Vec<String>)> {
    issues
        .iter()
        .flat_map(|i| i.fix.iter().chain(&i.other_fixes))
        .filter_map(|f| match f {
            Fix::AddNeeded { id, mods, .. } => Some((id.clone(), mods.clone())),
            _ => None,
        })
        .collect()
}

impl Patchwork {
    /// The mods of `profile` its checks say need the mod the game knows as
    /// `id` (see [`Fix::AddNeeded`]).
    fn needing(&self, profile: &ProfileRef, id: &str) -> Result<Vec<String>> {
        let loaded = self.load_profile(profile)?;
        let Some(lock) = self.load_lock(profile)? else {
            return Ok(Vec::new());
        };
        Ok(needs_in(&self.known_found_issues(&loaded, &lock)?)
            .into_iter()
            .find_map(|(wanted, mods)| (wanted == id).then_some(mods))
            .unwrap_or_default())
    }

    /// Says that `profile`'s mods `mods`, by name or `source:id` (the ones its checks say
    /// need it, if none are named) don't need the mod the game knows as
    /// `id`, though their files say they do, or, with `not_needed` false,
    /// that they might after all (every mod it was said of, if none are
    /// named). See [`Profile::not_needed`]. The `source:id`s of the mods it
    /// changed, which may be none.
    pub fn set_not_needed(
        &self,
        profile: &ProfileRef,
        id: &str,
        mods: &[String],
        not_needed: bool,
    ) -> Result<Vec<String>> {
        let mut loaded = self.load_profile(profile)?;
        let keys = match (mods, not_needed) {
            ([], true) => self.keys_of(profile, &self.needing(profile, id)?)?,
            ([], false) => loaded
                .not_needed
                .iter()
                .filter(|(_, ids)| ids.contains(id))
                .map(|(key, _)| key.clone())
                .collect(),
            (mods, _) => self.keys_of(profile, mods)?,
        };
        let mut changed = Vec::new();
        for key in keys {
            let done = match not_needed {
                true => loaded
                    .not_needed
                    .entry(key.clone())
                    .or_default()
                    .insert(id.to_owned()),
                false => {
                    let ids = loaded.not_needed.get_mut(&key);
                    let removed = ids.is_some_and(|ids| ids.remove(id));
                    if loaded
                        .not_needed
                        .get(&key)
                        .is_some_and(|ids| ids.is_empty())
                    {
                        loaded.not_needed.remove(&key);
                    }
                    removed
                }
            };
            if done {
                changed.push(key);
            }
        }
        if !changed.is_empty() {
            self.save_profile(profile, &loaded)?;
        }
        Ok(changed)
    }

    /// The `source:id`s of `profile`'s mods named `names`, its own or the
    /// dependencies it has locked. A name with a `:` that isn't one is
    /// taken to be a `source:id` already (of a mod that's gone, say).
    fn keys_of(&self, profile: &ProfileRef, names: &[String]) -> Result<Vec<String>> {
        let loaded = self.load_profile(profile)?;
        let lock = self.load_lock(profile)?;
        Ok(names
            .iter()
            .filter_map(|name| match loaded.find(name) {
                Some(m) => Some(mod_key(&m.source, &m.id)),
                None => lock
                    .iter()
                    .flat_map(|l| &l.mods)
                    .find(|m| m.name == *name)
                    .map(|m| m.key())
                    .or_else(|| name.contains(':').then(|| name.clone())),
            })
            .collect())
    }
}

/// What to search for to find the mod the game knows as `id`: its words,
/// so `irons_lib` is `irons lib`.
fn search_text(id: &str) -> String {
    let words: Vec<&str> = id
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    match words.is_empty() {
        true => id.to_owned(),
        false => words.join(" "),
    }
}

/// `text` lower case with only its letters and digits.
fn squashed(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Whether `item` goes by mod id `id`: `Some(0)` if its name does, give or
/// take case, spaces and punctuation (`Iron's Lib` for `irons_lib`),
/// `Some(1)` if its page's address does (`.../mod/irons-lib`), `None` if
/// neither.
fn goes_by(id: &str, item: &ModSummary) -> Option<u8> {
    let wanted = squashed(id);
    if wanted.is_empty() {
        return None;
    }
    if squashed(&item.name) == wanted {
        return Some(0);
    }
    let slug = item
        .url
        .as_deref()
        .and_then(|url| url.trim_end_matches('/').rsplit('/').next());
    (slug.is_some_and(|slug| squashed(slug) == wanted)).then_some(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(name: &str, url: Option<&str>) -> ModSummary {
        ModSummary {
            source: "s".to_owned(),
            id: "1".to_owned(),
            name: name.to_owned(),
            file: None,
            url: url.map(str::to_owned),
            author: None,
            author_url: None,
            summary: None,
            icon_url: None,
            downloads: None,
            rating: None,
            updated: None,
            latest_version: None,
            categories: Vec::new(),
        }
    }

    #[test]
    fn mods_are_found_by_their_name_or_their_page() {
        assert_eq!(search_text("irons_lib"), "irons lib");
        assert_eq!(search_text("geckolib"), "geckolib");
        assert_eq!(goes_by("irons_lib", &item("Iron's Lib", None)), Some(0));
        let page = item("Iron's Library", Some("https://modrinth.com/mod/irons-lib"));
        assert_eq!(goes_by("irons_lib", &page), Some(1));
        assert_eq!(goes_by("irons_lib", &item("Iron's Spells", None)), None);
        assert_eq!(goes_by("__", &item("", None)), None);
    }
}
