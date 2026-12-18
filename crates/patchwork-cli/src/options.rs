//! Mod options, mod settings and config files.

use std::collections::BTreeMap;

use anyhow::{Context, Result, bail};
use patchwork_core::deploy::Dest;
use patchwork_core::options::{Answer, Field, FieldKind, Form, ItemState, Pick, Value};
use patchwork_core::profile::ProfileRef;
use patchwork_core::provision::EnvValue;
use patchwork_core::sent::{CodeStyle, SentSettings};
use patchwork_core::{
    ConfigFileInfo, ConfigView, MigrationOutcome, MigrationPlan, ModAction, ModOptionsView,
    Patchwork, Replacement, ReplacementCheck, SaveTo, SentState,
};

use patchwork_core::synced::Spot;
use patchwork_sync::{Node, To};

use crate::common::{print_setting, selected};

/// How `--sync` would name `at`.
fn spot_name(at: &Spot) -> String {
    match (&at.group, &at.setting) {
        (None, _) => "the whole file".to_owned(),
        (Some(g), None) => format!("group {g}"),
        (Some(g), Some(s)) => format!("{g}/{s}"),
    }
}

/// The id of the choices `wanted` names (an id, or the last part of one)
/// for mod `name`, or `None` to let core take the mod's only ones.
pub(crate) fn pick_options(
    pw: &Patchwork,
    profile: &ProfileRef,
    name: &str,
    wanted: Option<&str>,
) -> Result<Option<String>> {
    let Some(wanted) = wanted else {
        return Ok(None);
    };
    let all = pw.mods_with_options(profile)?;
    let found = all
        .get(name)
        .into_iter()
        .flatten()
        .find(|o| o.id == wanted || o.id.rsplit('.').next() == Some(wanted));
    Ok(Some(
        found.map_or_else(|| wanted.to_owned(), |o| o.id.clone()),
    ))
}

/// The group a `--pick` is for, with what it picks, by the names the form
/// shows.
pub(crate) fn find_pick(view: &ModOptionsView, pick: &str) -> Result<Answer> {
    let (at, options) = pick
        .split_once('=')
        .with_context(|| format!("`{pick}` should be GROUP=OPTIONS"))?;
    let (page, group) = match at.split_once('/') {
        Some((page, group)) => (Some(page.trim()), group.trim()),
        None => (None, at.trim()),
    };
    let found: Vec<_> = view
        .form
        .pages
        .iter()
        .filter(|p| page.is_none_or(|page| p.title.eq_ignore_ascii_case(page)))
        .flat_map(|p| &p.groups)
        .filter(|g| g.pick().is_some() && g.title.eq_ignore_ascii_case(group))
        .collect();
    let g = match found.as_slice() {
        [found] => *found,
        [] => bail!("there's no group called `{at}` with the options picked so far"),
        _ => bail!("more than one page has a group called `{group}`; say which, as PAGE/{group}"),
    };
    let items = options
        .split(',')
        .map(str::trim)
        .filter(|o| !o.is_empty())
        .map(|o| {
            g.items()
                .iter()
                .find(|i| i.title.eq_ignore_ascii_case(o))
                .map(|i| i.id.clone())
                .with_context(|| {
                    let names: Vec<_> = g.items().iter().map(|i| i.title.as_str()).collect();
                    format!(
                        "`{}` has no option called `{o}`; it has {}",
                        g.title,
                        names.join(", ")
                    )
                })
        })
        .collect::<Result<_>>()?;
    Ok(Answer::picks(g.id.clone(), items))
}

/// The group a `--set` is for, with the values it sets by field, by the
/// names the form shows: one, or a preset's.
pub(crate) fn find_set(form: &Form, set: &str) -> Result<(String, BTreeMap<String, Value>)> {
    let (at, text) = set
        .split_once('=')
        .with_context(|| format!("`{set}` should be SETTING=VALUE"))?;
    let mut path: Vec<&str> = at.split('/').map(str::trim).collect();
    let name = path.pop().unwrap_or_default();
    let (page, group) = match path.as_slice() {
        [] => (None, None),
        [group] => (None, Some(*group)),
        [page, group] => (Some(*page), Some(*group)),
        _ => bail!("`{at}` should be SETTING, GROUP/SETTING or PAGE/GROUP/SETTING"),
    };
    let found: Vec<_> = form
        .pages
        .iter()
        .filter(|p| page.is_none_or(|page| p.title.eq_ignore_ascii_case(page)))
        .flat_map(|p| &p.groups)
        .filter(|g| {
            group.is_none_or(|group| {
                g.title.eq_ignore_ascii_case(group) || g.full_title().eq_ignore_ascii_case(group)
            })
        })
        .flat_map(|g| g.fields().iter().map(move |f| (g, f)))
        .filter(|(_, f)| f.title.eq_ignore_ascii_case(name) || f.id == name)
        .collect();
    let (g, field) = match found.as_slice() {
        [found] => *found,
        [] => bail!("there's no setting called `{at}` with the options picked so far"),
        _ => bail!("more than one group has a setting called `{name}`; say which, as GROUP/{name}"),
    };
    let text = text.trim();
    let bad = || anyhow::anyhow!("`{}` should be {}", field.title, field.kind.describe());
    let value = match &field.kind {
        FieldKind::Toggle => match text.to_lowercase().as_str() {
            "true" | "on" | "yes" | "1" => Value::Bool(true),
            "false" | "off" | "no" | "0" => Value::Bool(false),
            _ => return Err(bad()),
        },
        FieldKind::Int { .. } => Value::Int(text.parse().map_err(|_| bad())?),
        FieldKind::Float { .. } => Value::Float(text.parse().map_err(|_| bad())?),
        FieldKind::Choice { choices, .. } => {
            let choice = choices
                .iter()
                .find(|c| c.title.eq_ignore_ascii_case(text) || c.id == text)
                .with_context(|| {
                    let names: Vec<_> = choices.iter().map(|c| c.title.as_str()).collect();
                    format!("`{}` should be one of {}", field.title, names.join(", "))
                })?;
            Value::Text(choice.id.clone())
        }
        FieldKind::Text { .. } | FieldKind::Color { .. } => Value::Text(text.to_owned()),
        FieldKind::Preset { presets } => {
            let preset = presets
                .iter()
                .find(|p| p.title.eq_ignore_ascii_case(text) || p.id == text)
                .with_context(|| {
                    let names: Vec<_> = presets.iter().map(|p| p.title.as_str()).collect();
                    format!("`{}` should be one of {}", field.title, names.join(", "))
                })?;
            return Ok((g.id.clone(), preset.values.clone()));
        }
    };
    Ok((g.id.clone(), [(field.id.clone(), value)].into()))
}

