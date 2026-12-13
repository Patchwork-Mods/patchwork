//! Sending settings (see [`patchwork_core::sent`]) to the people a profile
//! is synced with.
//!
//! Sending only adds to this computer's outbox (`<data>/sync/outbox.json`,
//! see [`send`]), which works without a node, from the CLI; whichever node
//! runs next sends what's in it ([`Node::run`] as soon as it's added,
//! through [`Node::send`]). There are three ways to send:
//!
//! - [`To::Everyone`] goes in the profile's document as `sent/<id>`, so
//!   whoever is offline gets it when they next sync. Anyone syncing the
//!   profile, followers too, can read it, which is fine for something
//!   sent to all of them. Its sender clears it after [`KEPT`].
//! - [`To::Person`] goes straight to each of that person's computers (by
//!   their `who/` entries, see [`crate::me`]), over [`ALPN`], and only
//!   they get it. Those offline are tried again every
//!   [`moves::TELL_EVERY`](crate::moves) until they've all got it, or for
//!   [`KEPT`].
//! - [`To::Owners`]: a follower suggesting settings for everyone, to each
//!   computer that can change the profile, the same way. Followers can't
//!   write to the document, so this is the only way they can.
//!
//! What's received goes to [`Patchwork::receive_sent`], once (each has an
//! id, the same everywhere it's sent). A machine takes settings sent
//! straight to it only from a machine that can change the profile, except
//! suggestions, which come from followers, who can't be told from anyone
//! else who has the ticket.
//!
//! Taken or dismissed on one of the person's computers, it's put away on
//! the others: the ids go in the devices document as
//! `sent-done/<profile>/<id>` (see [`Node::sync_sent_done`]).

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use futures_util::StreamExt;
use futures_util::future::BoxFuture;
use iroh::endpoint::{Connection, VarInt};
use iroh::protocol::{AcceptError, ProtocolHandler};
use iroh::{Endpoint, EndpointAddr, PublicKey};
use iroh_docs::api::Doc;
use iroh_docs::store::Query;
use jiff::{SignedDuration, Timestamp};
use patchwork_core::Patchwork;
use patchwork_core::Received;
use patchwork_core::profile::ProfileRef;
use patchwork_core::sent::SentSettings;
use patchwork_core::sync::REMOVED;
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;

use crate::{Node, Outcome, entry_key, me};

/// The protocol settings are sent straight to a machine over.
pub(crate) const ALPN: &[u8] = b"patchwork/sent/0";

/// In a profile's document, settings sent to everyone on it.
pub(crate) const SENT: &str = "sent/";

/// In the devices document, settings the person is done with, as
/// `sent-done/<profile>/<id>`.
const SENT_DONE: &str = "sent-done/";

/// How long settings are kept trying to be sent, and how long a `sent/`
/// entry stays in the document.
const KEPT: SignedDuration = SignedDuration::from_hours(24 * 30);

/// How long getting through to a machine can take, before it's taken to
/// be offline.
const CONNECT_WITHIN: Duration = Duration::from_secs(10);

/// How long sending to a machine can take once through.
const SEND_WITHIN: Duration = Duration::from_secs(30);

/// How long a machine has to take settings in, before the sender gives up
/// and tries again later.
const ANSWER_WITHIN: Duration = Duration::from_secs(20);

/// The most settings sent or an answer can be.
const MAX_MESSAGE: usize = 1 << 20;

/// Who settings are sent to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum To {
    /// Everyone syncing the profile.
    Everyone,
    /// Every computer of one person who can change the profile.
    Person { person: Uuid },
    /// Everyone who can change the profile, as a follower's suggestion
    /// for everyone.
    Owners,
}

/// Settings sent: what's in a `sent/` entry, and what goes to a machine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Message {
    id: Uuid,
    profile: Uuid,
    /// The sender's person id, so their own computers leave it.
    person: Uuid,
    #[serde(default)]
    suggestion: bool,
    at: Timestamp,
    /// The settings, as a code, which says its own format.
    code: String,
}

/// One being sent, in the outbox.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Outgoing {
    message: Message,
    to: To,
    /// The machines it's still to go to, by endpoint id, once they've been
    /// worked out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    left: Option<Vec<String>>,
}

