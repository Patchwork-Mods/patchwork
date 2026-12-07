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
    fn title(&self) -> String;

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

    /// Another of the extension's kinds (by its name, like `microsoft`)
    /// that the user has to have an account of before they can add one of
    /// this kind, if there is one. Offline accounts need an account that
    /// owns the game, say.
    fn needs(&self) -> Option<&str> {
        None
    }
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
    /// The user types in a name, which frontends put in `name` before
    /// passing this to [`AccountKind::finish`]. Nothing is waited for, so
    /// a name `finish` turns down can be fixed and tried again.
    #[serde(rename_all = "camelCase")]
    Name {
        /// What to ask for, like "Player name".
        label: String,
        /// Says what names it takes, if it's picky.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hint: Option<String>,
        /// The longest name it takes, in characters.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_len: Option<u32>,
        /// The name, filled in by the frontend.
        #[serde(default)]
        name: String,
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

/// An extension's accounts, for frontends: what they're for, how to sign
/// in, and who's signed in. See
/// [`Patchwork::account_groups`](crate::Patchwork::account_groups).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountGroup {
    /// The extension's id.
    pub ext: String,
    /// The names of the games started signed in with them, in the
    /// registry's order. Can be empty, if none of them is on.
    pub games: Vec<String>,
    /// Its kinds of account, in id order.
    pub kinds: Vec<AccountKindInfo>,
    /// Its accounts, in the order they were added.
    pub accounts: Vec<AccountInfo>,
}

/// A kind of account, for frontends.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountKindInfo {
    /// `<extension>.<name>`.
    pub id: String,
    pub title: String,
    /// Why the user can't add an account of this kind yet, if they can't
    /// (see [`AccountKind::needs`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocked: Option<String>,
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
