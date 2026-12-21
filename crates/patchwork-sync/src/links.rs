//! Who this machine is connected to and how: straight to the other
//! machine, or through a relay, and how long a round trip takes. Also the
//! machine-wide choice of which of those it may use ([`Connect`]).
//!
//! Connections are seen through an [`EndpointHooks`] hook ([`Tracker`]),
//! which keeps a weak handle to every one the endpoint makes or accepts, so
//! that iroh-docs, gossip and blobs, which own them, still close them when
//! they're done. Which machines are around for a document comes from its
//! gossip neighbours, and when each was last seen from its events and
//! connections (see [`Seen`]). A machine that's said it's left a document
//! isn't listed until it's back (see [`crate::leaving`]).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result};
use iroh::endpoint::{AfterHandshakeOutcome, Connection, EndpointHooks, WeakConnectionHandle};
use iroh::{PublicKey, TransportAddr};
use iroh_docs::NamespaceId;
use jiff::Timestamp;
use patchwork_core::profile::ProfileRef;
use serde::{Deserialize, Serialize};

/// How often when a machine was last seen is written down, at most: it's
/// only shown to the minute or so.
const SEEN_SAVED_EVERY: Duration = Duration::from_secs(60);

/// How long after a machine says it's left a document its swarm saying
/// it's there is taken to be from before it left.
const GOODBYE_OUTLASTS: Duration = Duration::from_secs(5);

/// Which ways this machine may reach others, for every profile it syncs.
/// It's kept in `<data>/sync/network.toml` and read when the node starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Connect {
    /// Straight to the other machine where that works, through a relay
    /// where it doesn't.
    #[default]
    Any,
    /// Only straight to the other machine, so no relay sees the traffic.
    /// Machines behind routers that don't let connections in may not
    /// reach each other at all, since there's no relay to start from.
    Direct,
    /// Only through a relay, so other machines never learn this one's IP
    /// addresses.
    Relay,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Network {
    #[serde(default)]
    connect: Connect,
}

fn network_file(dir: &Path) -> PathBuf {
    dir.join("network.toml")
}

/// The way machines may be reached from `dir` (see [`crate::Node::spawn`]).
pub fn connect(dir: &Path) -> Result<Connect> {
    let path = network_file(dir);
    match fs::read_to_string(&path) {
        Ok(text) => Ok(toml::from_str::<Network>(&text)
            .with_context(|| path.display().to_string())?
            .connect),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Connect::default()),
        Err(e) => Err(e).context(path.display().to_string()),
    }
}

/// Sets the way machines may be reached from `dir`, from when the node is
/// next started.
pub fn set_connect(dir: &Path, connect: Connect) -> Result<()> {
    fs::create_dir_all(dir).with_context(|| dir.display().to_string())?;
    let path = network_file(dir);
    let text = toml::to_string(&Network { connect })?;
    fs::write(&path, text).with_context(|| path.display().to_string())
}

/// How a machine is reached right now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Route {
    /// Straight to it.
    Direct,
    /// Through the relay at `url`.
    Relay { url: String },
}

/// A connection to another machine as it is now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Link {
    pub route: Route,
    /// The round trip on that route, once it's been measured.
    #[serde(with = "millis", skip_serializing_if = "Option::is_none")]
    pub latency: Option<Duration>,
}

/// What another machine is to a document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Role {
    /// One of the user's own computers (the devices document).
    Device,
    /// It can change the profile.
    Writer,
    /// It only follows the profile.
    Follower,
}

/// Another machine syncing a document, and how it's connected.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PeerLink {
    #[serde(serialize_with = "as_string")]
    pub id: PublicKey,
    pub role: Role,
    /// Whether it's connected right now: in the document's swarm, or
    /// connected to this machine at all.
    pub online: bool,
    /// How it's reached, while there's a connection to it.
    pub link: Option<Link>,
    /// When it was last connected for the document: now, while it's
    /// online.
    pub last_seen: Option<Timestamp>,
    /// The name the person at it goes by, as its `who/` entry says (see
    /// [`crate::Who`]): none for the user's own computers, or if they
    /// haven't given one or can only follow the profile.
    pub goes_by: Option<String>,
}

fn as_string<S: serde::Serializer>(id: &PublicKey, s: S) -> Result<S::Ok, S::Error> {
    s.collect_str(id)
}

mod millis {
    use std::time::Duration;

    pub fn serialize<S: serde::Serializer>(d: &Option<Duration>, s: S) -> Result<S::Ok, S::Error> {
        match d {
            Some(d) => s.serialize_f64(d.as_secs_f64() * 1000.0),
            None => s.serialize_none(),
        }
    }
}

