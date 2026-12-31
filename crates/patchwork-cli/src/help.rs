//! How `patchwork help` looks: its colours, the top-level commands sorted
//! into groups, and the examples under a command's help.
//!
//! Colours go through clap, which leaves them out when the output isn't a
//! terminal or `NO_COLOR` is set, so they're safe in what's written here too.

use std::fmt::Write;

use clap::builder::styling::{AnsiColor, Effects, Style, Styles};

const HEADER: Style = AnsiColor::Yellow.on_default().effects(Effects::BOLD);
const LITERAL: Style = AnsiColor::Cyan.on_default().effects(Effects::BOLD);
const COMMENT: Style = Style::new().effects(Effects::DIMMED);

pub(crate) const STYLES: Styles = Styles::styled()
    .header(HEADER)
    .usage(HEADER)
    .literal(LITERAL)
    .placeholder(AnsiColor::Cyan.on_default())
    .valid(AnsiColor::Green.on_default().effects(Effects::BOLD))
    .invalid(AnsiColor::Yellow.on_default().effects(Effects::BOLD))
    .error(AnsiColor::Red.on_default().effects(Effects::BOLD))
    .context(COMMENT);

/// The top-level commands, in the groups `patchwork help` lists them in.
/// Every command is in exactly one (see the test below).
pub(crate) const GROUPS: &[(&str, &[&str])] = &[
    (
        "Getting started",
        &[
            "status", "game", "profile", "search", "add", "deploy", "launch",
        ],
    ),
    (
        "Mods",
        &[
            "list",
            "remove",
            "enable",
            "disable",
            "folder",
            "set",
            "edit",
            "kind",
            "follow",
            "unfollow",
            "changelog",
        ],
    ),
    (
        "Versions and updates",
        &[
            "lock", "versions", "pin", "unpin", "channel", "supports", "history", "rollback",
        ],
    ),
    (
        "Dependencies",
        &[
            "deps",
            "soft-deps",
            "ignore",
            "accept",
            "without",
            "not-needed",
            "replace",
        ],
    ),
    (
        "Load order",
        &["move", "priority", "sort", "conflicts", "order"],
    ),
    ("Mod options and config files", &["options", "settings"]),
    (
        "The game",
        &[
            "env",
            "instance",
            "provision",
            "runner",
            "starting-files",
            "stop",
            "undeploy",
            "strays",
            "action",
            "tool",
            "capture",
        ],
    ),
    (
        "Downloads and accounts",
        &["config", "account", "provide", "link"],
    ),
    ("Sharing and background sync", &["sync", "daemon"]),
    (
        "Patchwork itself",
        &["extension", "data", "self-update", "help"],
    ),
];

/// The commands `patchwork -h` lists: [`GROUPS`]' first, then the ones
/// used most once a profile's set up. `--help` lists every one.
pub(crate) const SHORT: &[(&str, &[&str])] = &[
    GROUPS[0],
    (
        "Day to day",
        &[
            "list", "remove", "enable", "disable", "lock", "deps", "undeploy", "sync",
        ],
    ),
];

/// Sets `command` up to list its subcommands by group in its help: those in
/// [`SHORT`] for `-h`, all of [`GROUPS`] for `--help` and `patchwork help`.
pub(crate) fn grouped(command: clap::Command) -> clap::Command {
    let total = command
        .get_subcommands()
        .filter(|c| !c.is_hide_set())
        .count();
    let short = format!(
        // the line break goes before the colour: clap's wrapping doesn't
        // start counting again at a break that ends a coloured run
        "{}\nAll {total} commands: {LITERAL}patchwork --help{LITERAL:#}\n",
        list_groups(&command, SHORT)
    );
    let long = list_groups(&command, GROUPS);
    let template = format!(
        "{{about-with-newline}}\n\
         {{usage-heading}} {{usage}}\n\n\
         {{before-help}}\
         {HEADER}Options:{HEADER:#}\n{{options}}{{after-help}}"
    );
    command
        .before_help(short)
        .before_long_help(long)
        .help_template(template)
}

/// `groups`' commands under their titles, each with its summary.
fn list_groups(command: &clap::Command, groups: &[(&str, &[&str])]) -> String {
    let width = groups
        .iter()
        .flat_map(|(_, names)| names.iter().map(|n| n.len()))
        .max()
        .unwrap_or(0);
    let mut text = String::new();
    for (i, (title, names)) in groups.iter().enumerate() {
        if i > 0 {
            text.push('\n');
        }
        let _ = writeln!(text, "{HEADER}{title}:{HEADER:#}");
        for name in *names {
            // clap adds `help` itself, after this
            let about = match command.find_subcommand(name) {
                Some(c) => c.get_about().map(|a| a.to_string()).unwrap_or_default(),
                None => "Show the help for a command".to_owned(),
            };
            let _ = writeln!(text, "  {LITERAL}{name:width$}{LITERAL:#}  {about}");
        }
    }
    text
}

/// A list under a command's help, like the keys a setting can have.
pub(crate) fn list(title: &str, items: &[(&str, &str)]) -> String {
    let width = items.iter().map(|(name, _)| name.len()).max().unwrap_or(0);
    let mut text = format!("{HEADER}{title}:{HEADER:#}");
    for (name, about) in items {
        let _ = write!(text, "\n  {LITERAL}{name:width$}{LITERAL:#}  {about}");
    }
    text
}

/// The examples under a command's help: what each does, then the command.
/// An example with nothing said about it goes on with the one before.
pub(crate) fn examples(examples: &[(&str, &str)]) -> String {
    let mut text = format!("{HEADER}Examples:{HEADER:#}");
    for (what, command) in examples {
        if !what.is_empty() {
            let _ = write!(text, "\n  {COMMENT}# {what}{COMMENT:#}");
        }
        let _ = write!(text, "\n  {LITERAL}{command}{LITERAL:#}");
    }
    text
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::{GROUPS, SHORT};

    #[test]
    fn every_command_is_in_one_group() {
        let command = crate::Cli::command();
        let grouped: Vec<&str> = GROUPS
            .iter()
            .flat_map(|(_, names)| *names)
            .copied()
            .collect();
        for sub in command.get_subcommands().filter(|c| !c.is_hide_set()) {
            let name = sub.get_name();
            let count = grouped.iter().filter(|n| **n == name).count();
            assert_eq!(count, 1, "`{name}` is in {count} of help.rs's GROUPS");
        }
        for name in grouped {
            assert!(
                name == "help" || command.find_subcommand(name).is_some(),
                "help.rs's GROUPS lists `{name}`, which isn't a command"
            );
        }
    }

    #[test]
    fn short_help_lists_commands_from_groups() {
        let command = crate::Cli::command();
        for name in SHORT.iter().flat_map(|(_, names)| *names) {
            assert!(
                command.find_subcommand(name).is_some(),
                "help.rs's SHORT lists `{name}`, which isn't a command"
            );
        }
    }

    #[test]
    fn help_is_valid() {
        crate::Cli::command().debug_assert();
    }
}
