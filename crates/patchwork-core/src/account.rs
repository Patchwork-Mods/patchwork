//! Accounts: who the user signs in as, for games patchwork starts itself
//! (only Minecraft so far). An extension adds the kinds of account it
//! takes, like a Microsoft account, with
//! [`Registrar::account_kind`](crate::ext::Registrar::account_kind).
//!
//! A kind describes how to sign in as data ([`SignIn`]), so every frontend
//! can walk the user through it, and finishes signing in with an
//! [`Account`]. Core keeps accounts in `<config>/accounts/<extension>.toml`,
//! with their secrets (tokens) in the system keychain when there is one.
//! When a game starts, the kind turns the account into launch placeholders
//! ([`AccountKind::vars`]), refreshing its tokens if they've run out.

use std::collections::BTreeMap;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::Result;
use crate::cancel::Cancel;

/// A kind of account, registered with
/// [`Registrar::account_kind`](crate::ext::Registrar::account_kind) as
/// `<extension>.<name>`. Accounts of every kind an extension has are kept
/// together, as that extension's accounts.
#[async_trait]
pub trait AccountKind: Send + Sync {
    /// What frontends call it, like "Microsoft account".
    fn title(&self) -> &str;

    /// Starts signing in. Frontends show the user what it says to do, then
    /// call [`AccountKind::finish`] with it.
    async fn start(&self) -> Result<SignIn>;

    /// Finishes signing in once the user has done what `started` said,
    /// waiting for them if need be, until `cancel` calls it off. The account's
    /// id has to be the same each time the same person signs in, so signing
    /// in again replaces the account rather than adding another.
    async fn finish(&self, started: &SignIn, cancel: &Cancel) -> Result<Account>;

    /// The launch placeholders `account` fills (a player name and access
    /// token, say). It may refresh tokens that have run out, changing
    /// `account`; core saves it if it changed.
    async fn vars(&self, account: &mut Account) -> Result<BTreeMap<String, String>>;
}

/// How the user signs in, as [`AccountKind::start`] describes it. More
/// ways will be added, so match with a wildcard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[non_exhaustive]
pub enum SignIn {
    /// The user opens `url`, on any device, and types in `code`.
    #[serde(rename_all = "camelCase")]
    DeviceCode {
        url: String,
        code: String,
        /// `url` with the code already filled in, if the service has one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        url_with_code: Option<String>,
        /// When `code` stops working.
        expires: jiff::Timestamp,
        /// Seconds between asking whether the user's done.
        interval: u64,
        /// What the kind needs to finish, which frontends pass back
        /// untouched.
        state: String,
    },
}

/// An account, as its [`AccountKind`] made it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Account {
    /// Unique among the extension's accounts, and the same each time the
    /// same person signs in (a player's UUID, say).
    pub id: String,
    /// The kind's name within its extension (`microsoft`), filled in by
    /// core.
    #[serde(default)]
    pub kind: String,
    /// What it's shown as: a player name, say.
    pub name: String,
    /// What the kind keeps that isn't secret.
    #[serde(default, skip_serializing_if = "toml::Table::is_empty")]
    pub data: toml::Table,
    /// What it keeps that is (tokens), which core puts in the system
    /// keychain when there is one, each on its own.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub secrets: BTreeMap<String, String>,
}

/// A kind of account, for frontends.
#[derive(Debug, Clone, Serialize)]
pub struct AccountKindInfo {
    /// `<extension>.<name>`.
    pub id: String,
    pub title: String,
}

/// An account, for frontends: no secrets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountInfo {
    pub id: String,
    /// `<extension>.<name>`.
    pub kind: String,
    pub name: String,
    /// Whether it's the one games start with.
    pub default: bool,
}