/// A `sent/` entry this computer wrote, to clear once it's [`KEPT`] long.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Posted {
    profile: Uuid,
    id: Uuid,
    at: Timestamp,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Outbox {
    #[serde(default)]
    sending: Vec<Outgoing>,
    #[serde(default)]
    posted: Vec<Posted>,
}

/// What a machine sent settings says. Either way, it needn't be sent them
/// again; one that can't take them in yet doesn't answer.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "answer", rename_all = "kebab-case")]
enum Answer {
    Received,
    Refused { reason: Refusal },
}

/// Why a machine didn't take settings, as a code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Refusal {
    /// The profile isn't synced there.
    NotSynced,
    /// Whoever sent them can't change the profile.
    NotAPeer,
    /// A suggestion, but that machine only follows the profile too.
    Follower,
    /// They couldn't be read (a newer format, say).
    Unreadable,
    /// One this build doesn't know.
    #[serde(other)]
    Other,
}

/// Settings from another machine, waiting for [`Node::run`] or
/// [`Node::sync_once`] to take them in.
pub(crate) struct Incoming {
    from: PublicKey,
    message: Message,
    answer: oneshot::Sender<Answer>,
}

/// What came of sending to one machine.
pub(crate) struct Delivered {
    id: Uuid,
    peer: PublicKey,
    /// Whether it needn't be sent again.
    done: bool,
}

/// Someone who can change a profile, to send settings to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Person {
    pub person: Uuid,
    /// The name they go by, if they've given one.
    pub name: Option<String>,
    /// Their computers syncing the profile, by endpoint id.
    pub machines: Vec<String>,
}

fn outbox_file(dir: &Path) -> PathBuf {
    dir.join("outbox.json")
}

fn read_outbox(dir: &Path) -> Result<Outbox> {
    let path = outbox_file(dir);
    match fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes).with_context(|| path.display().to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Outbox::default()),
        Err(e) => Err(e).context(path.display().to_string()),
    }
}

fn write_outbox(dir: &Path, outbox: &Outbox) -> Result<()> {
    fs::create_dir_all(dir).with_context(|| dir.display().to_string())?;
    let path = outbox_file(dir);
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(outbox)?)
        .with_context(|| tmp.display().to_string())?;
    fs::rename(&tmp, &path).with_context(|| path.display().to_string())
}

/// Sends `sent`, from `profile`, to `to`, from the computer whose sync data
/// is in `dir` (see [`crate::Node::spawn`]): it's added to the outbox, for
/// the next node that runs to send. Their `from` is who's at this computer
/// (see [`crate::me`]). Returns its id.
pub fn send(dir: &Path, profile: &ProfileRef, to: To, mut sent: SentSettings) -> Result<Uuid> {
    if sent.count() == 0 {
        bail!(tr!("send-nothing"));
    }
    let Some(synced) = crate::synced_profiles(dir)?
        .into_iter()
        .find(|s| s.profile == profile.uuid)
    else {
        bail!(tr!("sync-not-synced"));
    };
    match (&to, synced.writable) {
        (To::Owners, true) => bail!(tr!("send-suggest-writable")),
        (To::Everyone | To::Person { .. }, false) => bail!(tr!("send-follower")),
        _ => {}
    }
    let me = me::me(dir)?;
    sent.from = me.name;
    let message = Message {
        id: Uuid::new_v4(),
        profile: profile.uuid,
        person: me.person,
        suggestion: to == To::Owners,
        at: Timestamp::now(),
        code: sent.encode(),
    };
    let id = message.id;
    let mut outbox = read_outbox(dir)?;
    outbox.sending.push(Outgoing {
        message,
        to,
        left: None,
    });
    write_outbox(dir, &outbox)?;
    Ok(id)
}

/// How many of what's been sent from `profile` are still waiting for
/// someone to be online to get them.
pub fn waiting(dir: &Path, profile: &ProfileRef) -> Result<usize> {
    Ok(read_outbox(dir)?
        .sending
        .iter()
        .filter(|o| o.message.profile == profile.uuid)
        .count())
}

/// Takes settings sent from other machines.
#[derive(Debug, Clone)]
pub(crate) struct Handler {
    incoming: mpsc::UnboundedSender<Incoming>,
}

impl Handler {
    pub(crate) fn new(incoming: mpsc::UnboundedSender<Incoming>) -> Self {
        Self { incoming }
    }
}