/// `value` as `field` shows it: a choice by its title.
pub(crate) fn shown(field: &Field, value: &Value) -> String {
    match (&field.kind, value) {
        (FieldKind::Choice { choices, .. }, Value::Text(id)) => choices
            .iter()
            .find(|c| c.id == *id)
            .map_or_else(|| value.to_string(), |c| c.title.clone()),
        (FieldKind::Preset { presets }, Value::Text(id)) => presets
            .iter()
            .find(|p| p.id == *id)
            .map_or_else(|| "Custom".to_owned(), |p| p.title.clone()),
        _ => value.to_string(),
    }
}

pub(crate) fn print_options(name: &str, view: &ModOptionsView) {
    let form = &view.form;
    let title = view.title.to_lowercase();
    if form.title.is_empty() || form.title == name {
        println!("{title} for {name}");
    } else {
        println!("{title} for {name} ({})", form.title);
    }
    print_pages(form);
    println!();
    if let Some(summary) = &form.summary {
        println!("{summary}");
    }
    if !view.saved {
        println!(
            "These are the defaults, which are used until you pick some with --pick GROUP=OPTION or --set SETTING=VALUE, or keep these with --save."
        );
    }
    for warning in &form.warnings {
        eprintln!("warning: {warning}");
    }
}

/// The config file in `files` that `name` names: its path, or the end of
/// one, ignoring case.
pub(crate) fn find_config_file(files: &[ConfigFileInfo], name: &str) -> Result<Dest> {
    let name = name.trim_matches('/').to_lowercase();
    let path = |f: &ConfigFileInfo| f.path.to_string().to_lowercase();
    if let Some(f) = files.iter().find(|f| path(f) == name) {
        return Ok(f.path.clone());
    }
    let found: Vec<_> = files
        .iter()
        .filter(|f| path(f).ends_with(&format!("/{name}")))
        .collect();
    match found.as_slice() {
        [f] => Ok(f.path.clone()),
        [] => bail!("there's no config file called `{name}`; `patchwork settings` lists them"),
        _ => {
            let paths: Vec<_> = found.iter().map(|f| f.path.to_string()).collect();
            bail!(
                "more than one config file is called `{name}`: {}",
                paths.join(", ")
            )
        }
    }
}

pub(crate) fn print_config_file(f: &ConfigFileInfo) {
    let mut about = Vec::new();
    if let Some(title) = &f.title {
        about.push(title.clone());
    }
    if let Some(m) = &f.from {
        about.push(format!("from {m}"));
    } else if let Some(m) = &f.owner {
        about.push(format!("for {m}"));
    }
    if !f.sets.is_empty() {
        about.push(format!("changed in {}", f.sets.join(", ")));
    }
    if f.missing {
        about.push("not there, so its changes aren't applied".to_owned());
    } else if f.edited {
        about.push("changed".to_owned());
    }
    if about.is_empty() {
        println!("{}", f.path);
    } else {
        println!("{}  ({})", f.path, about.join("; "));
    }
}

/// `view` of a file of the profile whose id is `profile`.
pub(crate) fn print_config(view: &ConfigView, profile: &ProfileRef) {
    let form = &view.form;
    // Its one page is titled with the file's path.
    match &view.from {
        Some(m) => println!("{} (from {m})", form.title),
        None => println!("{}", form.title),
    }
    print_pages(form);
    println!();
    if let Some(summary) = &form.summary {
        println!("{summary}");
    }
    for s in &view.shared {
        let mine = |what: &str| match s.id == profile.uuid {
            true => what.to_owned(),
            false => format!("{what}, from {}", s.set),
        };
        if s.personal {
            let over = if s.overridden {
                ", over this profile's"
            } else {
                ""
            };
            println!(
                "{}/{}: {}{over}",
                s.group,
                s.field,
                mine("yours, only on your computers")
            );
        } else if s.overridden {
            println!(
                "{}/{}: changed in {}, and in this profile",
                s.group, s.field, s.set
            );
        } else {
            println!("{}/{}: from {}", s.group, s.field, s.set);
        }
    }
    for rule in &view.synced {
        let mut line = format!("Synced for everyone: {}", spot_name(&rule.at));
        if !rule.except.is_empty() {
            let except: Vec<String> = rule.except.iter().map(spot_name).collect();
            line.push_str(&format!(", except {}", except.join(", ")));
        }
        println!("{line}");
    }
    for s in view.settings.iter().filter(|s| s.synced) {
        if let Some(yours) = &s.yours {
            println!(
                "{}/{}: synced, so your own value ({}) isn't used; it's kept for if it stops being",
                s.group, s.field, yours
            );
        }
        if let Some(in_game) = &s.in_game {
            let everyone = s
                .profile
                .as_ref()
                .map_or("the file's".to_owned(), |v| v.to_string());
            println!(
                "{}/{}: out of sync here: changed in game to {in_game}, but everyone has {everyone}; deploying puts that back, or `--share-in-game` makes it everyone's",
                s.group, s.field
            );
        }
    }
    let to = match view.save_to {
        SaveTo::Profile => "the profile".to_owned(),
        SaveTo::Set(id) => view.sets.iter().find(|s| s.id == id).map_or_else(
            || "a shared folder".to_owned(),
            |s| match (s.personal, s.id == profile.uuid) {
                (true, true) => "your personal settings".to_owned(),
                (true, false) => format!("{}, only on your computers", s.name),
                (false, _) => format!("the shared folder {}", s.name),
            },
        ),
    };
    if view.saved {
        println!("Deploying applies the changes; `--reset` forgets those in {to}.");
    } else {
        println!("Change settings with --set SETTING=VALUE; deploying applies them.");
    }
    if !view.sets.is_empty() {
        println!("Changes are saved in {to}; `--to` saves them elsewhere.");
    }
    for warning in &form.warnings {
        eprintln!("warning: {warning}");
    }
}

/// `form`'s pages, with their groups' items and settings.
fn print_pages(form: &Form) {
    for page in &form.pages {
        println!();
        println!("{}", page.title);
        for group in &page.groups {
            let Some(pick) = group.pick() else {
                println!("  {}:", group.full_title());
                for field in group.fields() {
                    let what = match &field.kind {
                        // A scale's first and last are enough to say
                        // what it covers.
                        FieldKind::Choice {
                            choices,
                            slider: true,
                        } if choices.len() > 2 => format!(
                            "from {} to {}, {} values",
                            choices[0].title,
                            choices[choices.len() - 1].title,
                            choices.len()
                        ),
                        FieldKind::Choice { choices, .. } => {
                            let names: Vec<_> = choices.iter().map(|c| c.title.as_str()).collect();
                            format!("one of {}", names.join(", "))
                        }
                        FieldKind::Preset { presets } => {
                            let names: Vec<_> = presets.iter().map(|p| p.title.as_str()).collect();
                            format!("sets several at once: {}", names.join(", "))
                        }
                        kind => kind.describe(),
                    };
                    let default = field
                        .default
                        .as_ref()
                        .map(|d| format!("; default {}", shown(field, d)))
                        .unwrap_or_default();
                    println!(
                        "    {} = {} ({what}{default})",
                        field.title,
                        shown(field, &field.value)
                    );
                    print_description(field.description.as_deref());
                }
                continue;
            };
            let (rule, single) = match pick {
                Pick::ExactlyOne => ("pick one", true),
                Pick::AtMostOne => ("pick one or none", true),
                Pick::AtLeastOne => ("pick at least one", false),
                Pick::All => ("all of these", false),
                Pick::Any => ("pick any", false),
            };
            println!("  {} ({rule}):", group.title);
            for item in group.items() {
                let mark = match (single, item.picked) {
                    (true, true) => "(*)",
                    (true, false) => "( )",
                    (false, true) => "[x]",
                    (false, false) => "[ ]",
                };
                let state = match item.state {
                    ItemState::Required => " (required)",
                    ItemState::Recommended => " (recommended)",
                    ItemState::NotUsable => " (can't be used)",
                    ItemState::CouldBeUsable => " (might not work)",
                    ItemState::Optional => "",
                };
                println!("    {mark} {}{state}", item.title);
                print_description(item.description.as_deref());
            }
        }
    }
}

