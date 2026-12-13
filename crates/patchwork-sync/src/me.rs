//! Who's at this computer, as the people they sync with see them: the
//! name they go by, if they've given one, and a person id, so that what's
//! sent to them reaches all their computers, and what they send comes from
//! someone. Both are kept in `<data>/sync/me.toml`.
//!
//! The person id is made the first time it's asked for. Linked computers
//! share one: the devices document's `person` entry, which whichever links
//! first puts there, and the others take (see [`Node::sync_person`]).
//!
//! Each computer that can change a profile puts both in its document as
//! `who/<endpoint id>` (a [`Who`]), next to its `peer/` entry, so everyone
//! syncing it knows whose computer it is. Followers can't write there; the
//! name goes with what they send instead.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use iroh_docs::api::Doc;
use iroh_docs::store::Query;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::names::MAX_NAME;
use crate::{Node, doc_key};

/// In a profile's document, whose computer an endpoint is.
pub(crate) const WHO: &str = "who/";

/// In the devices document, the person id the linked computers share.
const PERSON: &str = "person";

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
struct MeFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    person: Option<Uuid>,
}

/// Who's at this computer; see the [module docs](self).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Who {
    /// The name they go by, if they've given one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub person: Uuid,
}

fn me_file(dir: &Path) -> PathBuf {
    dir.join("me.toml")
}

fn read(dir: &Path) -> Result<MeFile> {
    let path = me_file(dir);
    match fs::read_to_string(&path) {
        Ok(text) => toml::from_str(&text).with_context(|| path.display().to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(MeFile::default()),
        Err(e) => Err(e).context(path.display().to_string()),
    }
}

fn write(dir: &Path, me: &MeFile) -> Result<()> {
    fs::create_dir_all(dir).with_context(|| dir.display().to_string())?;
    let path = me_file(dir);
    fs::write(&path, toml::to_string(me)?).with_context(|| path.display().to_string())
}

/// Who's at the computer whose sync data is in `dir` (see
/// [`crate::Node::spawn`]), giving them a person id if they've none yet.
pub fn me(dir: &Path) -> Result<Who> {
    let mut me = read(dir)?;
    let person = match me.person {
        Some(person) => person,
        None => {
            let person = Uuid::new_v4();
            me.person = Some(person);
            write(dir, &me)?;
            person
        }
    };
    Ok(Who {
        name: me.name,
        person,
    })
}

/// Goes by `name` from now on, or by none if it's blank. It reaches the
/// profiles' documents the next time each syncs.
pub fn set_my_name(dir: &Path, name: &str) -> Result<()> {
    let name = name.trim();
    if name.chars().count() > MAX_NAME {
        bail!(tr!("sync-name-too-long", max = MAX_NAME));
    }
    if name.chars().any(char::is_control) {
        bail!(tr!("sync-name-control"));
    }
    let mut me = read(dir)?;
    me.name = (!name.is_empty()).then(|| name.to_owned());
    write(dir, &me)
}

impl Node {
    /// Who's at this computer.
    pub fn me(&self) -> Result<Who> {
        me(&self.dir)
    }

    /// Takes the person id the user's linked computers share from the
    /// devices document `doc`, or puts this one's there if it hasn't one.
    pub(crate) async fn sync_person(&self, doc: &Doc) -> Result<()> {
        let mine = self.me()?.person;
        let theirs = match doc.get_one(Query::key_exact(doc_key(PERSON))).await? {
            Some(entry) => self
                .blobs()
                .get_bytes(entry.content_hash())
                .await
                .ok()
                .and_then(|v| serde_json::from_slice::<Uuid>(&v).ok()),
            None => None,
        };
        match theirs {
            Some(theirs) if theirs != mine => {
                let mut me = read(&self.dir)?;
                me.person = Some(theirs);
                write(&self.dir, &me)
            }
            Some(_) => Ok(()),
            None => {
                self.write(doc, vec![(PERSON.to_owned(), serde_json::to_vec(&mine)?)])
                    .await
            }
        }
    }

    /// Whose computer each endpoint that can change the profile in `doc`
    /// is, as their `who/` entries say, by endpoint id.
    pub(crate) async fn who_in(&self, doc: &Doc) -> Result<Vec<(iroh::PublicKey, Who)>> {
        use futures_util::StreamExt;
        let mut found = Vec::new();
        let query = Query::single_latest_per_key().key_prefix(WHO).build();
        let stream = doc.get_many(query).await?;
        let mut stream = std::pin::pin!(stream);
        while let Some(entry) = stream.next().await {
            let entry = entry?;
            let Some(id) = crate::entry_key(entry.key())
                .and_then(|k| k.strip_prefix(WHO))
                .and_then(|id| id.parse().ok())
            else {
                continue;
            };
            if let Ok(value) = self.blobs().get_bytes(entry.content_hash()).await
                && let Ok(who) = serde_json::from_slice::<Who>(&value)
            {
                found.push((id, who));
            }
        }
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_person_id_is_made_once_and_names_are_set() {
        let dir = tempfile::tempdir().unwrap();
        let first = me(dir.path()).unwrap();
        assert_eq!(first.name, None);
        assert_eq!(me(dir.path()).unwrap().person, first.person);

        set_my_name(dir.path(), "  Alex ").unwrap();
        assert_eq!(me(dir.path()).unwrap().name.as_deref(), Some("Alex"));
        assert_eq!(me(dir.path()).unwrap().person, first.person);
        set_my_name(dir.path(), "").unwrap();
        assert_eq!(me(dir.path()).unwrap().name, None);
        assert!(set_my_name(dir.path(), "a\nb").is_err());
    }
}