impl ProtocolHandler for Handler {
    async fn accept(&self, conn: Connection) -> Result<(), AcceptError> {
        let from = conn.remote_id();
        let (mut send, mut recv) = conn.accept_bi().await.map_err(AcceptError::from_err)?;
        let bytes = recv
            .read_to_end(MAX_MESSAGE)
            .await
            .map_err(AcceptError::from_err)?;
        let Ok(message) = serde_json::from_slice::<Message>(&bytes) else {
            conn.close(VarInt::from_u32(1), b"those aren't settings");
            return Ok(());
        };
        let (answer, answered) = oneshot::channel();
        if self
            .incoming
            .send(Incoming {
                from,
                message,
                answer,
            })
            .is_err()
        {
            conn.close(VarInt::from_u32(2), b"shutting down");
            return Ok(());
        }
        // not answered means try again later
        let Ok(Ok(answer)) = tokio::time::timeout(ANSWER_WITHIN, answered).await else {
            conn.close(VarInt::from_u32(2), b"not now");
            return Ok(());
        };
        let answer = serde_json::to_vec(&answer).map_err(AcceptError::from_err)?;
        send.write_all(&answer)
            .await
            .map_err(AcceptError::from_err)?;
        send.finish()?;
        // for the answer to arrive before the connection goes
        conn.closed().await;
        Ok(())
    }
}

/// Sends `message` to the machine at `to`.
async fn deliver(endpoint: Endpoint, to: EndpointAddr, message: Vec<u8>) -> Result<Answer> {
    let conn = tokio::time::timeout(CONNECT_WITHIN, endpoint.connect(to, ALPN))
        .await
        .with_context(|| tr!("sync-unreachable"))??;
    let attempt = async {
        let (mut send, mut recv) = conn.open_bi().await?;
        send.write_all(&message).await?;
        send.finish()?;
        let answer = recv.read_to_end(MAX_MESSAGE).await?;
        conn.close(VarInt::from_u32(0), b"thanks");
        anyhow::Ok(serde_json::from_slice(&answer)?)
    };
    tokio::time::timeout(SEND_WITHIN, attempt)
        .await
        .with_context(|| tr!("sync-timed-out"))?
}

/// The settings in `message`, as received.
fn received(message: &Message) -> Option<Received> {
    Some(Received {
        id: message.id,
        suggestion: message.suggestion,
        at: message.at,
        sent: SentSettings::decode(&message.code).ok()?,
    })
}

fn expired(at: Timestamp) -> bool {
    at < Timestamp::now() - KEPT
}

impl Node {
    /// Sends `sent` from `profile` to `to` (see [`send`]), straight away if
    /// it can.
    pub fn send(&self, profile: &ProfileRef, to: To, sent: SentSettings) -> Result<Uuid> {
        let id = send(&self.dir, profile, to, sent)?;
        self.outbox_changed.notify_one();
        Ok(id)
    }

    /// The people who can change `profile`, other than whoever's here, to
    /// send settings to, by their `who/` entries.
    pub async fn people(&self, profile: &ProfileRef) -> Result<Vec<Person>> {
        let Some(synced) = self.synced_profile(profile)? else {
            bail!(tr!("sync-not-synced"));
        };
        let me = self.me()?;
        let doc = self.open(&synced).await?;
        let here: HashSet<PublicKey> = self
            .peers_in(&doc)
            .await?
            .into_iter()
            .filter(|p| !p.gone)
            .map(|p| p.id)
            .collect();
        let mut people: Vec<Person> = Vec::new();
        for (id, who) in self.who_in(&doc).await? {
            if who.person == me.person || id == self.id() || !here.contains(&id) {
                continue;
            }
            match people.iter_mut().find(|p| p.person == who.person) {
                Some(p) => {
                    p.machines.push(id.to_string());
                    p.name = p.name.take().or(who.name);
                }
                None => people.push(Person {
                    person: who.person,
                    name: who.name,
                    machines: vec![id.to_string()],
                }),
            }
        }
        people.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(people)
    }

