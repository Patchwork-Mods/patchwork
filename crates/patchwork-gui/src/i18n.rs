//! The window's text in the user's language: the GUI's own Fluent files
//! (under `crates/patchwork-gui/locales/<language>/`), which `i18n.js`
//! formats, and the language setting. Core formats its own messages (see
//! `patchwork_core::i18n`), in the same language, set when the app starts.
//!
//! The window has its messages before anything else on it is drawn
//! (`i18n.js` waits for them), so changing the language reloads it.

use patchwork_core::i18n::{self, Catalog, Chain, DEFAULT, PSEUDO};
use serde::Serialize;
use tauri::State;

use crate::{App, CmdResult, msg};

/// The GUI's messages.
pub static GUI: Catalog = &[(DEFAULT, include_str!("../locales/en-US/gui.ftl"))];

/// The languages the window can be shown in: those it has text for, and
/// in debug builds [`PSEUDO`] too.
pub fn available() -> Vec<&'static str> {
    let mut langs = i18n::languages(GUI);
    if cfg!(debug_assertions) {
        langs.push(PSEUDO);
    }
    langs
}

/// Uses the language saved in `paths`, or the system's, for core's text,
/// as the window does for its own. For the app and its daemon, when they
/// start.
pub fn start(paths: &patchwork_core::paths::Paths) {
    i18n::use_saved(paths, &i18n::languages(GUI));
}

/// One of the GUI's Fluent files.
#[derive(Serialize)]
pub struct MessageFile {
    lang: String,
    ftl: &'static str,
}

/// The window's messages in the language in use.
#[derive(Serialize)]
pub struct Messages {
    /// The language they're in, for `<html lang>` and for formatting dates
    /// and numbers.
    lang: String,
    /// Whether it's [`PSEUDO`], which `i18n.js` makes strange itself.
    pseudo: bool,
    /// The files of each language to use, best first: a message comes from
    /// the first that has it.
    files: Vec<MessageFile>,
}

#[tauri::command]
pub fn messages() -> Messages {
    let Chain {
        languages, pseudo, ..
    } = i18n::current();
    let files = languages
        .iter()
        .flat_map(|lang| {
            GUI.iter()
                .filter(move |(l, _)| l == lang)
                .map(|(lang, ftl)| MessageFile {
                    lang: (*lang).to_owned(),
                    ftl,
                })
        })
        .collect();
    let lang = match pseudo {
        true => PSEUDO.to_owned(),
        false => languages
            .first()
            .cloned()
            .unwrap_or_else(|| DEFAULT.to_owned()),
    };
    Messages {
        lang,
        pseudo,
        files,
    }
}

/// The language setting, for Settings.
#[derive(Serialize)]
pub struct Languages {
    /// The language picked, or `None` to follow the system.
    picked: Option<String>,
    /// The language following the system comes to now.
    system: String,
    available: Vec<&'static str>,
}

#[tauri::command]
pub fn languages(app: State<'_, App>) -> CmdResult<Languages> {
    let available = available();
    let system = Chain::new(None, &available).languages.remove(0);
    Ok(Languages {
        picked: i18n::saved(app.pw.paths())?,
        system,
        available,
    })
}

/// Saves the language to use (`None` to follow the system) and uses it for
/// core's text. The window reloads itself to use it for its own.
#[tauri::command]
pub fn set_language(app: State<'_, App>, language: Option<String>) -> CmdResult<()> {
    let available = available();
    if let Some(tag) = &language
        && !available.contains(&tag.as_str())
    {
        return Err(msg(tr!("language-unavailable", tag = tag.as_str())));
    }
    i18n::save(app.pw.paths(), language.as_deref())?;
    i18n::set(&Chain::new(language.as_deref(), &available));
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn messages_parse() {
        assert_eq!(i18n::check(GUI), Vec::<String>::new());
    }

    /// Every id the window asks for, with `t("…")` in its scripts or
    /// `data-l10n-id="…"` in index.html (or `data-label="…"`, which names
    /// a field for autosave.js), is in the English file.
    #[test]
    fn window_messages_are_there() {
        let ids = i18n::ids(GUI);
        let ui = Path::new(env!("CARGO_MANIFEST_DIR")).join("ui");
        let mut missing = Vec::new();
        for entry in std::fs::read_dir(&ui).unwrap() {
            let path = entry.unwrap().path();
            let used = match path.extension().and_then(|e| e.to_str()) {
                Some("js") => ["t(", "\"data-l10n-id\": "].as_slice(),
                Some("html") => ["data-l10n-id=", "data-label="].as_slice(),
                _ => continue,
            };
            let source = std::fs::read_to_string(&path).unwrap();
            let mut used: Vec<&str> = used
                .iter()
                .flat_map(|call| i18n::used_ids(&source, call))
                .collect();
            if path.extension().is_some_and(|e| e == "js") {
                used.extend(picked_ids(&source));
            }
            for id in used {
                if !ids.iter().any(|i| i == id) {
                    missing.push(format!("{}: {id}", path.display()));
                }
            }
        }
        assert_eq!(missing, Vec::<String>::new(), "messages gui.ftl hasn't got");
    }

    #[test]
    fn finds_picked_ids() {
        let source = r#"
            status(t(on ? "a-on" : "a-off"));
            t(n ? (many ? "b-many" : "b-one") : "b-none", { n });
            t(
              redo ? "c-redo"
                : "c-undo",
            );
            t("plain", { x: y ? "not-an-id" : "nor-this" });
            set(x ? "not-t" : "no");
            t(`d-${kind}`);
            t(x === "compared" ? "e-yes" : "e-no");
        "#;
        assert_eq!(
            picked_ids(source),
            [
                "a-on", "a-off", "b-many", "b-one", "b-none", "c-redo", "c-undo", "e-yes", "e-no"
            ]
        );
    }

    /// The ids a script picks with `?:` in `t(…)`'s first argument, like
    /// `t(on ? "daemon-task-on" : "daemon-task-off")`: each string that
    /// begins one of its branches, nested ones too.
    fn picked_ids(source: &str) -> Vec<&str> {
        let mut ids = Vec::new();
        for (at, _) in source.match_indices("t(") {
            let before = source[..at].chars().next_back();
            if before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.' || c == '$') {
                continue;
            }
            let argument = &source[at + 2..];
            if argument.starts_with('"') {
                continue; // a plain id, which used_ids has
            }
            let (mut depth, mut last, mut branches) = (0usize, '(', false);
            let mut chars = argument.char_indices();
            let mut found = Vec::new();
            while let Some((i, c)) = chars.next() {
                match c {
                    '(' | '[' | '{' => depth += 1,
                    ')' | ']' | '}' if depth == 0 => break,
                    ')' | ']' | '}' => depth -= 1,
                    ',' | ';' if depth == 0 => break,
                    '?' if depth == 0 => branches = true,
                    '"' | '\'' | '`' => {
                        let end = argument[i + 1..]
                            .find(c)
                            .map_or(argument.len(), |e| i + 1 + e);
                        let starts_branch =
                            matches!(last, '?' | ':') || (depth == 0 && last == '(');
                        if c == '"' && starts_branch {
                            found.push(&argument[i + 1..end]);
                        }
                        while chars.next().is_some_and(|(j, _)| j < end) {}
                        last = c;
                        continue;
                    }
                    _ => {}
                }
                if !c.is_whitespace() {
                    last = c;
                }
            }
            if branches {
                ids.extend(found);
            }
        }
        ids
    }
}
