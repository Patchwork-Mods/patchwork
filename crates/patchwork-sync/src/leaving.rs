//! Saying goodbye as this machine stops syncing a profile, so the others
//! stop listing it rather than showing it as offline from then on.
//!
//! A machine that can change the profile marks its own `peer/` key
//! [`REMOVED`] as it leaves, which reaches every machine syncing it in
//! time, through whoever's online. Followers can't write to the document,
//! so a machine leaving also tells each one it's connected to for the
//! document, straight away, over [`ALPN`]. They note it in
//! [`Seen`](crate::links::Seen), and don't list it again until it's back
//! in the document's swarm. A machine that leaves while no one else is
//! online can only tell those who can change the profile, once they next
//! sync with someone it did reach; with no one, the others go on showing
//! when it was last seen.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use futures_util::future::join_all;
use iroh::endpoint::{Connection, VarInt};
use iroh::protocol::{AcceptError, ProtocolHandler};
use iroh::{Endpoint, EndpointAddr};
use iroh_docs::NamespaceId;
use iroh_docs::api::Doc;
use patchwork_core::sync::{PEER, REMOVED};
use serde::{Deserialize, Serialize};

use crate::links::{Neighbours, Seen};
use crate::{Node, wait_for_sync};

/// The protocol a machine says it's leaving a document over.
pub(crate) const ALPN: &[u8] = b"patchwork/left/0";

/// How long a machine that wasn't syncing the document when it left waits
/// for others to sync with, so it can say goodbye.
const FIND_OTHERS_WITHIN: Duration = Duration::from_secs(3);

/// How long saying goodbye to everyone can take, all told: leaving
/// doesn't wait on machines that don't answer.
const SAY_WITHIN: Duration = Duration::from_secs(5);

/// The most a goodbye or its answer can be.
const MAX_MESSAGE: usize = 1024;

/// That the machine sending it has stopped syncing a document.
#[derive(Debug, Serialize, Deserialize)]
struct Goodbye {
    doc: String,
}

/// Takes goodbyes from other machines.
#[derive(Debug, Clone)]
pub(crate) struct Handler {
    neighbours: Arc<Neighbours>,
    seen: Arc<Seen>,
}

impl Handler {
    pub(crate) fn new(neighbours: Arc<Neighbours>, seen: Arc<Seen>) -> Self {
        Self { neighbours, seen }
    }
}

impl ProtocolHandler for Handler {
    async fn accept(&self, conn: Connection) -> Result<(), AcceptError> {
        // a machine can only say it's left itself
        let from = conn.remote_id();
        let (mut send, mut recv) = conn.accept_bi().await.map_err(AcceptError::from_err)?;
        let bytes = recv
            .read_to_end(MAX_MESSAGE)
            .await
            .map_err(AcceptError::from_err)?;
        let Some(doc) = serde_json::from_slice::<Goodbye>(&bytes)
            .ok()
            .and_then(|g| g.doc.parse::<NamespaceId>().ok())
        else {
            conn.close(VarInt::from_u32(1), b"that isn't a goodbye");
            return Ok(());
        };
        self.neighbours.down(doc, &from);
        self.seen.left(doc, from);
        send.write_all(b"bye")
            .await
            .map_err(AcceptError::from_err)?;
        send.finish()?;
        // for the answer to arrive before the connection goes
        conn.closed().await;
        Ok(())
    }
}

/// Tells the machine at `to` that this one has left `doc`.
async fn say_goodbye(endpoint: Endpoint, to: EndpointAddr, doc: NamespaceId) -> Result<()> {
    let conn = endpoint
        .connect(to, ALPN)
        .await
        .with_context(|| tr!("sync-unreachable"))?;
    let (mut send, mut recv) = conn.open_bi().await?;
    let goodbye = Goodbye {
        doc: doc.to_string(),
    };
    send.write_all(&serde_json::to_vec(&goodbye)?).await?;
    send.finish()?;
    recv.read_to_end(MAX_MESSAGE).await?;
    conn.close(VarInt::from_u32(0), b"bye");
    Ok(())
}

impl Node {
    /// Lets the others syncing `doc` know this machine is leaving it:
    /// marks its `peer/` key gone if it can change the document, and tells
    /// each machine it's connected to for it. It's done as well as it can
    /// be in a few seconds; whatever fails, leaving goes ahead.
    pub(crate) async fn say_goodbyes(&self, doc: &Doc, writable: bool) {
        let attempt = async {
            let me = self.id();
            if writable {
                self.write(doc, vec![(format!("{PEER}{me}"), REMOVED.to_vec())])
                    .await?;
            }
            let id = doc.id();
            if self.neighbours.of(&id).is_empty() {
                // not syncing it right now (`sync_once` leaves each
                // document when it's done), so this finds who's around,
                // and hands them the `peer/` key
                let events = doc.subscribe().await?;
                self.start(doc).await?;
                wait_for_sync(events, FIND_OTHERS_WITHIN).await;
            }
            let listed = self.peers_in(doc).await?;
            let around = self.neighbours.of(&id);
            let to: Vec<EndpointAddr> = listed
                .iter()
                .filter(|p| p.id != me && !p.gone)
                .filter(|p| around.contains(&p.id) || self.tracker.link(&p.id).is_some())
                .map(|p| p.addr())
                .chain(
                    around
                        .iter()
                        .filter(|a| **a != me && !listed.iter().any(|p| p.id == **a))
                        .map(|a| EndpointAddr::new(*a)),
                )
                .collect();
            let endpoint = self.router.endpoint();
            join_all(
                to.into_iter()
                    .map(|to| say_goodbye(endpoint.clone(), to, id)),
            )
            .await;
            anyhow::Ok(())
        };
        let _ = tokio::time::timeout(SAY_WITHIN, attempt).await;
    }
}
