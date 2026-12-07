//! Signing in, and the accounts extensions keep; see [`crate::account`].
//!
//! Each extension's accounts are in `<config>/accounts/<extension>.toml`.
//! Their secrets are in the system keychain, one entry each, named
//! `accounts.<extension>.<account>.<secret>`, unless there's no keychain to
//! be had, when they stay in the file (which only the user can read).

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::Patchwork;
use crate::account::{Account, AccountGroup, AccountInfo, AccountKind, AccountKindInfo, SignIn};
use crate::cancel::Cancel;
use crate::ext::{Hook, hook_id};
use crate::settings::{keychain_delete, keychain_get, keychain_set, write_private};
use crate::{Error, Result, fsutil, tr};

/// `<config>/accounts/<extension>.toml`.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AccountsFile {
    /// The id of the account games start with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    default: Option<String>,
    /// The secrets kept in the keychain, by entry name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    keychain: Vec<String>,
    #[serde(default, rename = "account", skip_serializing_if = "Vec::is_empty")]
    accounts: Vec<Account>,
}

impl AccountsFile {
    fn info(&self, ext: &str, account: &Account) -> AccountInfo {
        AccountInfo {
            id: account.id.clone(),
            kind: hook_id(ext, &account.kind),
            name: account.name.clone(),
            default: self.default.as_deref() == Some(account.id.as_str()),
        }
    }

    fn find(&self, ext: &str, id: &str) -> Result<usize> {
        self.accounts
            .iter()
            .position(|a| a.id == id)
            .ok_or_else(|| {
                Error::invalid(tr!(
                    "account-not-found",
                    ext = ext.to_string(),
                    id = id.to_string()
                ))
            })
    }
}

fn keychain_name(ext: &str, account: &str, secret: &str) -> String {
    format!("accounts.{ext}.{account}.{secret}")
}

/// Whether `name` can be part of a keychain entry's name.
fn plain_name(name: &str) -> bool {
    !name.is_empty() && !name.contains(['.', '/', '\\']) && !name.chars().any(char::is_whitespace)
}

impl Patchwork {
    /// Every kind of account this build has, in id order.
    pub fn account_kinds(&self) -> Vec<AccountKindInfo> {
        self.account_kinds
            .iter()
            .map(|(id, hook)| self.kind_info(id, hook))
            .collect()
    }

    pub(super) fn kind_info(&self, id: &str, hook: &Hook<dyn AccountKind>) -> AccountKindInfo {
        AccountKindInfo {
            id: id.to_owned(),
            title: hook.hook.title().to_owned(),
            // an unreadable file shows up when signing in
            blocked: self.kind_blocked(hook).ok().flatten(),
        }
    }

    /// Why an account of kind `hook` can't be added yet, if it can't: the
    /// extension has no account of the kind it needs.
    fn kind_blocked(&self, hook: &Hook<dyn AccountKind>) -> Result<Option<String>> {
        let Some(needed) = hook.hook.needs() else {
            return Ok(None);
        };
        let file: AccountsFile =
            fsutil::read_toml(&self.accounts_path(hook.ext))?.unwrap_or_default();
        if file.accounts.iter().any(|a| a.kind == needed) {
            return Ok(None);
        }
        let title = self
            .account_kinds
            .get(&hook_id(hook.ext, needed))
            .map_or_else(|| needed.to_owned(), |h| h.hook.title());
        Ok(Some(tr!("sign-in-with", kind = title)))
    }

    /// Every extension with kinds of account, with its accounts and the
    /// games they're for, in extension id order. What frontends list
    /// under accounts, so nothing in them is about any one extension.
    pub fn account_groups(&self) -> Result<Vec<AccountGroup>> {
        let mut groups: BTreeMap<&str, AccountGroup> = BTreeMap::new();
        for (id, hook) in &self.account_kinds {
            groups
                .entry(hook.ext)
                .or_insert_with(|| AccountGroup {
                    ext: hook.ext.to_owned(),
                    games: Vec::new(),
                    kinds: Vec::new(),
                    accounts: Vec::new(),
                })
                .kinds
                .push(self.kind_info(id, hook));
        }
        let registry = self.registry();
        for entry in registry.games().filter(|e| !e.value.hidden) {
            if let Some(group) = self
                .sign_in_ext(&entry.value)
                .and_then(|ext| groups.get_mut(ext))
            {
                group.games.push(entry.value.name.clone());
            }
        }
        for group in groups.values_mut() {
            group.accounts = self.accounts(&group.ext)?;
        }
        Ok(groups.into_values().collect())
    }