/// The first line of an item's or setting's description, if it has one.
fn print_description(description: Option<&str>) {
    if let Some(line) = description
        .iter()
        .flat_map(|d| d.lines())
        .map(str::trim)
        .find(|l| !l.is_empty())
    {
        println!("        {}", truncate(line, 100));
    }
}

/// `text`, cut to about `max` characters.
fn truncate(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_owned(),
    }
}

#[derive(clap::Args)]
pub(crate) struct Options {
    /// The mod, by name.
    name: String,
    /// Which choices, for mods with more than one kind: their id, or the
    /// last part of it (`installer` for `fomod.installer`).
    #[arg(long = "for", value_name = "ID")]
    of: Option<String>,
    /// Pick options in a group, as `GROUP=OPTION`, or `PAGE/GROUP=OPTION`
    /// if groups on different pages (an installer's steps) share a name.
    /// Separate several options with commas, or give none to pick none.
    /// Repeat for more groups; the picks are saved.
    #[arg(long = "pick", value_name = "GROUP=OPTIONS")]
    picks: Vec<String>,
    /// Set a setting, as `SETTING=VALUE`, or `GROUP/SETTING=VALUE` (or
    /// `PAGE/GROUP/SETTING=VALUE`) if more than one has its name.
    /// Repeat for more settings; they're saved.
    #[arg(long = "set", value_name = "SETTING=VALUE")]
    sets: Vec<String>,
    /// Save the options as they're shown, keeping the defaults in groups
    /// nothing's been picked in yet.
    #[arg(long)]
    save: bool,
    /// Forget the options picked, going back to the defaults.
    #[arg(long, conflicts_with_all = ["picks", "sets", "save"])]
    reset: bool,
}

/// `patchwork options`.
pub(crate) fn options(pw: &Patchwork, explicit: &Option<String>, args: Options) -> Result<()> {
    let Options {
        name,
        of,
        picks,
        sets,
        save,
        reset,
    } = args;
    let (profile, _) = selected(pw, explicit)?;
    let of = pick_options(pw, &profile, &name, of.as_deref())?;
    let of = of.as_deref();
    let mut view = pw.mod_options(&profile, &name, of, None)?;
    if reset {
        pw.set_mod_options(&profile, &name, of, None)?;
        view = pw.mod_options(&profile, &name, of, None)?;
    } else if save || !picks.is_empty() || !sets.is_empty() {
        let mut answers = view.form.answers.clone();
        for pick in &picks {
            // Each pick can show pages that the next is on.
            let now = pw.mod_options(&profile, &name, of, Some(&answers))?;
            let picked = find_pick(&now, pick)?;
            match answers.iter_mut().find(|a| a.group == picked.group) {
                Some(a) => *a = picked,
                None => answers.push(picked),
            }
        }
        for set in &sets {
            let now = pw.mod_options(&profile, &name, of, Some(&answers))?;
            let (group, values) = find_set(&now.form, set)?;
            match answers.iter_mut().find(|a| a.group == group) {
                Some(a) => a.values.extend(values),
                None => answers.push(Answer::values(group, values)),
            }
        }
        pw.set_mod_options(&profile, &name, of, Some(&answers))?;
        view = pw.mod_options(&profile, &name, of, None)?;
    }
    print_options(&name, &view);
    Ok(())
}