/// Keeps a weak handle to each connection the endpoint makes or accepts.
#[derive(Debug, Clone, Default)]
pub(crate) struct Tracker {
    connections: Arc<Mutex<HashMap<PublicKey, Vec<WeakConnectionHandle>>>>,
}

impl EndpointHooks for Tracker {
    async fn after_handshake<'a>(&'a self, conn: &'a Connection) -> AfterHandshakeOutcome {
        let mut connections = self.connections.lock().unwrap();
        // closed ones go as new ones come, so the map stays small
        connections.retain(|_, handles| {
            handles.retain(|h| h.upgrade().is_some_and(|c| c.close_reason().is_none()));
            !handles.is_empty()
        });
        connections
            .entry(conn.remote_id())
            .or_default()
            .push(conn.weak_handle());
        AfterHandshakeOutcome::accept()
    }
}

impl Tracker {
    /// How `peer` is reached, if there's a connection to it: straight to
    /// it if any connection is, and the quickest round trip of those.
    pub(crate) fn link(&self, peer: &PublicKey) -> Option<Link> {
        let handles = self.connections.lock().unwrap().get(peer)?.clone();
        let mut best: Option<Link> = None;
        for conn in handles.iter().filter_map(WeakConnectionHandle::upgrade) {
            if conn.close_reason().is_some() {
                continue;
            }
            let paths = conn.paths();
            let Some(path) = paths.iter().find(|p| p.is_selected()) else {
                continue;
            };
            let route = match path.remote_addr() {
                TransportAddr::Relay(url) => Route::Relay {
                    url: url.to_string(),
                },
                _ => Route::Direct,
            };
            let rtt = path.rtt();
            let latency = (!rtt.is_zero()).then_some(rtt);
            let link = Link { route, latency };
            best = Some(match best {
                None => link,
                Some(b) => better(b, link),
            });
        }
        best
    }
}

/// The better of two links to the same machine: direct over relayed,
/// then the quicker.
fn better(a: Link, b: Link) -> Link {
    let direct = |l: &Link| l.route == Route::Direct;
    match (direct(&a), direct(&b)) {
        (true, false) => a,
        (false, true) => b,
        _ => match (a.latency, b.latency) {
            (Some(x), Some(y)) if y < x => b,
            (None, Some(_)) => b,
            _ => a,
        },
    }
}

/// The machines in each document's swarm right now.
#[derive(Debug, Default)]
pub(crate) struct Neighbours(Mutex<HashMap<NamespaceId, HashSet<PublicKey>>>);

impl Neighbours {
    pub(crate) fn up(&self, doc: NamespaceId, peer: PublicKey) {
        self.0.lock().unwrap().entry(doc).or_default().insert(peer);
    }

    pub(crate) fn down(&self, doc: NamespaceId, peer: &PublicKey) {
        if let Some(peers) = self.0.lock().unwrap().get_mut(&doc) {
            peers.remove(peer);
        }
    }

    /// Forgets a document's, when it's no longer being synced.
    pub(crate) fn clear(&self, doc: &NamespaceId) {
        self.0.lock().unwrap().remove(doc);
    }

    pub(crate) fn of(&self, doc: &NamespaceId) -> HashSet<PublicKey> {
        self.0.lock().unwrap().get(doc).cloned().unwrap_or_default()
    }
}

/// When each machine was last seen in each document (in its swarm, syncing
/// it or sending entries), kept in `<data>/sync/seen.toml`, by document
/// and endpoint id. It's only for showing, so a failure to save it is
/// ignored.
#[derive(Debug)]
pub(crate) struct Seen {
    path: PathBuf,
    state: Mutex<SeenState>,
}

#[derive(Debug, Default)]
struct SeenState {
    times: SeenFile,
    /// When the file was last written.
    saved: Option<std::time::Instant>,
    /// Whether there's something newer than the file.
    dirty: bool,
    /// When each machine said it left each document, while it's recent.
    goodbyes: HashMap<(NamespaceId, PublicKey), std::time::Instant>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct SeenFile {
    #[serde(default)]
    docs: BTreeMap<String, BTreeMap<String, Timestamp>>,
    /// The machines that have said they've left each document, and not
    /// been back in its swarm since.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    left: BTreeMap<String, BTreeSet<String>>,
}

impl Seen {
    pub(crate) fn load(dir: &Path) -> Self {
        let path = dir.join("seen.toml");
        let times = fs::read_to_string(&path)
            .ok()
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default();
        Self {
            path,
            state: Mutex::new(SeenState {
                times,
                ..SeenState::default()
            }),
        }
    }

