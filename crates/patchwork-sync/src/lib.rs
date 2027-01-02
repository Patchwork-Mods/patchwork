//! Keeping profiles in step between machines, peer to peer, with iroh.
//!
//! Each synced profile is an iroh-docs document holding the entries of
//! [`patchwork_core::sync`]; iroh-docs keeps the newest value of each key,
//! whoever wrote it. The core knows nothing about networking: this crate
//! only goes through those entries, [`Patchwork::apply_synced`] and
//! friends, and [`Patchwork::watch_profiles`].
//!
//! There are three ways to share:
//!
//! - Between one person's own computers ([`Node::link_devices`]): every
//!   profile on any of them, including ones made later, is kept in step on
//!   all of them. A devices document lists each profile's document, as
//!   `profile/<uuid>`, with a ticket to it, the mods the user follows
//!   (see [`follows`]), each profile's personal layer (see
//!   [`personal`]) and the shared sets, folders linked in more profiles
//!   than one (see [`sets`]), which go to no one else.
//! - With friends ([`Node::share`], writable): everyone can change the
//!   profile, and every change goes to everyone. Whoever can write to a
//!   document puts themselves in it as `peer/<endpoint id>`, so everyone
//!   knows everyone else, and gets changes from whoever's online, not just
//!   from whoever made them.
//! - Read only ([`Node::share`], not writable): others follow the profile.
//!   They can add mods of their own, which go in the profile's personal
//!   layer, so to their own computers but no one else's (see
//!   [`Patchwork::is_followed`]). Only those with write access can change
//!   what's in the document: iroh-docs refuses entries not signed with its
//!   key, and every file is checked against its hash, so followers can pass
//!   the profile on to each other but can't slip anything into it.
//!
//! Mods aren't sent between machines, only what they are; each machine
//! downloads them from their sources itself. Local mods, which have no
//! source, are the exception: their files go in the document too, under
//! `file/` (see [`files`]), and machines that don't have them get them from
//! one that does.
//!
//! Synced changes are saved and downloaded straight away, but never
//! deployed: that's always up to whoever's at the machine.
//!
//! Write access can't be taken back from a document, so removing a friend
//! moves everyone else to a new one (see [`moves`]).

use patchwork_core::i18n::{Catalog, DEFAULT};

/// Syncing's own messages, in `locales/<language>/sync.ftl`.
pub static MESSAGES: Catalog = &[(DEFAULT, include_str!("../locales/en-US/sync.ftl"))];

/// Formats one of [`MESSAGES`], like `patchwork_core::tr!`.
macro_rules! tr {
    ($($t:tt)*) => { patchwork_core::tr!(in $crate::MESSAGES; $($t)*) };
}

use std::collections::hash_map::Entry;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use futures_util::stream::FuturesUnordered;
use futures_util::{Stream, StreamExt};
use iroh::endpoint::presets::{self, Preset};
use iroh::protocol::Router;
use iroh::{Endpoint, EndpointAddr, PublicKey, SecretKey};
use iroh_blobs::api::downloader::Downloader;
use iroh_blobs::store::fs::FsStore;
use iroh_blobs::{BlobsProtocol, Hash};
use iroh_docs::api::Doc;
use iroh_docs::api::protocol::{AddrInfoOptions, ShareMode};
use iroh_docs::engine::LiveEvent;
use iroh_docs::protocol::Docs;
use iroh_docs::store::Query;
use iroh_docs::{AuthorId, CapabilityKind, DocTicket, NamespaceId};
use iroh_mdns_address_lookup::MdnsAddressLookup;
use jiff::Timestamp;
use patchwork_core::profile::ProfileRef;
use patchwork_core::sync::{Entries, FILE, MOD, MOVED, PEER, REMOVED};
use patchwork_core::{Error, Patchwork, SyncApplied};
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, mpsc};
use uuid::Uuid;

pub mod files;
mod follows;
mod leaving;
pub mod links;
mod me;
pub mod moves;
pub mod names;
mod personal;
pub mod sending;
mod sets;

pub use links::{Connect, Link, PeerLink, Role, Route, connect, set_connect};
pub use me::{Who, me, set_my_name};
pub use moves::Removed;
pub use names::{peer_names, set_peer_name};
pub use sending::{Person, To, send, waiting};

/// How long a one-off sync waits to hear from other machines.
pub const SYNC_TIMEOUT: Duration = Duration::from_secs(20);

/// The mDNS service machines announce themselves under on the local
/// network, so only patchwork's find each other.
const MDNS_SERVICE: &str = "patchwork";

/// How long a one-off sync stays around after handing out local mods'
/// files, so machines online at the time can fetch them.
const SENT_FILES_GRACE: Duration = Duration::from_secs(5);

/// How long fetching one file from other machines can take before it's
/// left for the next sync.
const FETCH_TIMEOUT: Duration = Duration::from_secs(120);

/// How often a running [`Node`] checks synced profiles for changes made by
/// hand, which [`Patchwork::watch_profiles`] can't see.
const HAND_EDITS_EVERY: Duration = Duration::from_secs(2);

/// Whether `key`, in a profile's document, is the sync layer's rather than
/// one of [`patchwork_core::sync`]'s.
fn sync_layer_key(key: &str) -> bool {
    key.starts_with(FILE)
        || key.starts_with(PEER)
        || key == MOVED
        || key.starts_with(me::WHO)
        || key.starts_with(sending::SENT)
}

/// Marks the devices document (see the [crate docs](crate)), so that
/// joining can tell it from a profile's.
const DEVICES: &str = "devices";

/// In the devices document, a ticket to a profile's document, or
/// [`REMOVED`] once it's no longer synced.
const DEVICE_PROFILE: &str = "profile/";

/// A profile this machine syncs, as kept in `<data>/sync/profiles.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncedProfile {
    pub profile: Uuid,
    /// The iroh-docs document it's synced through.
    pub doc: String,
    /// Whether this machine can change it, or only follows it.
    pub writable: bool,
    /// Whether it's been on this machine, so that if it's gone, it was
    /// removed, rather than not having arrived yet.
    #[serde(default)]
    pub arrived: bool,
    /// Whether its document has moved somewhere this machine hasn't been
    /// told about yet (see [`moves`]), so changes from it aren't taken.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub moved: bool,
    /// The document it was synced through before it last moved, so word
    /// of that move is known to be old news.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_from: Option<String>,
    /// The machines, by endpoint id, still to be told it moved.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub to_tell: Vec<String>,
    /// Whether people other than the user sync it too (it's followed from
    /// someone, or someone else's computer has synced it), as last worked
    /// out while syncing it ([`Node::note_others`]); not just the user's
    /// own computers.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub with_others: bool,
}

impl SyncedProfile {
    fn new(profile: Uuid, doc: &Doc, writable: bool, arrived: bool) -> Self {
        Self {
            profile,
            doc: doc.id().to_string(),
            writable,
            arrived,
            moved: false,
            moved_from: None,
            to_tell: Vec::new(),
            with_others: false,
        }
    }

    pub fn reference(&self) -> ProfileRef {
        ProfileRef { uuid: self.profile }
    }

