//! `patchwork account`: who you sign in as, for games patchwork starts
//! itself (Minecraft).

use std::collections::BTreeSet;
use std::io::Write;

use anyhow::{Result, bail};
use clap::Subcommand;
use patchwork_core::Patchwork;
use patchwork_core::account::{AccountInfo, SignIn};
use patchwork_core::cancel::Cancel;

#[derive(Subcommand)]
pub(crate) enum AccountCommand {
    /// List your accounts (the default with no command).
    List,
    /// Sign in.
    Add {
        /// The kind of account, like `minecraft.microsoft`: or just
        /// `microsoft`, or the game's, `minecraft`, if only one of its kinds
        /// can be added now. Can be left out when there's only one.
        kind: Option<String>,
        /// The name, for kinds of account that are only a name (like
        /// `minecraft.offline`); asked for if it's left out.
        #[arg(long)]
        name: Option<String>,
    },
    /// Sign out of an account.
    Remove {
        /// The account, by name or id.
        account: String,
    },
    /// Make an account the one games start with.
    Default {
        /// The account, by name or id.
        account: String,
    },
    /// Check an account still works, refreshing its sign-in if it ran out.
    Check {
        /// The account, by name or id; the default ones if left out.
        account: Option<String>,
    },
}

/// The extensions that have accounts.
fn account_extensions(pw: &Patchwork) -> BTreeSet<String> {
    pw.account_kinds()
        .into_iter()
        .filter_map(|k| Some(k.id.split_once('.')?.0.to_owned()))
        .collect()
}

/// Every account, with its extension.
fn all_accounts(pw: &Patchwork) -> Result<Vec<(String, AccountInfo)>> {
    let mut all = Vec::new();
    for ext in account_extensions(pw) {
        for account in pw.accounts(&ext)? {
            all.push((ext.clone(), account));
        }
    }
    Ok(all)
}

/// The account called `wanted`, by id or name.
fn find(pw: &Patchwork, wanted: &str) -> Result<(String, AccountInfo)> {
    let mut found: Vec<_> = all_accounts(pw)?
        .into_iter()
        .filter(|(_, a)| a.id == wanted || a.name.eq_ignore_ascii_case(wanted))
        .collect();
    match found.len() {
        0 => bail!("no account `{wanted}`; see `patchwork account list`"),
        1 => Ok(found.remove(0)),
        _ => bail!("more than one account is called `{wanted}`; use its id"),
    }
}

/// The kind of account `wanted` names (see [`AccountCommand::Add`]). When it
/// could be several, the one that can be added now is picked, if only one
/// can.
fn pick_kind(pw: &Patchwork, wanted: Option<&str>) -> Result<String> {
    let kinds = pw.account_kinds();
    let list = || {
        kinds
            .iter()
            .map(|k| k.id.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let matches: Vec<_> = match wanted {
        Some(wanted) => kinds
            .iter()
            .filter(|k| {
                k.id == wanted
                    || k.id
                        .split_once('.')
                        .is_some_and(|(ext, name)| name == wanted || ext == wanted)
            })
            .collect(),
        None => kinds.iter().collect(),
    };
    let open: Vec<_> = matches.iter().filter(|k| k.blocked.is_none()).collect();
    match (matches.as_slice(), open.as_slice()) {
        ([], _) if wanted.is_none() => bail!("this build has no kinds of account"),
        ([], _) => bail!(
            "no kind of account `{}`; there's {}",
            wanted.unwrap(),
            list()
        ),
        ([one], _) => match &one.blocked {
            Some(why) => bail!("{why}"),
            None => Ok(one.id.clone()),
        },
        (_, [one]) => Ok(one.id.clone()),
        _ => bail!("say which kind of account: {}", list()),
    }
}

pub(crate) async fn run(pw: &Patchwork, command: Option<AccountCommand>) -> Result<()> {
    match command.unwrap_or(AccountCommand::List) {
        AccountCommand::List => {
            let all = all_accounts(pw)?;
            if all.is_empty() {
                println!("no accounts; sign in with `patchwork account add`");
            }
            for (_, a) in all {
                let default = if a.default { " (default)" } else { "" };
                println!("{}  {}  {}{default}", a.name, a.kind, a.id);
            }
        }
        AccountCommand::Add { kind, name } => {
            let kind = pick_kind(pw, kind.as_deref())?;
            let mut started = pw.start_sign_in(&kind).await?;
            match &mut started {
                SignIn::DeviceCode {
                    url,
                    code,
                    url_with_code,
                    ..
                } => {
                    match url_with_code {
                        Some(link) => {
                            println!("To sign in, open {link}\n(or {url} and enter {code})")
                        }
                        None => println!("To sign in, open {url} and enter the code {code}"),
                    }
                    print!("Waiting for you to sign in...");
                    std::io::stdout().flush()?;
                }
                SignIn::Name {
                    label,
                    hint,
                    name: typed,
                    ..
                } => {
                    *typed = match name {
                        Some(name) => name,
                        None => {
                            if let Some(hint) = hint {
                                println!("{hint}");
                            }
                            print!("{label}: ");
                            std::io::stdout().flush()?;
                            let mut line = String::new();
                            std::io::stdin().read_line(&mut line)?;
                            line.trim().to_owned()
                        }
                    };
                }
                _ => bail!("this version of patchwork can't sign in to {kind}; update it"),
            }
            let waited = matches!(started, SignIn::DeviceCode { .. });
            let account = pw.finish_sign_in(&kind, &started, &Cancel::never()).await;
            if waited {
                println!();
            }
            let account = account?;
            let default = if account.default {
                ", and it's the default"
            } else {
                ""
            };
            if waited {
                println!("signed in as {}{default}", account.name);
            } else {
                println!("added {}{default}", account.name);
            }
        }
        AccountCommand::Remove { account } => {
            let (ext, a) = find(pw, &account)?;
            pw.remove_account(&ext, &a.id)?;
            println!("signed out of {}", a.name);
        }
        AccountCommand::Default { account } => {
            let (ext, a) = find(pw, &account)?;
            pw.set_default_account(&ext, &a.id)?;
            println!("{} is the default {ext} account", a.name);
        }
        AccountCommand::Check { account } => {
            let checks = match account {
                Some(account) => vec![find(pw, &account)?],
                None => all_accounts(pw)?
                    .into_iter()
                    .filter(|(_, a)| a.default)
                    .collect(),
            };
            if checks.is_empty() {
                bail!("no accounts; sign in with `patchwork account add`");
            }
            for (ext, a) in checks {
                let vars = pw.account_vars(&ext, Some(&a.id)).await?;
                let name = vars.get("auth_player_name").unwrap_or(&a.name);
                println!("{name} ({}) is signed in", a.kind);
            }
        }
    }
    Ok(())
}