    /// Works through the outbox: what's for everyone goes in the profiles'
    /// documents, entries posted long enough ago are cleared, and what's
    /// for someone in particular is sent to each of their machines not
    /// being sent to already, returning those sends to wait on.
    pub(crate) async fn deliveries(&self) -> Result<Vec<BoxFuture<'static, Delivered>>> {
        let mut outbox = read_outbox(&self.dir)?;
        let before = serde_json::to_vec(&outbox)?;
        let me = self.me()?;
        let mut sends = Vec::new();
        outbox.sending.retain(|o| !expired(o.message.at));
        let mut keep = Vec::new();
        for mut out in std::mem::take(&mut outbox.sending) {
            let profile = ProfileRef {
                uuid: out.message.profile,
            };
            let synced = match self.synced_profile(&profile)? {
                Some(s) if !s.moved => s,
                // not synced any more: nowhere to send it
                None => continue,
                Some(_) => {
                    keep.push(out);
                    continue;
                }
            };
            let doc = self.open(&synced).await?;
            if out.to == To::Everyone {
                if synced.writable {
                    let key = format!("{SENT}{}", out.message.id);
                    self.write(&doc, vec![(key, serde_json::to_vec(&out.message)?)])
                        .await?;
                    outbox.posted.push(Posted {
                        profile: out.message.profile,
                        id: out.message.id,
                        at: out.message.at,
                    });
                }
                continue;
            }
            let peers = self.peers_in(&doc).await?;
            if out.left.is_none() {
                let who = self.who_in(&doc).await?;
                let machines: Vec<String> = peers
                    .iter()
                    .filter(|p| !p.gone && p.id != self.id())
                    .filter(|p| {
                        let person = who
                            .iter()
                            .find(|(id, _)| *id == p.id)
                            .map(|(_, w)| w.person);
                        match &out.to {
                            To::Person { person: to } => person == Some(*to),
                            // not to the sender's own computers
                            _ => person != Some(me.person),
                        }
                    })
                    .map(|p| p.id.to_string())
                    .collect();
                // no one yet: worked out again next time
                if !machines.is_empty() {
                    out.left = Some(machines);
                }
            }
            let message = serde_json::to_vec(&out.message)?;
            for id in out.left.iter().flatten() {
                let Ok(peer) = id.parse::<PublicKey>() else {
                    continue;
                };
                if !self
                    .delivering
                    .lock()
                    .unwrap()
                    .insert((out.message.id, peer))
                {
                    continue;
                }
                let to = peers
                    .iter()
                    .find(|p| p.id == peer)
                    .map(|p| p.addr())
                    .unwrap_or_else(|| EndpointAddr::new(peer));
                let endpoint = self.router.endpoint().clone();
                let (message, id) = (message.clone(), out.message.id);
                sends.push(Box::pin(async move {
                    let done = deliver(endpoint, to, message).await.is_ok();
                    Delivered { id, peer, done }
                }) as BoxFuture<'static, Delivered>);
            }
            keep.push(out);
        }
        outbox.sending = keep;
        let mut posted = Vec::new();
        for p in std::mem::take(&mut outbox.posted) {
            if !expired(p.at) {
                posted.push(p);
                continue;
            }
            let profile = ProfileRef { uuid: p.profile };
            if let Some(synced) = self.synced_profile(&profile)?
                && synced.writable
                && !synced.moved
            {
                let doc = self.open(&synced).await?;
                self.write(&doc, vec![(format!("{SENT}{}", p.id), REMOVED.to_vec())])
                    .await?;
            }
        }
        outbox.posted = posted;
        if serde_json::to_vec(&outbox)? != before {
            write_outbox(&self.dir, &outbox)?;
        }
        Ok(sends)
    }

    /// Notes what came of a send from [`Node::deliveries`].
    pub(crate) fn delivered(&self, delivered: Delivered) -> Result<()> {
        self.delivering
            .lock()
            .unwrap()
            .remove(&(delivered.id, delivered.peer));
        if !delivered.done {
            return Ok(());
        }
        let mut outbox = read_outbox(&self.dir)?;
        let peer = delivered.peer.to_string();
        for out in outbox
            .sending
            .iter_mut()
            .filter(|o| o.message.id == delivered.id)
        {
            if let Some(left) = &mut out.left {
                left.retain(|id| *id != peer);
            }
        }
        outbox
            .sending
            .retain(|o| o.left.as_ref().is_none_or(|l| !l.is_empty()));
        write_outbox(&self.dir, &outbox)
    }

    /// Sends what's in the outbox now, and waits for it.
    pub(crate) async fn deliver_now(&self) -> Result<()> {
        for one in futures_util::future::join_all(self.deliveries().await?).await {
            self.delivered(one)?;
        }
        Ok(())
    }