    fn namespace(&self) -> Result<NamespaceId> {
        self.doc
            .parse()
            .map_err(|e| anyhow!("bad document id `{}`: {e}", self.doc))
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct SyncedProfiles {
    /// The devices document, if this machine's linked to others.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    devices: Option<String>,
    #[serde(default, rename = "profile")]
    profiles: Vec<SyncedProfile>,
}

/// What [`Node::join`] joined.
#[derive(Debug)]
pub enum Joined {
    /// A profile, shared with [`Node::share`].
    Profile(Outcome),
    /// The user's other computers, with this many profiles between them.
    Devices { profiles: usize },
}

/// What [`Node::start_join`] joined: a profile only saved so far, or the
/// user's other computers.
#[derive(Debug)]
pub enum Joining {
    /// A profile, shared with [`Node::share`], saved here, whose files and
    /// mods [`Node::finish_join`] fetches.
    Profile(Box<JoinedProfile>),
    /// The user's other computers, with this many profiles between them.
    Devices { profiles: usize },
}

/// A profile [`Node::start_join`] has saved here, with its files and mods
/// still to fetch.
#[derive(Debug)]
pub struct JoinedProfile {
    pub profile: ProfileRef,
    doc: Doc,
    synced: SyncedProfile,
    applied: SyncApplied,
}

/// What a ticket says about where to find this machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Addresses {
    /// Its relay and its IP addresses, so others can connect straight to
    /// it. For tickets handed to people the user knows.
    #[default]
    Included,
    /// Only its relay, to start from, which keeps its IP addresses out of a
    /// ticket that's posted publicly. Once others connect they may still
    /// learn them, since iroh trades them to connect directly.
    Hidden,
}

impl Addresses {
    fn options(self) -> AddrInfoOptions {
        match self {
            Addresses::Included => AddrInfoOptions::RelayAndAddresses,
            Addresses::Hidden => AddrInfoOptions::Relay,
        }
    }
}

/// A document [`Node::run`] hears from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Watched {
    Devices,
    Profile(Uuid),
}

/// What syncing a profile once did.
#[derive(Debug)]
pub struct Outcome {
    pub profile: ProfileRef,
    /// `None` if nothing's arrived from the document yet.
    pub applied: Option<SyncApplied>,
    /// How many local mods' files came from other machines.
    pub received_files: usize,
    /// How many files of local mods this machine has were handed out.
    pub sent_files: usize,
    /// Things that didn't work but didn't stop the sync, like a mod that
    /// couldn't be locked or downloaded.
    pub warnings: Vec<String>,
    /// Whether the profile's document has moved (see [`moves`]) without
    /// this machine being told where, so nothing was synced. Someone
    /// syncing it hands the new one over when they're next both online,
    /// unless this machine was removed, or only follows the profile, in
    /// which case it needs a new ticket.
    pub moved: bool,
    /// How many lots of settings someone sent arrived (see [`sending`]).
    pub received_sent: usize,
}

impl Outcome {
    fn nothing(profile: ProfileRef) -> Self {
        Self {
            profile,
            applied: None,
            received_files: 0,
            sent_files: 0,
            warnings: Vec::new(),
            moved: false,
            received_sent: 0,
        }
    }
}

/// A `peer/` entry: a machine syncing a document.
struct Peer {
    id: PublicKey,
    /// Where it was last, if that's arrived.
    addr: Option<EndpointAddr>,
    /// Its id was reset (see [`Node::reset_id`]), so it's not there.
    gone: bool,
}

impl Peer {
    fn addr(&self) -> EndpointAddr {
        self.addr
            .clone()
            .unwrap_or_else(|| EndpointAddr::new(self.id))
    }
}

/// This machine's iroh node: its endpoint, and the documents and blobs it
/// syncs. Everything it keeps is under [`patchwork_core::paths::Paths::sync`].
pub struct Node {
    router: Router,
    blobs: FsStore,
    downloader: Downloader,
    docs: Docs,
    author: AuthorId,
    dir: PathBuf,
    /// Something happened in one of the documents.
    doc_events: mpsc::UnboundedSender<Watched>,
    doc_events_rx: Mutex<Option<mpsc::UnboundedReceiver<Watched>>>,
    /// Documents whose events are being passed on, by what passes them on.
    watching: Mutex<HashMap<Watched, tokio::task::AbortHandle>>,
    /// The handle to each document opened so far. iroh-docs counts every
    /// handle it gives out, and won't drop a document until they're all
    /// closed, so each is only opened once.
    open_docs: Mutex<HashMap<NamespaceId, Doc>>,
    /// Word of moves from other machines, for [`Node::run`] or
    /// [`Node::sync_once`] to take.
    moves_rx: Mutex<Option<mpsc::UnboundedReceiver<moves::Incoming>>>,
    /// The machines being told of a move right now, by profile.
    telling: Mutex<HashSet<(Uuid, PublicKey)>>,
    /// Every connection to another machine (see [`links`]).
    tracker: links::Tracker,
    /// What keeps track of each open document's swarm and syncs (see
    /// [`Node::observe`]).
    observing: Mutex<HashMap<NamespaceId, tokio::task::AbortHandle>>,
    /// Who's in each document's swarm.
    neighbours: std::sync::Arc<links::Neighbours>,
    /// When each machine was last seen in each document.
    seen: std::sync::Arc<links::Seen>,
    /// Set to stop [`Node::run`].
    stopping: tokio::sync::watch::Sender<bool>,
    /// Settings sent from other machines, for [`Node::run`] or
    /// [`Node::sync_once`] to take (see [`sending`]).
    sent_rx: Mutex<Option<mpsc::UnboundedReceiver<sending::Incoming>>>,
    /// The settings being sent right now, and to which machine.
    delivering: Mutex<HashSet<(Uuid, PublicKey)>>,
    /// Something was added to the outbox.
    outbox_changed: std::sync::Arc<tokio::sync::Notify>,
    /// The settings done with that the devices document has, by profile.
    sent_done_seen: Mutex<HashSet<(Uuid, Uuid)>>,
}

impl Node {
    /// Starts the node, with the key this machine always uses, made the
    /// first time. Other machines are found through iroh's relays and
    /// address lookup, and reached the ways [`connect`] allows.
    ///
    /// Machines on the same network also find each other over mDNS, so they
    /// still sync while the internet's down (unless only relays are
    /// allowed, as they'd learn each other's addresses).
    pub async fn spawn(dir: &Path) -> Result<Self> {
        Self::spawn_inner(dir, presets::N0, true).await
    }

    /// [`Node::spawn`], with the endpoint set up by `preset`. With
    /// [`presets::Minimal`], other machines can only be reached at the
    /// addresses in a ticket, which is how the tests run offline.
    pub async fn spawn_with(dir: &Path, preset: impl Preset) -> Result<Self> {
        Self::spawn_inner(dir, preset, false).await
    }