    /// Notes that `peer` was around for `doc` at `at`.
    pub(crate) fn saw(&self, doc: NamespaceId, peer: PublicKey, at: Timestamp) {
        let mut state = self.state.lock().unwrap();
        let peers = state.times.docs.entry(doc.to_string()).or_default();
        let peer = peer.to_string();
        if peers.get(&peer).is_some_and(|t| *t >= at) {
            return;
        }
        peers.insert(peer, at);
        state.dirty = true;
        let due = state.saved.is_none_or(|s| s.elapsed() >= SEEN_SAVED_EVERY);
        if due {
            self.save(&mut state);
        }
    }

    /// Writes down what's not been yet, as the node stops.
    pub(crate) fn flush(&self) {
        let mut state = self.state.lock().unwrap();
        if state.dirty {
            self.save(&mut state);
        }
    }

    fn save(&self, state: &mut SeenState) {
        if let Ok(text) = toml::to_string(&state.times)
            && fs::write(&self.path, text).is_ok()
        {
            state.saved = Some(std::time::Instant::now());
            state.dirty = false;
        }
    }

    /// When each machine was last seen for `doc`.
    pub(crate) fn of(&self, doc: &NamespaceId) -> HashMap<PublicKey, Timestamp> {
        let state = self.state.lock().unwrap();
        state
            .times
            .docs
            .get(&doc.to_string())
            .into_iter()
            .flatten()
            .filter_map(|(id, at)| Some((id.parse().ok()?, *at)))
            .collect()
    }

    /// Notes that `peer` has said it's left `doc`, if it's a document
    /// machines have been seen in here.
    pub(crate) fn left(&self, doc: NamespaceId, peer: PublicKey) {
        let mut state = self.state.lock().unwrap();
        let now = std::time::Instant::now();
        state
            .goodbyes
            .retain(|_, at| now.duration_since(*at) < GOODBYE_OUTLASTS);
        state.goodbyes.insert((doc, peer), now);
        let doc = doc.to_string();
        if !state.times.docs.contains_key(&doc) {
            return;
        }
        Self::mark_left(&mut state, doc, peer);
        self.save(&mut state);
    }

    /// Whether `peer` said it left `doc` only moments ago, so news of it
    /// in the swarm is from before.
    pub(crate) fn just_left(&self, doc: NamespaceId, peer: PublicKey) -> bool {
        let state = self.state.lock().unwrap();
        state
            .goodbyes
            .get(&(doc, peer))
            .is_some_and(|at| at.elapsed() < GOODBYE_OUTLASTS)
    }

    /// Stops listing `peer` for `doc` until it's back in its swarm, as if
    /// it had said it left: for one that left without saying.
    pub(crate) fn hide(&self, doc: NamespaceId, peer: PublicKey) {
        let mut state = self.state.lock().unwrap();
        Self::mark_left(&mut state, doc.to_string(), peer);
        self.save(&mut state);
    }

    fn mark_left(state: &mut SeenState, doc: String, peer: PublicKey) {
        state
            .times
            .left
            .entry(doc)
            .or_default()
            .insert(peer.to_string());
    }

    /// Notes that `peer` is back in `doc`'s swarm, if it had left it.
    pub(crate) fn back(&self, doc: NamespaceId, peer: PublicKey) {
        let mut state = self.state.lock().unwrap();
        let doc = doc.to_string();
        let Some(left) = state.times.left.get_mut(&doc) else {
            return;
        };
        if left.remove(&peer.to_string()) {
            if left.is_empty() {
                state.times.left.remove(&doc);
            }
            self.save(&mut state);
        }
    }

    /// The machines that have left `doc`.
    pub(crate) fn left_of(&self, doc: &NamespaceId) -> HashSet<PublicKey> {
        let state = self.state.lock().unwrap();
        state
            .times
            .left
            .get(&doc.to_string())
            .into_iter()
            .flatten()
            .filter_map(|id| id.parse().ok())
            .collect()
    }