    fn account_kind(&self, id: &str) -> Result<&Hook<dyn AccountKind>> {
        self.account_kinds
            .get(id)
            .ok_or_else(|| Error::invalid(tr!("account-unknown-kind", id = id.to_string())))
    }

    /// Extension `ext`, if it has kinds of account.
    fn account_ext<'a>(&self, ext: &'a str) -> Result<&'a str> {
        if self.account_kinds.values().any(|h| h.ext == ext) {
            Ok(ext)
        } else {
            Err(Error::invalid(tr!("account-no-ext", ext = ext.to_string())))
        }
    }

    fn accounts_path(&self, ext: &str) -> PathBuf {
        self.paths.accounts().join(format!("{ext}.toml"))
    }

    /// Reads `ext`'s accounts, with their secrets.
    fn load_accounts(&self, ext: &str) -> Result<AccountsFile> {
        let mut file: AccountsFile =
            fsutil::read_toml(&self.accounts_path(ext))?.unwrap_or_default();
        for account in &mut file.accounts {
            let prefix = keychain_name(ext, &account.id, "");
            for name in &file.keychain {
                if let Some(secret) = name.strip_prefix(&prefix) {
                    let value = keychain_get(name).map_err(|e| {
                        Error::invalid(tr!(
                            "account-keychain",
                            secret = secret.to_string(),
                            account = account.name.as_str(),
                            error = e.to_string()
                        ))
                    })?;
                    account.secrets.insert(secret.to_owned(), value);
                }
            }
        }
        Ok(file)
    }

    /// Saves `ext`'s accounts, putting their secrets in the keychain if
    /// there is one, and taking out of it the ones that have gone.
    fn save_accounts(&self, ext: &str, mut file: AccountsFile) -> Result<()> {
        let path = self.accounts_path(ext);
        let old: AccountsFile = fsutil::read_toml(&path)?.unwrap_or_default();
        let mut keychain = Vec::new();
        if self.paths.keychain {
            for account in &mut file.accounts {
                account.secrets.retain(|secret, value| {
                    let name = keychain_name(ext, &account.id, secret);
                    // with no keychain to be had, secrets stay in the file
                    let kept = keychain_set(&name, value).is_ok();
                    if kept {
                        keychain.push(name);
                    }
                    !kept
                });
            }
        }
        for name in &old.keychain {
            if !keychain.contains(name) {
                keychain_delete(name)?;
            }
        }
        file.keychain = keychain;
        if file.accounts.is_empty() && file.default.is_none() {
            return match std::fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    Err(Error::Io { path, source: e })
                }
                _ => Ok(()),
            };
        }
        write_private(&path, &file)
    }

    /// Extension `ext`'s accounts, in the order they were added.
    pub fn accounts(&self, ext: &str) -> Result<Vec<AccountInfo>> {
        let ext = self.account_ext(ext)?;
        let file: AccountsFile = fsutil::read_toml(&self.accounts_path(ext))?.unwrap_or_default();
        Ok(file.accounts.iter().map(|a| file.info(ext, a)).collect())
    }

    /// Starts signing in with kind `kind` (`<extension>.<name>`). Show the
    /// user what it says to do, then call [`Patchwork::finish_sign_in`].
    /// Fails if the kind needs an account of another kind first.
    pub async fn start_sign_in(&self, kind: &str) -> Result<SignIn> {
        let hook = self.account_kind(kind)?;
        if let Some(why) = self.kind_blocked(hook)? {
            return Err(Error::invalid(why));
        }
        hook.hook.start().await
    }

    /// Finishes signing in, once the user has done what `started` said, and
    /// saves the account. Signing in as someone who already has an account
    /// replaces it. A new account becomes the default; signing in again to
    /// one already there leaves the default alone.
    pub async fn finish_sign_in(
        &self,
        kind: &str,
        started: &SignIn,
        cancel: &Cancel,
    ) -> Result<AccountInfo> {
        let hook = self.account_kind(kind)?;
        if let Some(why) = self.kind_blocked(hook)? {
            return Err(Error::invalid(why));
        }
        let mut account = cancel.guard(hook.hook.finish(started, cancel)).await?;
        let bad = |what: &str, name: &str| Error::Extension {
            id: hook.ext.to_owned(),
            message: tr!("account-bad-name", what = what, name = name),
        };
        if !plain_name(&account.id) {
            return Err(bad("an account id", &account.id));
        }
        if let Some(secret) = account.secrets.keys().find(|s| !plain_name(s)) {
            return Err(bad("a secret called", secret));
        }
        account.kind = hook.name.to_owned();
        let _held = self.accounts_lock.lock().unwrap();
        let mut file = self.load_accounts(hook.ext)?;
        let new = match file.accounts.iter_mut().find(|a| a.id == account.id) {
            Some(old) => {
                *old = account.clone();
                false
            }
            None => {
                file.accounts.push(account.clone());
                true
            }
        };
        if new || file.default.is_none() {
            file.default = Some(account.id.clone());
        }
        let info = file.info(hook.ext, &account);
        self.save_accounts(hook.ext, file)?;
        Ok(info)
    }

    /// Forgets one of `ext`'s accounts, and its secrets. If it was the
    /// default, the first one left takes its place.
    pub fn remove_account(&self, ext: &str, id: &str) -> Result<()> {
        let ext = self.account_ext(ext)?;
        let _held = self.accounts_lock.lock().unwrap();
        let mut file = self.load_accounts(ext)?;
        let i = file.find(ext, id)?;
        file.accounts.remove(i);
        if file.default.as_deref() == Some(id) {
            file.default = file.accounts.first().map(|a| a.id.clone());
        }
        self.save_accounts(ext, file)
    }

    /// Makes one of `ext`'s accounts the one games start with.
    pub fn set_default_account(&self, ext: &str, id: &str) -> Result<()> {
        let ext = self.account_ext(ext)?;
        let _held = self.accounts_lock.lock().unwrap();
        let mut file = self.load_accounts(ext)?;
        file.find(ext, id)?;
        file.default = Some(id.to_owned());
        self.save_accounts(ext, file)
    }

    /// The launch placeholders for one of `ext`'s accounts, or its default
    /// one, refreshing its tokens if they've run out. Fails if it has none.
    pub async fn account_vars(
        &self,
        ext: &str,
        id: Option<&str>,
    ) -> Result<BTreeMap<String, String>> {
        let ext = self.account_ext(ext)?;
        // one refresh at a time, so a token that's replaced as it's used
        // isn't used twice
        let _refreshing = self.account_refresh.lock().await;
        let file = {
            let _held = self.accounts_lock.lock().unwrap();
            self.load_accounts(ext)?
        };
        let id = match id.or(file.default.as_deref()) {
            Some(id) => id.to_owned(),
            None => {
                return Err(Error::invalid(tr!("account-none", ext = ext.to_string())));
            }
        };
        let before = file.accounts[file.find(ext, &id)?].clone();
        let kind = self.account_kind(&hook_id(ext, &before.kind))?;
        let mut account = before.clone();
        let vars = kind.hook.vars(&mut account).await?;
        if account != before {
            account.id = before.id;
            account.kind = before.kind;
            let _held = self.accounts_lock.lock().unwrap();
            let mut file = self.load_accounts(ext)?;
            // it may have been removed meanwhile
            if let Ok(i) = file.find(ext, &account.id) {
                file.accounts[i] = account;
                self.save_accounts(ext, file)?;
            }
        }
        Ok(vars)
    }
}

#[cfg(test)]
mod tests;