    /// [`Node::spawn_with`], and with `lan`, looking for other machines on
    /// the same network over mDNS.
    async fn spawn_inner(dir: &Path, preset: impl Preset, lan: bool) -> Result<Self> {
        fs::create_dir_all(dir).with_context(|| dir.display().to_string())?;
        let key = secret_key(&dir.join("secret.key"))?;
        let tracker = links::Tracker::default();
        let mut builder = Endpoint::builder(preset)
            .secret_key(key)
            .hooks(tracker.clone());
        let connect = connect(dir)?;
        builder = match connect {
            Connect::Any => builder,
            Connect::Direct => builder.clear_relay_transports(),
            Connect::Relay => builder.clear_ip_transports(),
        };
        if lan && connect != Connect::Relay {
            // only patchwork's machines, rather than every iroh app's
            builder =
                builder.address_lookup(MdnsAddressLookup::builder().service_name(MDNS_SERVICE));
        }
        let endpoint = builder
            .bind()
            .await
            .context("starting the network endpoint")?;
        let blobs = FsStore::load(dir.join("blobs"))
            .await
            .context("opening the blob store")?;
        let gossip = iroh_gossip::Gossip::builder().spawn(endpoint.clone());
        let docs_dir = dir.join("docs");
        fs::create_dir_all(&docs_dir).with_context(|| docs_dir.display().to_string())?;
        let docs = Docs::persistent(docs_dir)
            .spawn(endpoint.clone(), (*blobs).clone(), gossip.clone())
            .await
            .context("opening the document store")?;
        let (moves_tx, moves_rx) = mpsc::unbounded_channel();
        let (sent_tx, sent_rx) = mpsc::unbounded_channel();
        let neighbours = std::sync::Arc::new(links::Neighbours::default());
        let seen = std::sync::Arc::new(links::Seen::load(dir));
        let router = Router::builder(endpoint)
            .accept(iroh_blobs::ALPN, BlobsProtocol::new(&blobs, None))
            .accept(iroh_gossip::ALPN, gossip)
            .accept(iroh_docs::ALPN, docs.clone())
            .accept(moves::ALPN, moves::Handler::new(moves_tx))
            .accept(sending::ALPN, sending::Handler::new(sent_tx))
            .accept(
                leaving::ALPN,
                leaving::Handler::new(neighbours.clone(), seen.clone()),
            )
            .spawn();
        let author = docs.author_default().await?;
        let downloader = blobs.downloader(router.endpoint());
        let (doc_events, rx) = mpsc::unbounded_channel();
        Ok(Self {
            router,
            blobs,
            downloader,
            docs,
            author,
            dir: dir.to_owned(),
            doc_events,
            doc_events_rx: Mutex::new(Some(rx)),
            watching: Mutex::default(),
            open_docs: Mutex::default(),
            moves_rx: Mutex::new(Some(moves_rx)),
            telling: Mutex::default(),
            tracker,
            observing: Mutex::default(),
            neighbours,
            seen,
            stopping: tokio::sync::watch::channel(false).0,
            sent_rx: Mutex::new(Some(sent_rx)),
            delivering: Mutex::default(),
            outbox_changed: Default::default(),
            sent_done_seen: Mutex::default(),
        })
    }

    pub async fn shutdown(self) -> Result<()> {
        self.stop().await
    }

    /// Stops the node in place, closing its files, for when it can't be
    /// given up (like moving patchwork's data folder, which it's in). It
    /// can't be used afterwards.
    pub async fn stop(&self) -> Result<()> {
        self.seen.flush();
        self.router.shutdown().await?;
        // the blob store can stop without answering, which is just as
        // stopped
        let _ = self.blobs.shutdown().await;
        Ok(())
    }

    /// Makes [`Node::run`] return once it's done what it's in the middle
    /// of, so the node can be stopped without cutting a sync short.
    pub fn stop_running(&self) {
        self.stopping.send_replace(true);
    }

    /// The id other machines know this one by. It's the same in every
    /// document, until [`Node::reset_id`].
    pub fn id(&self) -> PublicKey {
        self.router.endpoint().id()
    }

    /// Gives this machine a new id, which it's known by from when it's
    /// next started. Every document it could announce itself in is told
    /// the old id is gone, so others stop trying to reach it there; that
    /// goes out the next time it syncs. Profiles stay synced as they are,
    /// since what lets a machine into a document is its ticket, not its
    /// id. Tickets handed out before still work, but as they point at the
    /// old id, joining with one finds this machine only through others
    /// already syncing.
    pub async fn reset_id(self) -> Result<PublicKey> {
        let old = self.id();
        let key = format!("{PEER}{old}");
        let mut docs = Vec::new();
        if let Some(doc) = self.devices_doc().await? {
            docs.push(doc);
        }
        for synced in self.synced()? {
            if synced.writable
                && let Some(doc) = self.doc(synced.namespace()?).await?
            {
                docs.push(doc);
            }
        }
        let mut written = Ok(());
        for doc in &docs {
            written = self.write(doc, vec![(key.clone(), REMOVED.to_vec())]).await;
            if written.is_err() {
                break;
            }
        }
        let dir = self.dir.clone();
        self.shutdown().await?;
        // a machine that's still `old` writes itself back the next time it
        // syncs, so a failure part way leaves nothing to undo
        written?;
        new_secret_key(&dir.join("secret.key"))
    }

    /// The profiles this machine syncs.
    pub fn synced(&self) -> Result<Vec<SyncedProfile>> {
        synced_profiles(&self.dir)
    }

    pub fn synced_profile(&self, profile: &ProfileRef) -> Result<Option<SyncedProfile>> {
        Ok(self
            .synced()?
            .into_iter()
            .find(|s| s.profile == profile.uuid))
    }

    /// Whether every profile here is kept in step with the user's other
    /// computers; see [`Node::link_devices`].
    pub fn devices_linked(&self) -> Result<bool> {
        devices_linked(&self.dir)
    }

    fn save_list(&self, list: &SyncedProfiles) -> Result<()> {
        let text = toml::to_string(list)?;
        let path = self.profiles_file();
        fs::write(&path, text).with_context(|| path.display().to_string())
    }

    fn remember(&self, synced: SyncedProfile) -> Result<()> {
        let mut list = read_list(&self.dir)?;
        list.profiles.retain(|s| s.profile != synced.profile);
        list.profiles.push(synced);
        self.save_list(&list)
    }

    /// Saves whether people other than the user sync `profile`, if it's
    /// still synced and that's changed.
    fn note_with_others(&self, profile: &ProfileRef, with_others: bool) -> Result<()> {
        let mut list = read_list(&self.dir)?;
        match list.profiles.iter_mut().find(|s| s.profile == profile.uuid) {
            Some(synced) if synced.with_others != with_others => {
                synced.with_others = with_others;
                self.save_list(&list)
            }
            _ => Ok(()),
        }
    }

    fn profiles_file(&self) -> PathBuf {
        profiles_file(&self.dir)
    }

    /// A ticket another machine can join `profile` with, starting to sync
    /// it if it isn't yet. With `writable`, whoever has the ticket can
    /// change the profile too; otherwise they can only follow it. Write
    /// access can't be taken back once it's given, short of moving
    /// everyone else to a new document ([`Node::remove_peers`]).
    pub async fn share(
        &self,
        pw: &Patchwork,
        profile: &ProfileRef,
        writable: bool,
        addresses: Addresses,
    ) -> Result<String> {
        let doc = match self.synced_profile(profile)? {
            Some(synced) => {
                if writable && !synced.writable {
                    bail!(tr!("sync-follower-cant-share"));
                }
                self.open(&synced).await?
            }
            None => {
                let doc = self.keep(self.docs.create().await?).await?;
                let entries = pw.start_sync(profile)?;
                self.write(&doc, entries.into_iter().collect()).await?;
                self.remember(SyncedProfile::new(profile.uuid, &doc, true, true))?;
                self.announce(&doc).await?;
                files::publish(self, pw, &doc, &files::shared(pw, profile)?).await?;
                doc
            }
        };
        self.watch(Watched::Profile(profile.uuid), &doc).await?;
        self.start(&doc).await?;
        let mode = if writable {
            ShareMode::Write
        } else {
            ShareMode::Read
        };
        ticket(&doc, mode, addresses).await
    }

    /// Joins whatever a ticket from [`Node::share`] or
    /// [`Node::link_devices`] is for, waiting up to `timeout` for it to
    /// arrive. A profile is saved here and its mods downloaded, but nothing
    /// is deployed. Linked computers' profiles arrive in the background,
    /// while [`Node::run`] runs.
    pub async fn join(&self, pw: &Patchwork, ticket: &str, timeout: Duration) -> Result<Joined> {
        Ok(match self.start_join(pw, ticket, timeout).await? {
            Joining::Profile(joined) => Joined::Profile(self.finish_join(pw, joined).await?),
            Joining::Devices { profiles } => Joined::Devices { profiles },
        })
    }