    /// Takes in settings sent from another machine, answering it.
    pub(crate) async fn take_incoming_sent(
        &self,
        pw: &Patchwork,
        incoming: Incoming,
    ) -> Option<Result<Outcome>> {
        let Incoming {
            from,
            message,
            answer,
        } = incoming;
        let profile = ProfileRef {
            uuid: message.profile,
        };
        match self.take_message(pw, from, &message).await {
            Ok((reply, new)) => {
                let _ = answer.send(reply);
                new.then(|| {
                    Ok(Outcome {
                        received_sent: 1,
                        ..Outcome::nothing(profile)
                    })
                })
            }
            Err(e) => Some(Err(e)),
        }
    }

    async fn take_message(
        &self,
        pw: &Patchwork,
        from: PublicKey,
        message: &Message,
    ) -> Result<(Answer, bool)> {
        let refuse = |reason| Ok((Answer::Refused { reason }, false));
        let profile = ProfileRef {
            uuid: message.profile,
        };
        let Some(synced) = self.synced_profile(&profile)? else {
            return refuse(Refusal::NotSynced);
        };
        if pw.load_profile(&profile).is_err() {
            return refuse(Refusal::NotSynced);
        }
        if message.suggestion {
            if !synced.writable {
                return refuse(Refusal::Follower);
            }
        } else {
            let doc = self.open(&synced).await?;
            let peers = self.peers_in(&doc).await?;
            if !peers.iter().any(|p| p.id == from && !p.gone) {
                return refuse(Refusal::NotAPeer);
            }
        }
        let Some(received) = received(message) else {
            return refuse(Refusal::Unreadable);
        };
        let new = pw.receive_sent(&profile, received)?;
        Ok((Answer::Received, new))
    }

    /// Takes in what's come from other machines since this was last
    /// asked.
    pub(crate) async fn take_all_incoming_sent(&self, pw: &Patchwork) -> Vec<Outcome> {
        let Some(mut rx) = self.sent_rx.lock().unwrap().take() else {
            return Vec::new();
        };
        let mut incoming = Vec::new();
        while let Ok(one) = rx.try_recv() {
            incoming.push(one);
        }
        *self.sent_rx.lock().unwrap() = Some(rx);
        let mut outcomes = Vec::new();
        for one in incoming {
            let profile = ProfileRef {
                uuid: one.message.profile,
            };
            match self.take_incoming_sent(pw, one).await {
                Some(Ok(outcome)) => outcomes.push(outcome),
                Some(Err(e)) => outcomes.push(Outcome {
                    warnings: vec![format!("{e:#}")],
                    ..Outcome::nothing(profile)
                }),
                None => {}
            }
        }
        outcomes
    }

    /// Takes the settings sent to everyone in `doc`, the document of
    /// `profile`, that this person didn't send and hasn't had yet.
    /// Returns how many there were.
    pub(crate) async fn receive_posted(
        &self,
        pw: &Patchwork,
        doc: &Doc,
        profile: &ProfileRef,
    ) -> Result<usize> {
        let me = self.me()?;
        let query = Query::single_latest_per_key().key_prefix(SENT).build();
        let stream = doc.get_many(query).await?;
        let mut stream = std::pin::pin!(stream);
        let mut new = 0;
        while let Some(entry) = stream.next().await {
            let entry = entry?;
            if entry_key(entry.key()).is_none() {
                continue;
            }
            let Ok(value) = self.blobs().get_bytes(entry.content_hash()).await else {
                continue;
            };
            let Ok(message) = serde_json::from_slice::<Message>(&value) else {
                continue;
            };
            if message.person == me.person
                || message.profile != profile.uuid
                || message.suggestion
                || expired(message.at)
            {
                continue;
            }
            if let Some(received) = received(&message)
                && pw.receive_sent(profile, received)?
            {
                new += 1;
            }
        }
        Ok(new)
    }