#[derive(clap::Args)]
pub(crate) struct Settings {
    /// A config file, by its path as listed, or the end of it (like its
    /// name) if that's enough to tell which.
    file: Option<String>,
    /// Only list the config files for this mod: the ones it deploys, and
    /// ones the game made that are named like it.
    #[arg(long = "mod", value_name = "NAME", conflicts_with = "file")]
    of: Option<String>,
    /// Set a setting; repeat for more.
    ///
    /// As `SETTING=VALUE`, or `GROUP/SETTING=VALUE` if more than one group
    /// has it. They're saved.
    #[arg(
        long = "set",
        value_name = "SETTING=VALUE",
        requires = "file",
        help_heading = "Changing settings"
    )]
    sets: Vec<String>,
    /// Forget the settings changed in the file.
    ///
    /// So it's deployed as it is (or as the shared folders the profile
    /// includes have it).
    #[arg(
        long,
        requires = "file",
        conflicts_with = "sets",
        help_heading = "Changing settings"
    )]
    reset: bool,
    /// Where --set and --reset save.
    ///
    /// `profile`; a shared folder the profile includes, by name, for every
    /// profile that includes it; or, for a synced profile, `personal`: only
    /// on your own computers, over the profile's own.
    ///
    /// By default, on a synced profile it's `personal` (settings that are
    /// synced go in the profile either way); otherwise it's the shared
    /// folder the file's mod is in, if it's in one.
    #[arg(
        long,
        value_name = "profile|personal|FOLDER",
        requires = "file",
        help_heading = "Changing settings"
    )]
    to: Option<String>,
    /// Keep settings in sync for everyone on a synced profile.
    ///
    /// The whole file, or a GROUP, a SETTING or GROUP/SETTING. Everyone
    /// gets the value you have now, over their own. Repeat for more.
    #[arg(
        long = "sync",
        value_name = "WHAT",
        num_args = 0..=1,
        default_missing_value = "",
        requires = "file",
        help_heading = "Syncing settings"
    )]
    sync: Vec<String>,
    /// Stop keeping settings in sync.
    ///
    /// The whole file, or a GROUP, a SETTING or GROUP/SETTING, like within
    /// a file that's synced. The profile's values stay as its defaults.
    /// Repeat for more.
    #[arg(
        long = "stop-syncing",
        value_name = "WHAT",
        num_args = 0..=1,
        default_missing_value = "",
        requires = "file",
        help_heading = "Syncing settings"
    )]
    stop_syncing: Vec<String>,
    /// Make your own values the synced profile's defaults.
    ///
    /// For the whole file, or a GROUP, a SETTING or GROUP/SETTING. Everyone
    /// who hasn't changed them gets them, and you follow the profile's like
    /// them. Repeat for more.
    #[arg(
        long = "make-default",
        value_name = "WHAT",
        num_args = 0..=1,
        default_missing_value = "",
        requires = "file",
        help_heading = "Syncing settings"
    )]
    make_default: Vec<String>,
    /// Give everyone what the game changed synced settings to here.
    ///
    /// In FILE, or in every file. Without it, deploying puts the profile's
    /// values back (see `deploy --put-back`).
    #[arg(
        long,
        conflicts_with_all = ["sets", "reset", "sync", "stop_syncing", "make_default"],
        help_heading = "Syncing settings"
    )]
    share_in_game: bool,
    /// Print a code to send settings to someone, who takes it with --take.
    ///
    /// The whole FILE, or a GROUP, a SETTING or GROUP/SETTING in it, as you
    /// have them. Repeat for more. With --mod instead of FILE, every
    /// setting of the mod's you've changed.
    #[arg(
        long = "send",
        value_name = "WHAT",
        num_args = 0..=1,
        default_missing_value = "",
        conflicts_with_all = ["sets", "reset", "sync", "stop_syncing", "make_default", "share_in_game"],
        help_heading = "Sending settings"
    )]
    send: Vec<String>,
    /// A note to send with --send's settings.
    #[arg(
        long,
        value_name = "TEXT",
        requires = "send",
        help_heading = "Sending settings"
    )]
    note: Option<String>,
    /// Send --send's settings over sync, rather than printing a code.
    ///
    /// To `everyone` on the profile; to one person who can change it, by
    /// the name they go by; or, on a profile you follow, to `owners`,
    /// whoever shares it, as a suggestion for everyone. They go the next
    /// time patchwork, `patchwork sync` or background sync runs, and reach
    /// each computer when it's online.
    #[arg(
        long,
        value_name = "WHO",
        requires = "send",
        help_heading = "Sending settings"
    )]
    send_to: Option<String>,
    /// How --send's code is written: `plain`, `emoji` or `compact`.
    ///
    /// `plain` is letters and digits, the default; `emoji` is 40% shorter;
    /// `compact` (CJK characters) is 57% shorter. Some apps count an emoji
    /// as two characters.
    #[arg(
        long,
        value_name = "STYLE",
        requires = "send",
        conflicts_with = "send_to",
        hide_possible_values = true,
        help_heading = "Sending settings"
    )]
    style: Option<CodeStyle>,
    /// Take the settings in a code someone sent, as your own.
    ///
    /// From --send, or Copy as code in the app. On a synced profile, they're
    /// only taken on your computers. Settings that are synced, or that the
    /// profile's mods don't have, are left out.
    #[arg(
        long,
        value_name = "CODE",
        conflicts_with_all = ["file", "of", "sets", "reset", "sync", "stop_syncing", "make_default", "share_in_game", "send"],
        help_heading = "Sending settings"
    )]
    take: Option<String>,
    /// List settings people sent you over sync, that you haven't taken or
    /// put away.
    #[arg(
        long,
        conflicts_with_all = ["file", "of", "sets", "reset", "sync", "stop_syncing", "make_default", "share_in_game", "send", "take"],
        help_heading = "Sending settings"
    )]
    inbox: bool,
    /// Take settings sent over sync as your own, by the id --inbox lists.
    #[arg(
        long,
        value_name = "ID",
        conflicts_with_all = ["file", "of", "sets", "reset", "sync", "stop_syncing", "make_default", "share_in_game", "send", "take", "inbox"],
        help_heading = "Sending settings"
    )]
    take_sent: Option<uuid::Uuid>,
    /// With --take-sent, keep a follower's suggestion in sync for everyone.
    #[arg(long, requires = "take_sent", help_heading = "Sending settings")]
    for_everyone: bool,
    /// Put away settings sent over sync without taking them, by the id
    /// --inbox lists.
    #[arg(
        long,
        value_name = "ID",
        conflicts_with_all = ["file", "of", "sets", "reset", "sync", "stop_syncing", "make_default", "share_in_game", "send", "take", "inbox", "take_sent"],
        help_heading = "Sending settings"
    )]
    dismiss_sent: Option<uuid::Uuid>,
    /// With --take or --take-sent, only show what would be taken.
    #[arg(long, help_heading = "Sending settings")]
    dry_run: bool,
}

/// `patchwork settings`.
pub(crate) async fn settings(
    pw: &Patchwork,
    explicit: &Option<String>,
    args: Settings,
) -> Result<()> {
    let Settings {
        file,
        of,
        sets,
        reset,
        to,
        sync,
        stop_syncing,
        make_default,
        share_in_game,
        send,
        note,
        send_to,
        style,
        inbox,
        take_sent,
        for_everyone,
        dismiss_sent,
        take,
        dry_run,
    } = args;
    let (profile, _) = selected(pw, explicit)?;
    if dry_run && take.is_none() && take_sent.is_none() {
        bail!("--dry-run is for --take and --take-sent");
    }
    if let Some(code) = take {
        let sent = SentSettings::decode(&code)?;
        return take_settings(pw, &profile, &sent, dry_run, false);
    }
    if inbox {
        return print_inbox(pw, &profile);
    }
    if let Some(id) = take_sent {
        let received = pw.received(&profile, id)?;
        take_settings(pw, &profile, &received.sent, dry_run, for_everyone)?;
        if !dry_run {
            pw.sent_done(&profile, id)?;
        }
        return Ok(());
    }
    if let Some(id) = dismiss_sent {
        pw.received(&profile, id)?;
        pw.sent_done(&profile, id)?;
        println!("Put the settings away.");
        return Ok(());
    }
    if !send.is_empty() && file.is_none() {
        let Some(name) = &of else {
            bail!(
                "say what to send: a FILE, or --mod NAME for the settings of a mod's you've changed"
            );
        };
        let mut sent = pw.my_settings(&profile, name)?;
        if sent.count() == 0 {
            bail!("you haven't changed any of {name}'s settings, so there's nothing to send");
        }
        sent.note = note.filter(|n| !n.trim().is_empty());
        return send_or_print(pw, &profile, send_to.as_deref(), style, sent).await;
    }
    if share_in_game && file.is_none() {
        pw.share_in_game(&profile, None)?;
        return Ok(());
    }
    let to = match to.as_deref() {
        None => None,
        Some(to) if to.eq_ignore_ascii_case("profile") => Some(SaveTo::Profile),
        // the personal layer, even while it has nothing in it
        Some(to) if to.eq_ignore_ascii_case("personal") => Some(SaveTo::Set(profile.uuid)),
        Some(name) => {
            let loaded = pw.load_profile(&profile)?;
            let folder = loaded.find_folder(name)?;
            if loaded.include(folder.id).is_none() {
                bail!(
                    "{} isn't a shared folder; settings go in the profile or a shared folder it includes",
                    folder.name
                );
            }
            Some(SaveTo::Set(folder.id))
        }
    };
    let files = pw.config_files(&profile)?;
    let Some(file) = file else {
        let shown: Vec<_> = files
            .iter()
            .filter(|f| of.as_ref().is_none_or(|m| f.owner.as_ref() == Some(m)))
            .collect();
        if shown.is_empty() {
            println!("No config files.");
        }
        for f in shown {
            print_config_file(f);
        }
        return Ok(());
    };
    let path = find_config_file(&files, &file)?;
    if share_in_game {
        pw.share_in_game(&profile, Some((&path, &Spot::file())))?;
    }
    if reset {
        pw.set_config(&profile, &path, None, to)?;
    } else if !sets.is_empty() {
        let mut answers = pw.config_form(&profile, &path, None)?.form.answers;
        for set in &sets {
            let now = pw.config_form(&profile, &path, Some(&answers))?;
            let (group, values) = find_set(&now.form, set)?;
            match answers.iter_mut().find(|a| a.group == group) {
                Some(a) => a.values.extend(values),
                None => answers.push(Answer::values(group, values)),
            }
        }
        pw.set_config(&profile, &path, Some(&answers), to)?;
    }
    for (what, on) in sync
        .iter()
        .map(|w| (w, true))
        .chain(stop_syncing.iter().map(|w| (w, false)))
    {
        let form = pw.config_form(&profile, &path, None)?.form;
        let at = find_spot(&form, what, on)?;
        pw.sync_settings(&profile, &path, &at, on)?;
    }
    for what in &make_default {
        let form = pw.config_form(&profile, &path, None)?.form;
        let at = find_spot(&form, what, true)?;
        pw.make_settings_default(&profile, &path, &at)?;
    }
    if !send.is_empty() {
        let form = pw.config_form(&profile, &path, None)?.form;
        let picks = send
            .iter()
            .map(|what| Ok((path.clone(), find_spot(&form, what, true)?)))
            .collect::<Result<Vec<_>>>()?;
        let mut sent = pw.send_settings(&profile, &picks)?;
        sent.note = note.filter(|n| !n.trim().is_empty());
        return send_or_print(pw, &profile, send_to.as_deref(), style, sent).await;
    }
    print_config(&pw.config_form(&profile, &path, None)?, &profile);
    Ok(())
}