    /// [`Node::join`] up to the profile being saved here, so it can be
    /// shown while [`Node::finish_join`] fetches its files and mods.
    pub async fn start_join(
        &self,
        pw: &Patchwork,
        ticket: &str,
        timeout: Duration,
    ) -> Result<Joining> {
        let ticket: DocTicket = ticket
            .trim()
            .parse()
            .with_context(|| tr!("sync-not-a-ticket"))?;
        let writable = matches!(ticket.capability.kind(), CapabilityKind::Write);
        let (doc, events) = self.docs.import_and_subscribe(ticket).await?;
        let events = self.noted(doc.id(), events);
        let doc = self.keep(doc).await?;
        wait_for_sync(events, timeout).await;
        let entries = self.read_entries(&doc).await?;
        if entries.is_empty() {
            bail!(tr!("sync-nothing-arrived", seconds = timeout.as_secs()));
        }
        if entries.contains_key(DEVICES) {
            let profiles = self.join_devices(pw, doc, &entries).await?;
            return Ok(Joining::Devices { profiles });
        }
        let applied = pw.apply_synced(&entries, writable)?;
        let synced = SyncedProfile::new(applied.profile.uuid, &doc, writable, true);
        self.remember(synced.clone())?;
        self.watch(Watched::Profile(synced.profile), &doc).await?;
        Ok(Joining::Profile(Box::new(JoinedProfile {
            profile: synced.reference(),
            doc,
            synced,
            applied,
        })))
    }

    /// The rest of [`Node::join`] for a profile [`Node::start_join`] saved:
    /// its files, what's been sent to it, and its mods.
    pub async fn finish_join(&self, pw: &Patchwork, joined: Box<JoinedProfile>) -> Result<Outcome> {
        let JoinedProfile {
            doc,
            synced,
            applied,
            ..
        } = *joined;
        let outcome = self
            .finish_step(pw, &doc, &synced, Some(applied), Vec::new())
            .await?;
        // the user's other computers get it too
        if let Some(devices) = self.devices_doc().await? {
            // what it did is for the next sync to report
            self.sync_devices(pw, &devices).await?;
        }
        Ok(outcome)
    }

    /// Links this computer to the others `doc` is for: resolves to how many
    /// profiles they have between them.
    async fn join_devices(&self, pw: &Patchwork, doc: Doc, entries: &Entries) -> Result<usize> {
        let mut list = read_list(&self.dir)?;
        let id = doc.id().to_string();
        if list.devices.as_ref().is_some_and(|d| *d != id) {
            bail!(tr!("sync-already-linked"));
        }
        list.devices = Some(id);
        self.save_list(&list)?;
        self.announce(&doc).await?;
        self.watch(Watched::Devices, &doc).await?;
        self.sync_devices(pw, &doc).await?;
        Ok(entries
            .iter()
            .filter(|(k, v)| k.starts_with(DEVICE_PROFILE) && v.as_slice() != REMOVED)
            .count())
    }

    /// Stops syncing `profile` here. It stays on this machine as it is, and
    /// on any others as they are, but linked computers no longer pick it up.
    /// The others syncing it are told, so they stop listing this machine
    /// (see [`leaving`]); that takes a few seconds at most.
    pub async fn leave(&self, pw: &Patchwork, profile: &ProfileRef) -> Result<()> {
        let Some(synced) = self.synced_profile(profile)? else {
            bail!(tr!("sync-not-synced"));
        };
        // a document moved away from has been left already
        if !synced.moved
            && let Some(doc) = self.doc(synced.namespace()?).await?
        {
            self.say_goodbyes(&doc, synced.writable).await;
        }
        // off the list before its document closes, so `run` starting it
        // meanwhile can tell it's been left
        let mut list = read_list(&self.dir)?;
        list.profiles.retain(|s| s.profile != profile.uuid);
        self.save_list(&list)?;
        self.drop_doc(Watched::Profile(profile.uuid), synced.namespace()?)
            .await?;
        pw.stop_sync(profile)?;
        if let Some(devices) = self.devices_doc().await? {
            let key = format!("{DEVICE_PROFILE}{}", profile.uuid);
            self.write(&devices, vec![(key, REMOVED.to_vec())]).await?;
        }
        Ok(())
    }

    /// A ticket to link another of the user's own computers to this one.
    /// From then on, every profile on any of them (including ones made
    /// later, and ones shared with friends or followed) is kept in step on
    /// all of them. Whoever has the ticket can change all of them, so it's
    /// only for the user's own computers.
    pub async fn link_devices(&self, pw: &Patchwork) -> Result<String> {
        let doc = match self.devices_doc().await? {
            Some(doc) => doc,
            None => {
                let doc = self.keep(self.docs.create().await?).await?;
                self.write(&doc, vec![(DEVICES.to_owned(), b"{}".to_vec())])
                    .await?;
                let mut list = read_list(&self.dir)?;
                list.devices = Some(doc.id().to_string());
                self.save_list(&list)?;
                doc
            }
        };
        self.announce(&doc).await?;
        self.watch(Watched::Devices, &doc).await?;
        self.start(&doc).await?;
        self.sync_devices(pw, &doc).await?;
        ticket(&doc, ShareMode::Write, Addresses::Included).await
    }

    /// Stops keeping every profile in step with the user's other computers.
    /// Profiles synced so far stay synced; stop each with [`Node::leave`].
    pub async fn unlink_devices(&self) -> Result<()> {
        let mut list = read_list(&self.dir)?;
        let Some(id) = list.devices.take() else {
            bail!(tr!("sync-not-linked"));
        };
        let id: NamespaceId = id
            .parse()
            .map_err(|e| anyhow!("bad document id `{id}`: {e}"))?;
        self.drop_doc(Watched::Devices, id).await?;
        follows::forget(&self.dir)?;
        personal::forget(&self.dir)?;
        sets::forget(&self.dir)?;
        self.save_list(&list)
    }

    async fn devices_doc(&self) -> Result<Option<Doc>> {
        let Some(id) = read_list(&self.dir)?.devices else {
            return Ok(None);
        };
        let id: NamespaceId = id
            .parse()
            .map_err(|e| anyhow!("bad document id `{id}`: {e}"))?;
        self.doc(id).await
    }

    /// The handle to document `id`, if it's here.
    async fn doc(&self, id: NamespaceId) -> Result<Option<Doc>> {
        if let Some(doc) = self.open_docs.lock().unwrap().get(&id) {
            return Ok(Some(doc.clone()));
        }
        match self.docs.open(id).await? {
            Some(doc) => Ok(Some(self.keep(doc).await?)),
            None => Ok(None),
        }
    }

    /// Keeps a document's newly opened handle as the one to use, unless
    /// there's one already, in which case it's closed.
    async fn keep(&self, doc: Doc) -> Result<Doc> {
        let kept = match self.open_docs.lock().unwrap().entry(doc.id()) {
            Entry::Occupied(e) => Some(e.get().clone()),
            Entry::Vacant(e) => {
                e.insert(doc.clone());
                None
            }
        };
        match kept {
            Some(kept) => {
                doc.close().await?;
                Ok(kept)
            }
            None => {
                self.observe(&doc).await?;
                Ok(doc)
            }
        }
    }

    /// `events`, from document `id`, noting who's in its swarm and when
    /// each of them was last heard from as they go by (see [`links`]). Events
    /// from a document's import come before [`Node::observe`] can see them.
    fn noted<S: Stream<Item = Result<LiveEvent>>>(
        &self,
        id: NamespaceId,
        events: S,
    ) -> impl Stream<Item = Result<LiveEvent>> + use<S> {
        let neighbours = self.neighbours.clone();
        let seen = self.seen.clone();
        events.inspect(move |event| match event {
            // gossip can say a machine's joined just after it said
            // goodbye, from before it left
            Ok(LiveEvent::NeighborUp(peer)) if seen.just_left(id, *peer) => {}
            Ok(LiveEvent::NeighborUp(peer)) => {
                neighbours.up(id, *peer);
                seen.saw(id, *peer, Timestamp::now());
                seen.back(id, *peer);
            }
            Ok(LiveEvent::NeighborDown(peer)) => {
                neighbours.down(id, peer);
                seen.saw(id, *peer, Timestamp::now());
            }
            // iroh-docs doesn't always say when a sync finished (not when
            // two overlap), so whatever comes from a machine counts
            Ok(LiveEvent::SyncFinished(e)) if e.result.is_ok() => {
                if let Ok(at) = Timestamp::try_from(e.finished) {
                    seen.saw(id, e.peer, at);
                }
            }
            Ok(LiveEvent::InsertRemote { from, .. }) => seen.saw(id, *from, Timestamp::now()),
            _ => {}
        })
    }