    /// Puts away here the settings the person's done with on their other
    /// computers, and tells those what they're done with here, through the
    /// devices document `doc`.
    pub(crate) async fn sync_sent_done(&self, pw: &Patchwork, doc: &Doc) -> Result<()> {
        let keys = self.keys(doc).await?;
        let mut known = HashSet::new();
        for key in &keys {
            let Some((profile, id)) = key
                .strip_prefix(SENT_DONE)
                .and_then(|rest| rest.split_once('/'))
            else {
                continue;
            };
            if let (Ok(profile), Ok(id)) = (profile.parse::<Uuid>(), id.parse::<Uuid>()) {
                known.insert((profile, id));
            }
        }
        let mut changes = Vec::new();
        for synced in self.synced()? {
            let profile = synced.reference();
            if pw.load_profile(&profile).is_err() {
                continue;
            }
            let done: HashSet<Uuid> = pw.done_sent(&profile)?.into_iter().collect();
            for id in &done {
                if !known.contains(&(synced.profile, *id)) {
                    changes.push((
                        format!("{SENT_DONE}{}/{id}", synced.profile),
                        b"{}".to_vec(),
                    ));
                }
            }
            for (_, id) in known.iter().filter(|(p, _)| *p == synced.profile) {
                if !done.contains(id) {
                    pw.sent_done(&profile, *id)?;
                }
            }
        }
        self.write(doc, changes).await?;
        let mut seen = self.sent_done_seen.lock().unwrap();
        seen.clear();
        seen.extend(known);
        Ok(())
    }

    /// Whether any settings were done with here since the devices document
    /// was last told.
    pub(crate) fn sent_done_changed(&self, pw: &Patchwork) -> bool {
        let Ok(synced) = self.synced() else {
            return false;
        };
        let seen = self.sent_done_seen.lock().unwrap();
        synced.iter().any(|s| {
            pw.done_sent(&s.reference())
                .is_ok_and(|done| done.iter().any(|id| !seen.contains(&(s.profile, *id))))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_outbox_keeps_who_its_for() {
        let dir = tempfile::tempdir().unwrap();
        let profile = ProfileRef {
            uuid: Uuid::new_v4(),
        };
        let mut sent = SentSettings::new("ror2");
        assert!(send(dir.path(), &profile, To::Everyone, sent.clone()).is_err());
        sent.add(patchwork_core::sent::SentFile {
            path: "a.cfg".parse().unwrap(),
            from: None,
            version: None,
            settings: patchwork_core::config::Edits::from([(
                "g".into(),
                [("s".to_owned(), patchwork_core::options::Value::Int(1))].into(),
            )]),
        });
        // not synced
        assert!(send(dir.path(), &profile, To::Everyone, sent.clone()).is_err());
        let followed = ProfileRef {
            uuid: Uuid::new_v4(),
        };
        fs::write(
            dir.path().join("profiles.toml"),
            format!(
                "[[profile]]\nprofile = \"{}\"\ndoc = \"a\"\nwritable = true\n\n\
                 [[profile]]\nprofile = \"{}\"\ndoc = \"b\"\nwritable = false\n",
                profile.uuid, followed.uuid
            ),
        )
        .unwrap();
        // a follower only suggests, and only a follower does
        assert!(send(dir.path(), &followed, To::Everyone, sent.clone()).is_err());
        assert!(send(dir.path(), &profile, To::Owners, sent.clone()).is_err());

        me::set_my_name(dir.path(), "Alex").unwrap();
        let person = Uuid::new_v4();
        send(dir.path(), &profile, To::Person { person }, sent.clone()).unwrap();
        send(dir.path(), &followed, To::Owners, sent).unwrap();
        let outbox = read_outbox(dir.path()).unwrap();
        assert_eq!(outbox.sending[0].to, To::Person { person });
        assert!(!outbox.sending[0].message.suggestion);
        assert!(outbox.sending[1].message.suggestion);
        let sent = SentSettings::decode(&outbox.sending[0].message.code).unwrap();
        assert_eq!(sent.from.as_deref(), Some("Alex"));
        assert_eq!(waiting(dir.path(), &profile).unwrap(), 1);
        assert_eq!(waiting(dir.path(), &followed).unwrap(), 1);
    }

    #[test]
    fn refusals_are_sent_as_codes() {
        let answer = serde_json::to_value(Answer::Refused {
            reason: Refusal::NotAPeer,
        })
        .unwrap();
        assert_eq!(
            answer,
            serde_json::json!({ "answer": "refused", "reason": "not-a-peer" })
        );
        let unknown: Answer =
            serde_json::from_str(r#"{ "answer": "refused", "reason": "something new" }"#).unwrap();
        assert!(matches!(
            unknown,
            Answer::Refused {
                reason: Refusal::Other
            }
        ));
    }
}