    /// Forgets a document, once it's no longer synced.
    pub(crate) fn forget(&self, doc: &NamespaceId) {
        let mut state = self.state.lock().unwrap();
        let doc = doc.to_string();
        let times = state.times.docs.remove(&doc).is_some();
        let left = state.times.left.remove(&doc).is_some();
        if times || left {
            self.save(&mut state);
        }
    }
}

impl crate::Node {
    /// Works out whether people other than the user sync `synced` (see
    /// [`crate::SyncedProfile::with_others`]) from what's known of `doc`,
    /// and saves it if it's changed: a profile followed from someone has
    /// them, and so does one that a computer other than the user's own
    /// (this one, those linked to it, and others that say they're the same
    /// person's) is listed in or has been seen syncing.
    pub(crate) async fn note_others(
        &self,
        doc: &iroh_docs::api::Doc,
        synced: &crate::SyncedProfile,
    ) -> Result<()> {
        let with_others = !synced.writable || {
            let id = doc.id();
            let left = self.seen.left_of(&id);
            let mut ours: HashSet<PublicKey> = self.device_peers().await?.into_iter().collect();
            ours.insert(self.id());
            let mine = self.me()?.person;
            let who: HashMap<PublicKey, crate::me::Who> =
                self.who_in(doc).await?.into_iter().collect();
            let listed = self
                .peers_in(doc)
                .await?
                .into_iter()
                .filter(|p| !p.gone)
                .map(|p| p.id);
            listed
                .chain(self.seen.of(&id).into_keys())
                .filter(|p| !ours.contains(p) && !left.contains(p))
                .any(|p| who.get(&p).is_none_or(|w| w.person != mine))
        };
        self.note_with_others(&synced.reference(), with_others)
    }

    /// The other machines syncing profile `profile`, or with `None`, the
    /// user's other computers (none if this one isn't linked): those that
    /// can change it, then any others that are around or have synced it
    /// with this one before, which only follow it. Each comes with how it's
    /// connected right now.
    pub async fn connections(&self, profile: Option<&ProfileRef>) -> Result<Vec<PeerLink>> {
        let Some((doc, listed_role, other_role)) = self.doc_for(profile).await? else {
            return Ok(Vec::new());
        };
        let me = self.id();
        let id = doc.id();
        let online = self.neighbours.of(&id);
        let seen = self.seen.of(&id);
        // until it's back in the swarm
        let left = self.seen.left_of(&id);
        let hidden = |id: &PublicKey| left.contains(id) && !online.contains(id);
        // the user's own computers are that in any document they're in
        let devices: HashSet<PublicKey> = match profile {
            Some(_) => self.device_peers().await?.into_iter().collect(),
            None => HashSet::new(),
        };
        // what the people at the others go by, but not the user, whose
        // computers would all be called the same
        let mine = self.me()?.person;
        let goes_by: HashMap<PublicKey, String> = match profile {
            Some(_) => self
                .who_in(&doc)
                .await?
                .into_iter()
                .filter(|(_, who)| who.person != mine)
                .filter_map(|(id, who)| Some((id, who.name?)))
                .collect(),
            None => HashMap::new(),
        };
        let mut skip = HashSet::from([me]);
        let mut peers = Vec::new();
        let now = Timestamp::now();
        let add = |id: PublicKey, role: Role| {
            let link = self.tracker.link(&id);
            // a swarm's neighbours can come before they're watched for
            let online = online.contains(&id) || link.is_some();
            if online {
                self.seen.saw(doc.id(), id, now);
            }
            PeerLink {
                id,
                role: if devices.contains(&id) {
                    Role::Device
                } else {
                    role
                },
                online,
                link,
                last_seen: if online {
                    Some(now)
                } else {
                    seen.get(&id).copied()
                },
                goes_by: if devices.contains(&id) {
                    None
                } else {
                    goes_by.get(&id).cloned()
                },
            }
        };
        let listed = self.peers_in(&doc).await?;
        for peer in &listed {
            if skip.insert(peer.id) && !peer.gone && !hidden(&peer.id) {
                peers.push(add(peer.id, listed_role));
            }
        }
        let mut others: Vec<_> = online.iter().chain(seen.keys()).copied().collect();
        others.sort();
        for other in others {
            if skip.insert(other) && !hidden(&other) {
                peers.push(add(other, other_role));
            }
        }
        Ok(peers)
    }

    /// Stops listing `peer` among those syncing profile `profile`, or with
    /// `None`, among the user's other computers, here: for one that's gone
    /// for good without saying so (see [`crate::leaving`]). Nothing changes
    /// anywhere else, and it's listed again if it's ever back.
    pub async fn forget_peer(&self, profile: Option<&ProfileRef>, peer: &PublicKey) -> Result<()> {
        let Some((doc, ..)) = self.doc_for(profile).await? else {
            return Ok(());
        };
        self.seen.hide(doc.id(), *peer);
        Ok(())
    }