    /// Keeps track of who's in `doc`'s swarm, and when each of them was
    /// last heard from, for as long as it's open (see [`links`]).
    async fn observe(&self, doc: &Doc) -> Result<()> {
        let id = doc.id();
        let events = self.noted(id, doc.subscribe().await?);
        let observer = tokio::spawn(async move {
            let mut events = std::pin::pin!(events);
            while events.next().await.is_some() {}
        });
        if let Some(previous) = self
            .observing
            .lock()
            .unwrap()
            .insert(id, observer.abort_handle())
        {
            previous.abort();
        }
        Ok(())
    }

    /// Stops syncing document `id`, and removes it from this machine.
    async fn drop_doc(&self, watched: Watched, id: NamespaceId) -> Result<()> {
        if let Some(watcher) = self.watching.lock().unwrap().remove(&watched) {
            watcher.abort();
        }
        self.forget_doc(id).await
    }

    /// Removes document `id` from this machine, leaving whatever watches it.
    async fn forget_doc(&self, id: NamespaceId) -> Result<()> {
        if let Some(doc) = self.doc(id).await? {
            self.open_docs.lock().unwrap().remove(&id);
            doc.leave().await?;
            doc.close().await?;
        }
        if let Some(observer) = self.observing.lock().unwrap().remove(&id) {
            observer.abort();
        }
        self.neighbours.clear(&id);
        self.seen.forget(&id);
        self.docs.drop_doc(id).await?;
        Ok(())
    }

    /// Starts syncing the profiles the user's other computers have put in
    /// the devices document, which arrive as [`Node::run`] hears from their
    /// documents, and puts in this computer's; then keeps follows, sets and
    /// personal layers in step, returning what that did for each profile
    /// it did anything for.
    async fn sync_devices(&self, pw: &Patchwork, doc: &Doc) -> Result<Vec<Outcome>> {
        self.sync_person(doc).await?;
        let entries = self.read_entries(doc).await?;
        let keys = self.keys(doc).await?;
        let synced = self.synced()?;
        for (key, value) in &entries {
            let Some(uuid) = key.strip_prefix(DEVICE_PROFILE) else {
                continue;
            };
            let Ok(uuid) = uuid.parse::<Uuid>() else {
                continue;
            };
            if value.as_slice() == REMOVED || synced.iter().any(|s| s.profile == uuid) {
                continue;
            }
            let ticket: String = serde_json::from_slice(value)
                .with_context(|| tr!("sync-ticket-unreadable", profile = uuid.to_string()))?;
            let ticket: DocTicket = ticket.parse().with_context(|| tr!("sync-not-a-ticket"))?;
            let writable = matches!(ticket.capability.kind(), CapabilityKind::Write);
            let profile_doc = self.keep(self.docs.import(ticket).await?).await?;
            self.remember(SyncedProfile::new(uuid, &profile_doc, writable, false))?;
            self.watch(Watched::Profile(uuid), &profile_doc).await?;
            self.start(&profile_doc).await?;
        }
        for (profile, _) in pw.profiles()? {
            let key = format!("{DEVICE_PROFILE}{}", profile.uuid);
            // removed ones stay removed, even before word of it has
            // all arrived, rather than being put back over it
            if keys.contains(&key) {
                continue;
            }
            let writable = self.synced_profile(&profile)?.is_none_or(|s| s.writable);
            let ticket = self
                .share(pw, &profile, writable, Addresses::Included)
                .await?;
            self.write(doc, vec![(key, serde_json::to_vec(&ticket)?)])
                .await?;
        }
        self.sync_follows(pw, doc).await?;
        self.sync_sent_done(pw, doc).await?;
        // first, so the sets included personally are here
        let mut outcomes = self.sync_sets(pw, doc).await?;
        outcomes.extend(self.sync_personal(pw, doc).await?);
        Ok(outcomes)
    }

    /// Whether `synced` was here and has since been removed, so should stop
    /// being synced.
    fn removed(&self, pw: &Patchwork, synced: &SyncedProfile) -> bool {
        synced.arrived && pw.load_profile(&synced.reference()).is_err()
    }

    /// Syncs every synced profile once with whichever other machines can be
    /// reached within `timeout`, then stops.
    pub async fn sync_once(&self, pw: &Patchwork, timeout: Duration) -> Result<Vec<Outcome>> {
        let mut outcomes = self.take_moves(pw).await;
        if let Some(doc) = self.devices_doc().await? {
            let events = doc.subscribe().await?;
            // in case this machine's id has changed since it was linked
            self.announce(&doc).await?;
            self.start(&doc).await?;
            wait_for_sync(events, timeout).await;
            outcomes.extend(self.sync_devices(pw, &doc).await?);
            doc.leave().await?;
        }
        for synced in self.synced()? {
            if self.removed(pw, &synced) {
                self.leave(pw, &synced.reference()).await?;
                continue;
            }
            if synced.moved {
                outcomes.push(Outcome {
                    moved: true,
                    ..Outcome::nothing(synced.reference())
                });
                continue;
            }
            let doc = self.open(&synced).await?;
            let events = doc.subscribe().await?;
            // what's changed here goes out first
            let mut warnings = self.publish_local(pw, &doc, &synced).await?;
            self.start(&doc).await?;
            wait_for_sync(events, timeout).await;
            let mut outcome = self.step(pw, &doc, &synced).await?;
            warnings.append(&mut outcome.warnings);
            outcome.warnings = warnings;
            if outcome.sent_files > 0 {
                tokio::time::sleep(SENT_FILES_GRACE).await;
            }
            doc.leave().await?;
            outcomes.push(outcome);
        }
        // others were told while this was syncing
        outcomes.append(&mut self.take_moves(pw).await);
        outcomes.append(&mut self.take_all_incoming_sent(pw).await);
        self.deliver_now().await?;
        for synced in self.synced()? {
            if !synced.to_tell.is_empty() {
                self.tell_now(&synced).await?;
            }
        }
        Ok(outcomes)
    }