/// `settings --take`: takes the settings in `code` into `profile` (or
/// with `dry_run`, only says what it would).
/// Sends `sent` from `profile` over sync to `to` (see `--send-to`), or
/// without `to`, prints its code.
async fn send_or_print(
    pw: &Patchwork,
    profile: &ProfileRef,
    to: Option<&str>,
    style: Option<CodeStyle>,
    sent: SentSettings,
) -> Result<()> {
    let Some(to) = to else {
        println!("{}", sent.encode_as(style.unwrap_or_default()));
        return Ok(());
    };
    let dir = pw.paths().sync();
    let to = match to {
        _ if to.eq_ignore_ascii_case("everyone") => To::Everyone,
        _ if to.eq_ignore_ascii_case("owners") => To::Owners,
        name => {
            let node = Node::spawn(&dir).await?;
            let people = node.people(profile).await;
            node.shutdown().await?;
            let people = people?;
            let found: Vec<_> = people
                .iter()
                .filter(|p| {
                    p.name
                        .as_deref()
                        .is_some_and(|n| n.eq_ignore_ascii_case(name))
                })
                .collect();
            match found.as_slice() {
                [one] => To::Person { person: one.person },
                [] => {
                    let named: Vec<_> = people.iter().filter_map(|p| p.name.as_deref()).collect();
                    match named.is_empty() {
                        true => bail!("no one who can change the profile goes by {name}"),
                        false => bail!(
                            "no one who can change the profile goes by {name}; there's {}",
                            named.join(", ")
                        ),
                    }
                }
                _ => bail!("more than one person goes by {name}"),
            }
        }
    };
    let count = sent.count();
    patchwork_sync::send(&dir, profile, to, sent)?;
    println!(
        "Sending {count} setting(s); they go the next time patchwork or sync runs, to each computer when it's online."
    );
    Ok(())
}

/// `settings --inbox`: the settings sent to `profile` over sync.
fn print_inbox(pw: &Patchwork, profile: &ProfileRef) -> Result<()> {
    let received = pw.received_sent(profile)?;
    if received.is_empty() {
        println!("No one's sent you settings.");
    }
    for r in received {
        let from = r.sent.from.as_deref().unwrap_or("someone");
        let what = match r.suggestion {
            true => "suggests for everyone",
            false => "sent",
        };
        let files: Vec<_> = r
            .sent
            .files
            .iter()
            .map(|f| f.from.clone().unwrap_or_else(|| f.path.to_string()))
            .collect();
        println!(
            "{}  {from} {what} {} setting(s) for {} ({})",
            r.id,
            r.sent.count(),
            files.join(", "),
            r.at.strftime("%Y-%m-%d %H:%M")
        );
        if let Some(note) = &r.sent.note {
            println!("    \"{note}\"");
        }
    }
    Ok(())
}

/// Takes `sent`'s settings into `profile` as the user's own, or synced for
/// `everyone` (or with `dry_run`, only says what it would).
fn take_settings(
    pw: &Patchwork,
    profile: &ProfileRef,
    sent: &SentSettings,
    dry_run: bool,
    everyone: bool,
) -> Result<()> {
    let view = pw.look_at_sent(profile, sent)?;
    if let Some(from) = &view.from {
        println!("From {from}");
    }
    if let Some(note) = &view.note {
        println!("\"{note}\"");
    }
    for file in &view.files {
        let version = match (&file.version, &file.version_here) {
            (Some(theirs), Some(here)) if theirs != here => {
                format!(" (sent from version {theirs}; you have {here})")
            }
            _ => String::new(),
        };
        println!("{} ({}){version}", file.title, file.path);
        for s in &file.settings {
            let name = match &s.field {
                Some(f) => format!(
                    "{}/{}",
                    s.group_title.as_deref().unwrap_or(&s.group),
                    f.title
                ),
                None => format!("{}/{}", s.group, s.setting),
            };
            let value = |v: &Value| match &s.field {
                Some(f) => shown(f, v),
                None => v.to_string(),
            };
            let what = match &s.state {
                SentState::New => {
                    let yours = s
                        .field
                        .as_ref()
                        .map(|f| value(&f.value))
                        .unwrap_or_default();
                    format!("{yours} -> {}", value(&s.value))
                }
                SentState::Same => format!("{} (you have it already)", value(&s.value)),
                SentState::Synced => format!("{} (left out: it's synced)", value(&s.value)),
                SentState::Missing => format!("{} (left out: you don't have it)", value(&s.value)),
                SentState::Unfit { problem } => {
                    format!("{} (left out: {problem})", value(&s.value))
                }
            };
            println!("  {name}: {what}");
        }
    }
    let new = view
        .files
        .iter()
        .flat_map(|f| &f.settings)
        .filter(|s| s.state == SentState::New)
        .count();
    if dry_run {
        println!("Would take {new} setting(s).");
        return Ok(());
    }
    let taken = pw.take_sent(profile, sent, everyone)?;
    match everyone {
        true => println!("Synced {taken} setting(s) for everyone; deploy to use them."),
        false => println!("Took {taken} setting(s); deploy to use them."),
    }
    Ok(())
}