    /// [`Node::connections`], for a node that's only just started: it
    /// starts syncing the document, and waits up to `wait` for the
    /// machines that can change it to connect.
    pub async fn check_connections(
        &self,
        profile: Option<&ProfileRef>,
        wait: Duration,
    ) -> Result<Vec<PeerLink>> {
        let Some((doc, ..)) = self.doc_for(profile).await? else {
            return Ok(Vec::new());
        };
        self.start(&doc).await?;
        let until = tokio::time::Instant::now() + wait;
        loop {
            let peers = self.connections(profile).await?;
            let all_there = peers
                .iter()
                .filter(|p| p.role != Role::Follower)
                .all(|p| p.link.as_ref().is_some_and(|l| l.latency.is_some()));
            if all_there || tokio::time::Instant::now() >= until {
                return Ok(peers);
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }

    /// Profile `profile`'s document, or the devices document, with what
    /// the machines in its `peer/` keys are to it, and what any others
    /// are; `None` if there's no devices document.
    async fn doc_for(
        &self,
        profile: Option<&ProfileRef>,
    ) -> Result<Option<(iroh_docs::api::Doc, Role, Role)>> {
        Ok(match profile {
            Some(profile) => {
                let Some(synced) = self.synced_profile(profile)? else {
                    anyhow::bail!(tr!("sync-not-synced"));
                };
                Some((self.open(&synced).await?, Role::Writer, Role::Follower))
            }
            None => self
                .devices_doc()
                .await?
                .map(|doc| (doc, Role::Device, Role::Device)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(direct: bool, ms: Option<u64>) -> Link {
        Link {
            route: if direct {
                Route::Direct
            } else {
                Route::Relay {
                    url: "https://relay.example/".to_owned(),
                }
            },
            latency: ms.map(Duration::from_millis),
        }
    }

    #[test]
    fn a_direct_link_beats_a_quicker_relayed_one() {
        assert_eq!(
            better(link(false, Some(5)), link(true, Some(50))),
            link(true, Some(50))
        );
        assert_eq!(
            better(link(true, Some(50)), link(false, Some(5))),
            link(true, Some(50))
        );
        assert_eq!(
            better(link(true, Some(50)), link(true, Some(5))),
            link(true, Some(5))
        );
        assert_eq!(
            better(link(true, None), link(true, Some(5))),
            link(true, Some(5))
        );
    }

    #[test]
    fn the_connect_setting_is_kept() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(connect(tmp.path()).unwrap(), Connect::Any);
        set_connect(tmp.path(), Connect::Relay).unwrap();
        assert_eq!(connect(tmp.path()).unwrap(), Connect::Relay);
    }

    #[test]
    fn when_machines_were_seen_is_kept_between_runs() {
        let tmp = tempfile::tempdir().unwrap();
        let doc = NamespaceId::from(&[1; 32]);
        let peer = iroh::SecretKey::from_bytes(&[2; 32]).public();
        let at = Timestamp::from_second(1_800_000_000).unwrap();
        let seen = Seen::load(tmp.path());
        seen.saw(doc, peer, at);
        // an older one doesn't go back in time
        seen.saw(doc, peer, Timestamp::from_second(1).unwrap());
        seen.flush();
        assert_eq!(Seen::load(tmp.path()).of(&doc).get(&peer), Some(&at));
    }

    #[test]
    fn a_machine_that_left_is_kept_until_its_back() {
        let tmp = tempfile::tempdir().unwrap();
        let doc = NamespaceId::from(&[1; 32]);
        let other = NamespaceId::from(&[3; 32]);
        let peer = iroh::SecretKey::from_bytes(&[2; 32]).public();
        let seen = Seen::load(tmp.path());
        // only for a document something's been seen in
        seen.left(other, peer);
        assert!(seen.left_of(&other).is_empty());
        seen.saw(doc, peer, Timestamp::now());
        seen.left(doc, peer);
        // its swarm saying it's gone doesn't bring it back
        seen.saw(doc, peer, Timestamp::now());
        assert!(Seen::load(tmp.path()).left_of(&doc).contains(&peer));
        // what the swarm says just after is from before it left
        assert!(seen.just_left(doc, peer));
        assert!(!seen.just_left(NamespaceId::from(&[4; 32]), peer));
        seen.back(doc, peer);
        assert!(Seen::load(tmp.path()).left_of(&doc).is_empty());
        // forgetting one doesn't need it to have been seen
        seen.hide(other, peer);
        assert!(Seen::load(tmp.path()).left_of(&other).contains(&peer));
    }
}