    /// Keeps every synced profile in step until it's stopped, telling
    /// `on_sync` what each sync did. Profiles shared or joined while it
    /// runs are picked up.
    pub async fn run(&self, pw: &Patchwork, on_sync: impl Fn(Result<Outcome>)) -> Result<()> {
        let mut doc_events = self
            .doc_events_rx
            .lock()
            .unwrap()
            .take()
            .ok_or_else(|| anyhow!("the node is already running"))?;
        let mut moves_rx = self
            .moves_rx
            .lock()
            .unwrap()
            .take()
            .ok_or_else(|| anyhow!("the node is already running"))?;
        let mut changes = pw.watch_profiles();
        let mut stopping = self.stopping.subscribe();
        let mut hand_edits = tokio::time::interval(HAND_EDITS_EVERY);
        let mut tell_moves = tokio::time::interval(moves::TELL_EVERY);
        let mut telling = FuturesUnordered::new();
        let mut sent_rx = self
            .sent_rx
            .lock()
            .unwrap()
            .take()
            .ok_or_else(|| anyhow!("the node is already running"))?;
        let mut delivering = FuturesUnordered::new();
        let outbox_changed = self.outbox_changed.clone();
        if let Some(doc) = self.devices_doc().await? {
            self.announce(&doc).await?;
            self.watch(Watched::Devices, &doc).await?;
            self.start(&doc).await?;
            match self.sync_devices(pw, &doc).await {
                Ok(outcomes) => outcomes.into_iter().for_each(|o| on_sync(Ok(o))),
                Err(e) => on_sync(Err(e)),
            }
        }
        for synced in self.synced()? {
            if self.removed(pw, &synced) {
                if let Err(e) = self.leave(pw, &synced.reference()).await {
                    on_sync(Err(e));
                }
                continue;
            }
            if synced.moved {
                continue;
            }
            let started = async {
                let doc = self.open(&synced).await?;
                self.watch(Watched::Profile(synced.profile), &doc).await?;
                // what's changed here goes out first, so the first sync
                // takes it rather than it waiting on gossip
                on_sync(self.sync_profile(pw, &synced).await);
                self.start(&doc).await
            };
            if let Err(e) = started.await {
                // left while this was starting, which closed its document
                if self.synced_profile(&synced.reference())?.is_some() {
                    return Err(e);
                }
            }
        }
        loop {
            let watched = tokio::select! {
                () = async { let _ = stopping.wait_for(|s| *s).await; } => return Ok(()),
                Some(watched) = doc_events.recv() => watched,
                Some(incoming) = moves_rx.recv() => {
                    if let Some(outcome) = self.take_move(pw, incoming).await {
                        on_sync(outcome);
                    }
                    continue;
                }
                Some(incoming) = sent_rx.recv() => {
                    if let Some(outcome) = self.take_incoming_sent(pw, incoming).await {
                        on_sync(outcome);
                    }
                    continue;
                }
                () = outbox_changed.notified() => {
                    match self.deliveries().await {
                        Ok(sends) => delivering.extend(sends),
                        Err(e) => on_sync(Err(e)),
                    }
                    continue;
                }
                Some(delivered) = delivering.next(), if !delivering.is_empty() => {
                    if let Err(e) = self.delivered(delivered) {
                        on_sync(Err(e));
                    }
                    continue;
                }
                _ = tell_moves.tick() => {
                    match self.deliveries().await {
                        Ok(sends) => delivering.extend(sends),
                        Err(e) => on_sync(Err(e)),
                    }
                    match self.synced() {
                        Ok(synced) => {
                            for synced in synced.iter().filter(|s| !s.to_tell.is_empty()) {
                                match self.notices(synced).await {
                                    Ok(notices) => telling.extend(notices),
                                    Err(e) => on_sync(Err(e)),
                                }
                            }
                        }
                        Err(e) => on_sync(Err(e)),
                    }
                    continue;
                }
                Some(told) = telling.next(), if !telling.is_empty() => {
                    if let Err(e) = self.told(told) {
                        on_sync(Err(e));
                    }
                    continue;
                }
                change = changes.recv() => match change {
                    Ok(change) if !change.synced => Watched::Profile(change.profile.uuid),
                    Ok(_) => continue,
                    // too many at once; the next check catches up
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => return Ok(()),
                },
                _ = hand_edits.tick() => {
                    if self.follows_changed(pw)
                        && let Some(doc) = self.devices_doc().await?
                        && let Err(e) = self.sync_follows(pw, &doc).await
                    {
                        on_sync(Err(e));
                    }
                    if self.devices_linked().unwrap_or(false)
                        && self.sets_changed(pw)
                        && let Some(doc) = self.devices_doc().await?
                    {
                        match self.sync_sets(pw, &doc).await {
                            Ok(outcomes) => outcomes.into_iter().for_each(|o| on_sync(Ok(o))),
                            Err(e) => on_sync(Err(e)),
                        }
                    }
                    if self.devices_linked().unwrap_or(false)
                        && self.sent_done_changed(pw)
                        && let Some(doc) = self.devices_doc().await?
                        && let Err(e) = self.sync_sent_done(pw, &doc).await
                    {
                        on_sync(Err(e));
                    }
                    if self.devices_linked().unwrap_or(false)
                        && self.personal_changed(pw)
                        && let Some(doc) = self.devices_doc().await?
                    {
                        match self.sync_personal(pw, &doc).await {
                            Ok(outcomes) => outcomes.into_iter().for_each(|o| on_sync(Ok(o))),
                            Err(e) => on_sync(Err(e)),
                        }
                    }
                    for synced in self.synced()? {
                        let changed = synced.writable
                            && !synced.moved
                            && !self.removed(pw, &synced)
                            && !pw.unsynced_changes(&synced.reference()).unwrap_or_default().is_empty();
                        if changed {
                            on_sync(self.sync_profile(pw, &synced).await);
                        }
                    }
                    continue;
                }
            };
            // a burst of events is usually one change arriving, so each
            // document in it is synced once
            let mut due = BTreeSet::from([watched]);
            while let Ok(more) = doc_events.try_recv() {
                due.insert(more);
            }
            for watched in due {
                if let Err(e) = self.sync_watched(pw, watched, &on_sync).await {
                    on_sync(Err(e));
                }
            }
        }
    }

    async fn sync_watched(
        &self,
        pw: &Patchwork,
        watched: Watched,
        on_sync: &impl Fn(Result<Outcome>),
    ) -> Result<()> {
        let uuid = match watched {
            Watched::Devices => {
                if let Some(doc) = self.devices_doc().await? {
                    for outcome in self.sync_devices(pw, &doc).await? {
                        on_sync(Ok(outcome));
                    }
                }
                return Ok(());
            }
            Watched::Profile(uuid) => uuid,
        };
        let profile = ProfileRef { uuid };
        match self.synced_profile(&profile)? {
            Some(synced) if self.removed(pw, &synced) => self.leave(pw, &profile).await?,
            Some(synced) if synced.moved => {}
            Some(synced) => on_sync(self.sync_profile(pw, &synced).await),
            // a new profile, which linked computers get
            None => {
                if let Some(doc) = self.devices_doc().await?
                    && pw.load_profile(&profile).is_ok()
                {
                    for outcome in self.sync_devices(pw, &doc).await? {
                        on_sync(Ok(outcome));
                    }
                }
            }
        }
        Ok(())
    }

    async fn sync_profile(&self, pw: &Patchwork, synced: &SyncedProfile) -> Result<Outcome> {
        let doc = self.open(synced).await?;
        let mut warnings = self.publish_local(pw, &doc, synced).await?;
        let mut outcome = self.step(pw, &doc, synced).await?;
        warnings.append(&mut outcome.warnings);
        outcome.warnings = warnings;
        Ok(outcome)
    }

    /// Publishes what's changed here since the last sync. Whoever changes
    /// the profile relocks it, so a change to its mods is locked first and
    /// the lockfile goes out with it.
    async fn publish_local(
        &self,
        pw: &Patchwork,
        doc: &Doc,
        synced: &SyncedProfile,
    ) -> Result<Vec<String>> {
        let profile = synced.reference();
        let mut warnings = Vec::new();
        if !synced.writable || synced.moved || pw.load_profile(&profile).is_err() {
            return Ok(warnings);
        }
        let mut changes = pw.unsynced_changes(&profile)?;
        if changes.iter().any(|(key, _)| key.starts_with(MOD)) {
            match pw.lock(&profile, false).await {
                Ok(_) => changes = pw.unsynced_changes(&profile)?,
                // the change goes out anyway, to be locked wherever it's
                // next locked
                Err(e) => warnings.push(tr!("sync-lock-failed", error = e.to_string())),
            }
        }
        self.write(doc, changes).await?;
        Ok(warnings)
    }