/// The place in a config file `what` names: the whole file if it's empty,
/// a group by its title or id, or a setting as SETTING or GROUP/SETTING.
/// When stopping (`!sync`), a group or setting the form doesn't have is
/// taken as named, so one a mod update removed can still be stopped.
fn find_spot(form: &Form, what: &str, sync: bool) -> Result<Spot> {
    let what = what.trim();
    if what.is_empty() {
        return Ok(Spot::file());
    }
    let groups: Vec<_> = form.pages.iter().flat_map(|p| &p.groups).collect();
    let group_named = |name: &str| {
        groups.iter().find(|g| {
            g.id == name
                || g.title.eq_ignore_ascii_case(name)
                || g.full_title().eq_ignore_ascii_case(name)
        })
    };
    let field_named = |g: &patchwork_core::options::Group, name: &str| {
        g.fields()
            .iter()
            .find(|f| f.id == name || f.title.eq_ignore_ascii_case(name))
            .map(|f| f.id.clone())
    };
    if let Some((group, setting)) = what.rsplit_once('/') {
        let (group, setting) = (group.trim(), setting.trim());
        return match group_named(group) {
            Some(g) => match field_named(g, setting) {
                Some(id) => Ok(Spot::setting(g.id.clone(), id)),
                None if !sync => Ok(Spot::setting(g.id.clone(), setting)),
                None => bail!("{} has no setting called `{setting}`", g.title),
            },
            None if !sync => Ok(Spot::setting(group, setting)),
            None => bail!("there's no group called `{group}`"),
        };
    }
    if let Some(g) = group_named(what) {
        return Ok(Spot::group(g.id.clone()));
    }
    let found: Vec<_> = groups
        .iter()
        .filter_map(|g| Some((g.id.clone(), field_named(g, what)?)))
        .collect();
    match found.as_slice() {
        [(group, id)] => Ok(Spot::setting(group.clone(), id.clone())),
        [] => bail!("there's no group or setting called `{what}`; name a setting as GROUP/SETTING"),
        _ => bail!("more than one group has a setting called `{what}`; say which, as GROUP/{what}"),
    }
}