    /// Takes what the document has now, publishes anything of this
    /// machine's it hasn't got yet, and fetches what the profile needs.
    async fn step(&self, pw: &Patchwork, doc: &Doc, synced: &SyncedProfile) -> Result<Outcome> {
        if synced.moved || self.has_moved(doc).await? {
            if !synced.moved {
                self.remember(SyncedProfile {
                    moved: true,
                    ..synced.clone()
                })?;
            }
            return Ok(Outcome {
                moved: true,
                ..Outcome::nothing(synced.reference())
            });
        }
        let entries = self.read_entries(doc).await?;
        // Taken once all of it's here: taken without part of it (the order,
        // say), it'd be published back without it. Its content arriving
        // brings it back here.
        if entries.is_empty() || self.still_arriving(doc, &entries).await? {
            return Ok(Outcome::nothing(synced.reference()));
        }
        let ours = self.ours(doc).await?;
        let applied = if synced.arrived {
            // removed here meanwhile, so it's left rather than brought back
            let Some(applied) = pw.update_synced_from(&entries, synced.writable, &ours)? else {
                return Ok(Outcome::nothing(synced.reference()));
            };
            applied
        } else {
            pw.apply_synced_from(&entries, synced.writable, &ours)?
        };
        if !synced.arrived {
            self.remember(SyncedProfile {
                arrived: true,
                ..synced.clone()
            })?;
        }
        let created = applied.created;
        let mut outcome = self
            .finish_step(pw, doc, synced, Some(applied), Vec::new())
            .await?;
        // its personal mods, from another of this person's computers
        if created
            && let Some(devices) = self.devices_doc().await?
            && let Some(personal) = self
                .sync_personal_of(pw, &devices, &synced.reference())
                .await?
        {
            outcome.received_files += personal.received_files;
            outcome.sent_files += personal.sent_files;
            outcome.warnings.extend(personal.warnings);
        }
        Ok(outcome)
    }

    async fn finish_step(
        &self,
        pw: &Patchwork,
        doc: &Doc,
        synced: &SyncedProfile,
        mut applied: Option<SyncApplied>,
        mut warnings: Vec<String>,
    ) -> Result<Outcome> {
        let profile = synced.reference();
        if let Some(applied) = &mut applied
            && synced.writable
        {
            self.write(doc, std::mem::take(&mut applied.unpublished))
                .await?;
        }
        if synced.writable {
            self.announce(doc).await?;
        }
        // personal mods' files go to the devices document (see `personal`)
        let shared = files::shared(pw, &profile)?;
        let sent_files = if synced.writable {
            files::publish(self, pw, doc, &shared).await?
        } else {
            0
        };
        let received_files =
            files::receive(self, pw, doc, &profile, &shared, &mut warnings).await?;
        let received_sent = self.receive_posted(pw, doc, &profile).await?;
        match pw.download_locked(&profile).await {
            // what has to be downloaded from the browser waits for the
            // user to deploy, which asks for it then; the mod list marks it
            Ok(()) | Err(Error::NeedsDownload(_)) => {}
            Err(e) => warnings.push(e.to_string()),
        }
        self.note_others(doc, synced).await?;
        Ok(Outcome {
            profile,
            applied,
            received_files,
            sent_files,
            warnings,
            moved: false,
            received_sent,
        })
    }

    async fn write(&self, doc: &Doc, changes: Vec<(String, Vec<u8>)>) -> Result<()> {
        for (key, value) in changes {
            doc.set_bytes(self.author, doc_key(&key), value).await?;
        }
        Ok(())
    }

    /// The newest value of every key in `doc` but the sync layer's own,
    /// leaving out any whose content hasn't arrived yet.
    async fn read_entries(&self, doc: &Doc) -> Result<Entries> {
        let mut entries = Entries::new();
        let stream = doc.get_many(Query::single_latest_per_key().build()).await?;
        let mut stream = std::pin::pin!(stream);
        while let Some(entry) = stream.next().await {
            let entry = entry?;
            let Some(key) = entry_key(entry.key()) else {
                continue;
            };
            if sync_layer_key(key) {
                continue;
            }
            match self.blobs.get_bytes(entry.content_hash()).await {
                Ok(value) => {
                    entries.insert(key.to_owned(), value.to_vec());
                }
                // it'll be taken once it's here
                Err(_) => continue,
            }
        }
        Ok(entries)
    }

    /// The keys in `doc` whose newest value was written by this person's
    /// own computers: this one, and those linked to it, which are the ones
    /// that write to the devices document.
    async fn ours(&self, doc: &Doc) -> Result<HashSet<String>> {
        let mut authors = HashSet::from([self.author]);
        if let Some(devices) = self.devices_doc().await? {
            let stream = devices.get_many(Query::all().build()).await?;
            let mut stream = std::pin::pin!(stream);
            while let Some(entry) = stream.next().await {
                authors.insert(entry?.author());
            }
        }
        let mut ours = HashSet::new();
        let stream = doc.get_many(Query::single_latest_per_key().build()).await?;
        let mut stream = std::pin::pin!(stream);
        while let Some(entry) = stream.next().await {
            let entry = entry?;
            if authors.contains(&entry.author())
                && let Some(key) = entry_key(entry.key())
            {
                ours.insert(key.to_owned());
            }
        }
        Ok(ours)
    }

    /// Whether some of what's in `doc` hasn't arrived yet: keys
    /// [`Node::read_entries`] would read, but whose content isn't in
    /// `entries`, which it read.
    async fn still_arriving(&self, doc: &Doc, entries: &Entries) -> Result<bool> {
        Ok(self
            .keys(doc)
            .await?
            .iter()
            .any(|key| !sync_layer_key(key) && !entries.contains_key(key)))
    }

    /// Every key in `doc`, including ones whose content hasn't arrived.
    async fn keys(&self, doc: &Doc) -> Result<HashSet<String>> {
        let mut keys = HashSet::new();
        let stream = doc.get_many(Query::single_latest_per_key().build()).await?;
        let mut stream = std::pin::pin!(stream);
        while let Some(entry) = stream.next().await {
            if let Some(key) = entry_key(entry?.key()) {
                keys.insert(key.to_owned());
            }
        }
        Ok(keys)
    }

    async fn open(&self, synced: &SyncedProfile) -> Result<Doc> {
        self.doc(synced.namespace()?)
            .await?
            .ok_or_else(|| anyhow!("the document for profile {} is gone", synced.profile))
    }

    /// Starts syncing `doc` with whoever's online of those known to sync
    /// it: those it was synced with before, and those in its `peer/` keys.
    async fn start(&self, doc: &Doc) -> Result<()> {
        let me = self.id();
        let peers = self
            .peers_in(doc)
            .await?
            .into_iter()
            .filter(|p| p.id != me && !p.gone)
            .map(|p| p.addr())
            .collect();
        doc.start_sync(peers).await?;
        Ok(())
    }

    /// The machines in `doc`'s `peer/` keys, as last written.
    async fn peers_in(&self, doc: &Doc) -> Result<Vec<Peer>> {
        let mut peers = Vec::new();
        let query = Query::single_latest_per_key().key_prefix(PEER).build();
        let stream = doc.get_many(query).await?;
        let mut stream = std::pin::pin!(stream);
        while let Some(entry) = stream.next().await {
            let entry = entry?;
            let Some(id) = entry_key(entry.key())
                .and_then(|k| k.strip_prefix(PEER))
                .and_then(|id| id.parse::<PublicKey>().ok())
            else {
                continue;
            };
            // otherwise it's looked up
            let (addr, gone) = match self.blobs.get_bytes(entry.content_hash()).await {
                Ok(value) if *value == *REMOVED => (None, true),
                Ok(value) => (
                    serde_json::from_slice::<EndpointAddr>(&value)
                        .ok()
                        .filter(|a| a.id == id),
                    false,
                ),
                Err(_) => (None, false),
            };
            peers.push(Peer { id, addr, gone });
        }
        Ok(peers)
    }

    /// Whether `doc` has been left for another (see [`moves`]).
    async fn has_moved(&self, doc: &Doc) -> Result<bool> {
        Ok(doc
            .get_one(Query::key_exact(doc_key(MOVED)))
            .await?
            .is_some())
    }

    /// Puts this computer in `doc`'s `peer/` keys, with where it can be
    /// reached, so that others syncing it can find it. It's only written
    /// again when that changes.
    async fn announce(&self, doc: &Doc) -> Result<()> {
        let addr = self.router.endpoint().addr();
        let mut changes = vec![
            (format!("{PEER}{}", addr.id), serde_json::to_vec(&addr)?),
            (
                format!("{}{}", me::WHO, addr.id),
                serde_json::to_vec(&self.me()?)?,
            ),
        ];
        let mut unchanged = Vec::new();
        for (key, value) in &changes {
            unchanged.push(match doc.get_one(Query::key_exact(doc_key(key))).await? {
                Some(entry) => self
                    .blobs
                    .get_bytes(entry.content_hash())
                    .await
                    .is_ok_and(|v| *v == *value),
                None => false,
            });
        }
        let mut unchanged = unchanged.into_iter();
        changes.retain(|_| !unchanged.next().unwrap_or(false));
        self.write(doc, changes).await
    }

    /// Passes on `doc`'s events for [`Node::run`], once.
    async fn watch(&self, watched: Watched, doc: &Doc) -> Result<()> {
        if self.watching.lock().unwrap().contains_key(&watched) {
            return Ok(());
        }
        let mut events = doc.subscribe().await?;
        let tx = self.doc_events.clone();
        let watcher = tokio::spawn(async move {
            while let Some(event) = events.next().await {
                let worth_a_look = matches!(
                    event,
                    Ok(LiveEvent::InsertRemote { .. }
                        | LiveEvent::ContentReady { .. }
                        | LiveEvent::PendingContentReady)
                );
                if worth_a_look && tx.send(watched).is_err() {
                    return;
                }
            }
        });
        let previous = self
            .watching
            .lock()
            .unwrap()
            .insert(watched, watcher.abort_handle());
        // watched twice at once
        if let Some(previous) = previous {
            previous.abort();
        }
        Ok(())
    }

    /// Downloads blob `hash` from whichever machine syncing `doc` has it.
    pub(crate) async fn fetch(&self, doc: &Doc, hash: Hash) -> Result<()> {
        let peers: Vec<PublicKey> = doc
            .get_sync_peers()
            .await?
            .unwrap_or_default()
            .iter()
            .filter_map(|p| PublicKey::from_bytes(p).ok())
            .collect();
        if peers.is_empty() {
            bail!(tr!("sync-no-one-has-it"));
        }
        tokio::time::timeout(FETCH_TIMEOUT, self.downloader.download(hash, peers))
            .await
            .with_context(|| tr!("sync-timed-out"))??;
        Ok(())
    }

    pub(crate) fn blobs(&self) -> &FsStore {
        &self.blobs
    }

    pub(crate) fn author(&self) -> AuthorId {
        self.author
    }

    pub(crate) fn scratch(&self) -> PathBuf {
        self.dir.join("incoming")
    }
}

/// The profiles synced from `dir` (see [`Node::spawn`]), without starting
/// a node.
pub fn synced_profiles(dir: &Path) -> Result<Vec<SyncedProfile>> {
    Ok(read_list(dir)?.profiles)
}

/// Whether the computer whose node keeps `dir` is linked to the user's
/// others (see [`Node::link_devices`]), without starting a node.
pub fn devices_linked(dir: &Path) -> Result<bool> {
    Ok(read_list(dir)?.devices.is_some())
}

fn read_list(dir: &Path) -> Result<SyncedProfiles> {
    let path = profiles_file(dir);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(SyncedProfiles::default()),
        Err(e) => return Err(e).context(path.display().to_string()),
    };
    toml::from_str(&text).with_context(|| path.display().to_string())
}

/// A ticket to `doc`, as text.
async fn ticket(doc: &Doc, mode: ShareMode, addresses: Addresses) -> Result<String> {
    let ticket = doc.share(mode, addresses.options()).await?;
    Ok(iroh_tickets::Ticket::encode_string(&ticket))
}

fn profiles_file(dir: &Path) -> PathBuf {
    dir.join("profiles.toml")
}

/// A key as it's written to a document. iroh-docs takes a new entry to
/// replace its author's older entries whose keys start with its key (that's
/// how it deletes), so no key may start with another, which `mod/url:x` and
/// `mod/url:x.zip`, say, would. Ending every key with a NUL, which no key
/// has otherwise, rules that out.
pub(crate) fn doc_key(key: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(key.len() + 1);
    bytes.extend_from_slice(key.as_bytes());
    bytes.push(0);
    bytes
}

/// The key of a document's entry, or `None` if it isn't one of ours.
pub(crate) fn entry_key(bytes: &[u8]) -> Option<&str> {
    let key = std::str::from_utf8(bytes.strip_suffix(&[0])?).ok()?;
    (!key.contains('\0')).then_some(key)
}

/// Waits until a sync with another machine has finished and what it
/// brought has downloaded, or until `timeout`.
async fn wait_for_sync(events: impl Stream<Item = Result<LiveEvent>>, timeout: Duration) {
    let mut events = std::pin::pin!(events);
    let wait = async {
        let mut synced = false;
        while let Some(event) = events.next().await {
            match event {
                Ok(LiveEvent::SyncFinished(e)) if e.result.is_ok() => synced = true,
                Ok(LiveEvent::PendingContentReady) if synced => return,
                _ => {}
            }
        }
    };
    let _ = tokio::time::timeout(timeout, wait).await;
}

/// This machine's key, which other machines know it by.
fn secret_key(path: &Path) -> Result<SecretKey> {
    match fs::read(path) {
        Ok(bytes) => {
            let bytes: [u8; 32] = bytes
                .try_into()
                .map_err(|_| anyhow!("{} isn't a key", path.display()))?;
            Ok(SecretKey::from_bytes(&bytes))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let key = SecretKey::generate();
            write_private(path, &key.to_bytes())?;
            Ok(key)
        }
        Err(e) => Err(e).context(path.display().to_string()),
    }
}

/// Replaces the key at `path` with a new one, returning the id it gives.
/// It's written beside the old one first, so a failure leaves the old one.
fn new_secret_key(path: &Path) -> Result<PublicKey> {
    let key = SecretKey::generate();
    let staged = path.with_extension("key.new");
    match fs::remove_file(&staged) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            return Err(e).context(staged.display().to_string());
        }
        _ => {}
    }
    write_private(&staged, &key.to_bytes())?;
    fs::rename(&staged, path).with_context(|| path.display().to_string())?;
    Ok(key.public())
}

/// Writes a file only this user can read, where that's up to the file.
fn write_private(path: &Path, contents: &[u8]) -> Result<()> {
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)
            .with_context(|| path.display().to_string())?;
        file.write_all(contents)?;
        Ok(())
    }
    #[cfg(not(unix))]
    {
        fs::write(path, contents).with_context(|| path.display().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_document_key_starts_with_another() {
        let short = doc_key("mod/url:https://example.com/a.zip");
        let long = doc_key("mod/url:https://example.com/a.zip.old");
        assert!(!long.starts_with(&short));
        assert_eq!(
            entry_key(&long),
            Some("mod/url:https://example.com/a.zip.old")
        );
        // keys someone else wrote, without the ending, aren't ours
        assert_eq!(entry_key(b"mod/x"), None);
    }
}