#[derive(clap::Args)]
pub(crate) struct Env {
    /// Which axis, like `version` or `loader`; all of them if left out.
    axis: Option<String>,
    /// What to pick for it; without it, what's picked is shown.
    value: Option<String>,
    /// Go back to the game's default.
    #[arg(long, requires = "axis", conflicts_with = "value")]
    reset: bool,
    /// List what the axis can be set to (its choices, or for axes like the
    /// game's version, what patchwork can look up), with how many of the
    /// profile's mods are ready for each.
    #[arg(long, requires = "axis", conflicts_with_all = ["value", "reset"])]
    list: bool,
    /// Show what switching would do to the profile's mods, without
    /// switching.
    #[arg(long)]
    dry_run: bool,
    /// What to do with mods that have nothing that fits what the profile
    /// switches to (or need something that doesn't).
    #[arg(long, value_enum, default_value_t = Unfit::Disable)]
    unfit: Unfit,
    /// Don't put another mod of the same name that fits in place of one
    /// that doesn't; do what `--unfit` says with it instead.
    #[arg(long)]
    no_replace: bool,
    /// Put another mod in place of one that has nothing that fits, as
    /// `<mod>=<source>:<id>` (`Sodium=modrinth:embeddium`), once it's
    /// checked that it fits. Can be given more than once.
    #[arg(long, value_name = "MOD=SOURCE:ID")]
    replace: Vec<String>,
    /// Don't copy the folders the game's notes on switching offer to back
    /// up (like a Minecraft instance's worlds) before switching.
    #[arg(long)]
    no_backup: bool,
    /// Move the profile's mods to versions that fit the version of the
    /// game installed now, for a game that updated since the profile was
    /// deployed (one whose version patchwork finds out rather than the
    /// profile picking it). Deploy it again after.
    #[arg(long, conflicts_with_all = ["axis", "value", "reset", "list"])]
    game_updated: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum Unfit {
    /// Turn them off, so they're left out until they're turned back on.
    Disable,
    /// Take them out of the profile.
    Remove,
}

/// `patchwork env`.
pub(crate) async fn env(pw: &Patchwork, explicit: &Option<String>, args: Env) -> Result<()> {
    let Env {
        axis,
        value,
        reset,
        list,
        dry_run,
        unfit,
        no_replace,
        replace,
        no_backup,
        game_updated,
    } = args;
    let replace = parse_replacements(&replace)?;
    let (profile, loaded) = selected(pw, explicit)?;
    let unfit = match unfit {
        Unfit::Disable => ModAction::Disable,
        Unfit::Remove => ModAction::Remove,
    };
    let actions_for = |plan: &MigrationPlan| {
        let mut actions = plan.default_actions(&unfit);
        if no_replace {
            for action in actions.values_mut() {
                if matches!(action, ModAction::Replace { .. }) {
                    *action = unfit.clone();
                }
            }
        }
        actions
    };
    if game_updated {
        let Some(update) = pw.game_update(&profile)? else {
            println!(
                "{} hasn't updated since {} was deployed",
                pw.registry().game(&loaded.game)?.value.name,
                loaded.label()
            );
            return Ok(());
        };
        let picks = BTreeMap::new();
        let plan = pw.plan_migration(&profile, &picks).await?;
        let mut actions = actions_for(&plan);
        replace_by_hand(pw, &profile, &picks, &replace, &mut actions).await?;
        print_migration(pw, &loaded.game, &plan, &actions, dry_run, no_backup)?;
        if dry_run {
            return Ok(());
        }
        back_up(pw, &profile, &plan, no_backup)?;
        let lock = pw.migrate(&profile, &picks, &actions).await?;
        println!(
            "relocked {} mods for {}; deploy to use them",
            lock.mods.len(),
            update.to
        );
        return Ok(());
    }
    if let Some(axis) = axis.as_deref().filter(|_| list) {
        return list_env_values(pw, &profile, &loaded.game, axis).await;
    }
    if let Some(axis) = &axis
        && (reset || value.is_some())
    {
        let picks = BTreeMap::from([(axis.clone(), value.clone())]);
        let plan = pw.plan_migration(&profile, &picks).await?;
        let mut actions = actions_for(&plan);
        replace_by_hand(pw, &profile, &picks, &replace, &mut actions).await?;
        print_migration(pw, &loaded.game, &plan, &actions, dry_run, no_backup)?;
        if dry_run {
            return Ok(());
        }
        back_up(pw, &profile, &plan, no_backup)?;
        let lock = pw.migrate(&profile, &picks, &actions).await?;
        println!("relocked {} mods", lock.mods.len());
    }
    let loaded = pw.load_profile(&profile).unwrap_or(loaded);
    let registry = pw.registry();
    let game = &registry.game(&loaded.game)?.value;
    if game.env.is_empty() {
        println!("{} has nothing to pick", game.name);
    }
    let current = pw.env_current(&loaded)?;
    // what Auto would move to is only worth a lookup if something's on it
    let auto = match game.env.iter().any(|(id, _)| !loaded.env.contains_key(id)) {
        true => pw.env_auto(&profile).await.unwrap_or_default(),
        false => BTreeMap::new(),
    };
    for (id, def) in game.env.iter() {
        if axis.as_deref().is_some_and(|a| a != id) {
            continue;
        }
        let picked = match (loaded.env.get(id), current.get(id), auto.get(id)) {
            (Some(v), _, _) => v.clone(),
            (None, Some(now), Some(next)) if now != next => {
                format!("auto ({now}; {next} next time it's started)")
            }
            (None, Some(now), _) => format!("auto ({now})"),
            (None, None, Some(next)) => format!("auto ({next})"),
            (None, None, None) => "not picked".to_owned(),
        };
        println!("{} ({id}): {picked}", def.name);
        if !def.choices.is_empty() {
            println!("  choices: {}", def.choices.join(", "));
        }
    }
    if let Some(axis) = &axis
        && game.env.get(axis).is_none()
    {
        game.env.check(axis, "")?;
    }
    Ok(())
}

/// `--replace`'s `<mod>=<source>:<id>`s, as the mod and what replaces it.
fn parse_replacements(given: &[String]) -> Result<Vec<(String, String, String)>> {
    given
        .iter()
        .map(|r| {
            let parsed = r.rsplit_once('=').and_then(|(name, key)| {
                let (source, id) = key.split_once(':')?;
                Some((name.trim(), source.trim(), id.trim()))
            });
            match parsed {
                Some((name, source, id))
                    if !name.is_empty() && !source.is_empty() && !id.is_empty() =>
                {
                    Ok((name.to_owned(), source.to_owned(), id.to_owned()))
                }
                _ => bail!("`--replace {r}` isn't `<mod>=<source>:<id>`"),
            }
        })
        .collect()
}

/// Checks each of `replace` (from [`parse_replacements`]) fits what
/// `profile` would run on with `picks`, and sets `actions` to replace its
/// mod with it; one that doesn't fit stops the switch, saying why.
async fn replace_by_hand(
    pw: &Patchwork,
    profile: &ProfileRef,
    picks: &BTreeMap<String, Option<String>>,
    replace: &[(String, String, String)],
    actions: &mut BTreeMap<String, ModAction>,
) -> Result<()> {
    for (name, source, id) in replace {
        let found = Replacement {
            source: source.clone(),
            id: id.clone(),
            name: String::new(),
            version: None,
            url: None,
        };
        match pw.check_replacement(profile, picks, name, found).await? {
            ReplacementCheck::Fits(replacement) => {
                actions.insert(name.clone(), replacement.action());
            }
            ReplacementCheck::NoFit { problems } => {
                bail!(
                    "{source}:{id} can't replace {name}: {}",
                    problems.join("; ")
                )
            }
        }
    }
    Ok(())
}

/// `patchwork env <axis> --list`: what `axis` can be, with how many of the
/// profile's mods are ready for each, where that tells them apart.
async fn list_env_values(
    pw: &Patchwork,
    profile: &ProfileRef,
    game: &str,
    axis: &str,
) -> Result<()> {
    let values = match pw.env_values(profile, axis).await? {
        Some(values) => values,
        None => {
            let registry = pw.registry();
            let choices = registry
                .game(game)?
                .value
                .env
                .get(axis)
                .map(|def| def.choices.clone())
                .unwrap_or_default();
            if choices.is_empty() {
                println!("patchwork can't list what `{axis}` can be");
                return Ok(());
            }
            choices.into_iter().map(EnvValue::new).collect()
        }
    };
    let candidates = BTreeMap::from([(
        axis.to_owned(),
        values.iter().map(|v| v.value.clone()).collect(),
    )]);
    let readiness = match pw.env_readiness(profile, &candidates).await {
        Ok(mut found) => found.remove(axis).unwrap_or_default(),
        Err(e) => {
            eprintln!("can't tell which mods are ready: {e}");
            BTreeMap::new()
        }
    };
    // where every value has everything ready, it says nothing
    let telling = readiness.values().any(|r| r.ready < r.known());
    for v in values {
        let mut line = v.value.clone();
        if let Some(note) = &v.note {
            line.push_str(&format!(" ({note})"));
        }
        if let Some(r) = readiness.get(&v.value).filter(|r| telling && r.known() > 0) {
            line.push_str(&format!(" — {}/{} mods ready", r.ready, r.known()));
            if r.unknown > 0 {
                line.push_str(&format!(", {} can't be checked", r.unknown));
            }
        }
        println!("{line}");
    }
    Ok(())
}

/// Copies the folders `plan`'s notes offer to back up, unless `no_backup`.
fn back_up(
    pw: &Patchwork,
    profile: &ProfileRef,
    plan: &MigrationPlan,
    no_backup: bool,
) -> Result<()> {
    let folders = plan.backup();
    if no_backup || folders.is_empty() {
        return Ok(());
    }
    if let Some(dir) = pw.back_up_for_migration(profile, &folders)? {
        println!("backed up {} to {}", folders.join(", "), dir.display());
    }
    Ok(())
}

/// Prints what switching would do: what the profile runs on before and
/// after, what the game's extensions say about it, then each of its mods
/// that changes, with what's done to it (`actions`; with `dry_run`, what
/// would be).
fn print_migration(
    pw: &Patchwork,
    game: &str,
    plan: &MigrationPlan,
    actions: &BTreeMap<String, ModAction>,
    dry_run: bool,
    no_backup: bool,
) -> Result<()> {
    let registry = pw.registry();
    let defs = &registry.game(game)?.value.env;
    let unset = "not picked".to_owned();
    for (id, def) in defs.iter() {
        let (from, to) = (plan.from.get(id), plan.to.get(id));
        if from != to {
            let (from, to) = (from.unwrap_or(&unset), to.unwrap_or(&unset));
            println!("{}: {from} → {to}", def.name);
        }
    }
    if let Some(update) = &plan.game {
        println!("game version: {} → {} (updated)", update.from, update.to);
    }
    if !plan.changes_env() {
        println!("that's what the profile runs on already");
    }
    for note in &plan.notes {
        println!("note: {}", note.message);
    }
    let backup = plan.backup();
    if !backup.is_empty() {
        let folders = backup.join(", ");
        match (no_backup, dry_run) {
            (true, _) => println!("{folders} won't be backed up (--no-backup)"),
            (false, true) => println!("{folders} would be backed up first (--no-backup not to)"),
            (false, false) => {}
        }
    }
    let done = |name: &str| {
        let what = match (actions.get(name), dry_run) {
            (None, _) => return String::new(),
            (Some(ModAction::Replace { source, id, name }), dry_run) => {
                let verb = if dry_run {
                    "would be replaced"
                } else {
                    "replaced"
                };
                return format!(" ({verb} by {name}, {source}:{id})");
            }
            (Some(ModAction::Disable), true) => "would be turned off",
            (Some(ModAction::Disable), false) => "turned off",
            (Some(ModAction::Remove), true) => "would be removed",
            (Some(ModAction::Remove), false) => "removed",
            (Some(ModAction::Unpin), true) => "would be unpinned",
            (Some(ModAction::Unpin), false) => "unpinned",
        };
        format!(" ({what})")
    };
    let mut same = 0;
    for m in &plan.mods {
        let off = if m.enabled { "" } else { " (off)" };
        let from = m.from.as_deref().unwrap_or("?");
        match &m.outcome {
            MigrationOutcome::Same => same += 1,
            MigrationOutcome::Moves { to } => {
                println!(
                    "  {}{off}: {from} → {}",
                    m.name,
                    to.as_deref().unwrap_or("?")
                )
            }
            MigrationOutcome::NoFit { problems } => {
                println!("  {}{off}: nothing fits{}", m.name, done(&m.name));
                for p in problems {
                    println!("    {p}");
                }
            }
            MigrationOutcome::Pinned { version, latest } => match latest {
                Some(latest) => println!(
                    "  {}{off}: pinned to {version}, which doesn't fit; {latest} does{}",
                    m.name,
                    done(&m.name)
                ),
                None => println!(
                    "  {}{off}: pinned to {version}, which doesn't fit, and nothing else does{}",
                    m.name,
                    done(&m.name)
                ),
            },
            MigrationOutcome::Kept => println!(
                "  {}{off}: stays as it's locked (it's on another computer, so it can't be checked)",
                m.name
            ),
        }
    }
    let replaceable: Vec<&str> = plan
        .mods
        .iter()
        .filter(|m| m.replacement.is_some())
        .filter(|m| !matches!(actions.get(&m.name), Some(ModAction::Replace { .. })))
        .map(|m| m.name.as_str())
        .collect();
    if !replaceable.is_empty() {
        println!(
            "  {} could be replaced by a mod of the same name that fits (leave out --no-replace)",
            replaceable.join(", ")
        );
    }
    if same > 0 {
        println!("  {same} other mods stay as they are");
    }
    if !plan.added.is_empty() {
        println!("brings in {}", plan.added.join(", "));
    }
    if !plan.dropped.is_empty() {
        println!("no longer needs {}", plan.dropped.join(", "));
    }
    Ok(())
}

/// `patchwork instance`.
pub(crate) fn instance(
    pw: &Patchwork,
    explicit: &Option<String>,
    value: Option<bool>,
    reset: bool,
) -> Result<()> {
    let (profile, loaded) = selected(pw, explicit)?;
    if reset || value.is_some() {
        pw.set_instance(&profile, value)?;
    }
    let registry = pw.registry();
    let game = &registry.game(&loaded.game)?.value;
    match &game.instances {
        None => println!(
            "{} profiles are deployed to the game's folder; they can't have instances",
            game.name
        ),
        Some(_) if pw.uses_instance(&loaded)? => println!(
            "{} is deployed to its own instance, {}",
            loaded.label(),
            pw.instance_dir(&profile).display()
        ),
        Some(_) => println!("{} is deployed to the game's folder", loaded.label()),
    }
    Ok(())
}

/// What `patchwork starting-files` does besides showing them.
#[derive(Clone, Copy, clap::ValueEnum)]
pub(crate) enum StartingFilesAction {
    /// Copy them into the profile's instance where they're missing.
    Copy,
    /// Forget them; what's in the instance stays.
    Forget,
}

/// `patchwork starting-files`.
pub(crate) fn starting_files(
    pw: &Patchwork,
    explicit: &Option<String>,
    action: Option<StartingFilesAction>,
) -> Result<()> {
    let (profile, loaded) = selected(pw, explicit)?;
    match action {
        Some(StartingFilesAction::Copy) => {
            let copied = pw.copy_starting_files(&profile)?;
            println!(
                "copied {copied} starting file(s) into {}",
                pw.instance_dir(&profile).display()
            );
            return Ok(());
        }
        Some(StartingFilesAction::Forget) => {
            pw.set_starting_files(&profile, None)?;
            println!(
                "{} has no starting files now; what's in its instance stays",
                loaded.label()
            );
            return Ok(());
        }
        None => {}
    }
    match pw.starting_files(&profile)? {
        None => println!("{} has no starting files", loaded.label()),
        Some(files) => {
            match files.files {
                Some(count) => println!("{} has {count} starting file(s)", loaded.label()),
                None => println!(
                    "{}'s starting files are still on their way from another computer",
                    loaded.label()
                ),
            }
            if !files.instance {
                println!(
                    "they're only copied into an instance of its own, which it doesn't use here"
                );
            }
        }
    }
    Ok(())
}

/// `patchwork runner`.
pub(crate) fn runner(
    pw: &Patchwork,
    explicit: &Option<String>,
    key: Option<String>,
    value: Option<String>,
    reset: bool,
) -> Result<()> {
    let (profile, loaded) = selected(pw, explicit)?;
    let Some(runner) = pw.profile_runner(&profile)? else {
        bail!(
            "{} isn't started in an instance of its own by patchwork, so it uses the game's runner settings; see `patchwork game runners {}`",
            loaded.label(),
            loaded.game
        );
    };
    if let Some(key) = &key {
        let value = match (&value, reset) {
            (Some(text), _) => {
                let Some(setting) = runner.settings.iter().find(|s| s.spec.key == key) else {
                    let keys: Vec<_> = runner.settings.iter().map(|s| s.spec.key).collect();
                    bail!(
                        "the runner `{}` has no setting `{key}`; it has {}",
                        runner.id,
                        keys.join(", ")
                    );
                };
                Some(setting.spec.parse(text)?)
            }
            (None, true) => None,
            (None, false) => {
                let found = runner.settings.iter().find(|s| s.spec.key == key);
                let Some(setting) = found else {
                    bail!("the runner `{}` has no setting `{key}`", runner.id);
                };
                print_setting(setting);
                return Ok(());
            }
        };
        pw.set_profile_runner_setting(&profile, key, value)?;
        let runner = pw.profile_runner(&profile)?.context("it was just there")?;
        if let Some(setting) = runner.settings.iter().find(|s| s.spec.key == key) {
            print_setting(setting);
        }
        return Ok(());
    }
    println!("{} is started with {}", loaded.label(), runner.name);
    for setting in &runner.settings {
        print!("  ");
        print_setting(setting);
    }
    Ok(())
}
