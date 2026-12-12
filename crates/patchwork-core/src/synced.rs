//! Settings kept in sync: in a synced profile, settings that everyone has
//! the profile's value for, whatever their own is.
//!
//! Each setting in a synced profile's config files is either **synced** or
//! the person's own ("yours", the default). A synced setting's value is
//! the profile's (its [`Profile::config`]), and the personal layer's value
//! for it is left out when the profile is loaded (see
//! [`crate::set::merge_config`]), though it's kept, so it comes back if the
//! setting stops being synced. Syncing a setting pins the value it has
//! into the profile's own settings (see
//! [`Patchwork::sync_settings`](crate::Patchwork::sync_settings)).
//!
//! What's synced is kept as rules ([`SyncRule`]) over a whole file, a
//! group or a setting, each with exceptions under it, so settings a mod
//! update adds to a synced file are covered, and syncing a shader pack
//! doesn't take a rule for each of its settings:
//!
//! ```toml
//! [[synced]]
//! file = "config:BepInEx/config/ProperSave.cfg"
//! except = [{ group = "Main", setting = "AutoLoad" }]
//!
//! [[synced]]
//! file = "config:config/sodium-options.json"
//! group = "quality"
//! setting = "render_distance"
//! ```
//!
//! A setting is synced when the most specific rule or exception that
//! covers it says so (an exception, where one's as specific as a rule).
//! [`sync`] and [`stop`] keep them so that doesn't come up. Files are
//! matched ignoring case, as [`same_dest`] does.
//!
//! [`Profile::config`]: crate::profile::Profile::config

use serde::{Deserialize, Serialize};

use crate::config::{Edits, FileEdits, same_dest};
use crate::deploy::Dest;

/// A place in a config file: the whole file (no group), a group, or one
/// setting in a group.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Spot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Only with a group.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setting: Option<String>,
}

impl Spot {
    /// The whole file.
    pub fn file() -> Self {
        Self::default()
    }

    pub fn group(group: impl Into<String>) -> Self {
        Self {
            group: Some(group.into()),
            setting: None,
        }
    }

    pub fn setting(group: impl Into<String>, setting: impl Into<String>) -> Self {
        Self {
            group: Some(group.into()),
            setting: Some(setting.into()),
        }
    }

    /// How specific it is: 0 for the file, 1 for a group, 2 for a setting.
    pub fn depth(&self) -> u8 {
        match (&self.group, &self.setting) {
            (None, _) => 0,
            (Some(_), None) => 1,
            (Some(_), Some(_)) => 2,
        }
    }

    /// Whether `other` is this place or inside it.
    pub fn covers(&self, other: &Spot) -> bool {
        match (&self.group, &self.setting) {
            (None, _) => true,
            (Some(g), None) => other.group.as_ref() == Some(g),
            (Some(g), Some(s)) => {
                other.group.as_ref() == Some(g) && other.setting.as_ref() == Some(s)
            }
        }
    }

    /// Whether it's well formed: a setting only within a group.
    fn is_valid(&self) -> bool {
        self.group.is_some() || self.setting.is_none()
    }
}

/// That everything at one place in a config file is synced, except what's
/// at the places in `except`; see the [module docs](self).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncRule {
    /// Where the file is deployed, as [`Profile::config`]'s keys are.
    ///
    /// [`Profile::config`]: crate::profile::Profile::config
    pub file: Dest,
    #[serde(flatten)]
    pub at: Spot,
    /// Places inside `at` that aren't synced.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub except: Vec<Spot>,
}

impl SyncRule {
    pub fn new(file: Dest, at: Spot) -> Self {
        Self {
            file,
            at,
            except: Vec::new(),
        }
    }
}

/// Whether the place `at` in the file deployed to `file` is synced by
/// `rules`: what the most specific rule or exception covering it says.
pub fn is_synced(rules: &[SyncRule], file: &Dest, at: &Spot) -> bool {
    // (depth, synced); an exception wins a tie, so false sorts after
    let mut best: Option<(u8, bool)> = None;
    let mut consider = |depth: u8, synced: bool| {
        let better = match best {
            None => true,
            Some((d, s)) => depth > d || (depth == d && s && !synced),
        };
        if better {
            best = Some((depth, synced));
        }
    };
    for rule in rules_for(rules, file) {
        if !rule.at.covers(at) {
            continue;
        }
        consider(rule.at.depth(), true);
        for except in rule.except.iter().filter(|e| e.covers(at)) {
            consider(except.depth(), false);
        }
    }
    best.is_some_and(|(_, synced)| synced)
}

/// Whether the setting `id` in `group` of `file` is synced.
pub fn is_setting_synced(rules: &[SyncRule], file: &Dest, group: &str, id: &str) -> bool {
    is_synced(rules, file, &Spot::setting(group, id))
}

/// The rules for the file deployed to `file`.
pub fn rules_for<'a>(rules: &'a [SyncRule], file: &'a Dest) -> impl Iterator<Item = &'a SyncRule> {
    rules.iter().filter(move |r| same_dest(&r.file, file))
}

/// Syncs everything at `at` in `file`: rules and exceptions inside it go,
/// as they're covered now, and a rule for it is added unless one over it
/// already covers it.
pub fn sync(rules: &mut Vec<SyncRule>, file: &Dest, at: &Spot) {
    debug_assert!(at.is_valid());
    rules.retain(|r| !(same_dest(&r.file, file) && at.covers(&r.at) && r.at != *at));
    for rule in rules.iter_mut().filter(|r| same_dest(&r.file, file)) {
        rule.except.retain(|e| !at.covers(e));
    }
    if !is_synced(rules, file, at) {
        rules.push(SyncRule::new(file.clone(), at.clone()));
    }
}

/// Stops syncing everything at `at` in `file`: rules at it or inside it
/// go, and so do exceptions inside it, and if a rule over it still covers
/// it, that rule gets an exception for it.
pub fn stop(rules: &mut Vec<SyncRule>, file: &Dest, at: &Spot) {
    debug_assert!(at.is_valid());
    rules.retain(|r| !(same_dest(&r.file, file) && at.covers(&r.at)));
    for rule in rules.iter_mut().filter(|r| same_dest(&r.file, file)) {
        rule.except.retain(|e| !at.covers(e));
    }
    if is_synced(rules, file, at)
        && let Some(rule) = rules
            .iter_mut()
            .filter(|r| same_dest(&r.file, file) && r.at.covers(at))
            .max_by_key(|r| r.at.depth())
    {
        rule.except.push(at.clone());
    }
}

/// The settings in `edits` that `rules` sync (`synced`), or those they
/// don't (`!synced`).
pub fn filter(rules: &[SyncRule], edits: &FileEdits, synced: bool) -> FileEdits {
    let mut out = FileEdits::new();
    for (path, file) in edits {
        let kept = filter_file(rules, path, file, synced);
        if !kept.is_empty() {
            out.insert(path.clone(), kept);
        }
    }
    out
}

/// The settings in `edits`, of the file deployed to `file`, that `rules`
/// sync (`synced`), or those they don't (`!synced`).
pub fn filter_file(rules: &[SyncRule], file: &Dest, edits: &Edits, synced: bool) -> Edits {
    let mut out = Edits::new();
    if rules_for(rules, file).next().is_none() {
        if !synced {
            out = edits.clone();
        }
        return out;
    }
    for (group, values) in edits {
        for (id, value) in values {
            if is_setting_synced(rules, file, group, id) == synced {
                out.entry(group.clone())
                    .or_default()
                    .insert(id.clone(), value.clone());
            }
        }
    }
    out
}

/// The places in `edits` that `rules` sync: the settings they have that
/// are synced.
pub fn synced_in(rules: &[SyncRule], file: &Dest, edits: &Edits) -> Vec<Spot> {
    let mut found = Vec::new();
    for (group, values) in filter_file(rules, file, edits, true) {
        for id in values.into_keys() {
            found.push(Spot::setting(group.clone(), id));
        }
    }
    found
}

/// The rules for each file, by its spelling in the first rule for it, for
/// syncing a file's rules as one entry.
pub fn by_file(rules: &[SyncRule]) -> Vec<(Dest, Vec<SyncRule>)> {
    let mut files: Vec<(Dest, Vec<SyncRule>)> = Vec::new();
    for rule in rules {
        match files.iter_mut().find(|(f, _)| same_dest(f, &rule.file)) {
            Some((_, list)) => list.push(rule.clone()),
            None => files.push((rule.file.clone(), vec![rule.clone()])),
        }
    }
    files
}

/// Drops rules that are malformed (a setting without a group) or whose
/// exceptions aren't inside them, as a hand edit could leave them.
pub fn tidy(rules: &mut Vec<SyncRule>) {
    rules.retain(|r| r.at.is_valid());
    for rule in rules.iter_mut() {
        let at = rule.at.clone();
        rule.except
            .retain(|e| e.is_valid() && at.covers(e) && *e != at);
        rule.except.sort();
        rule.except.dedup();
    }
    let mut seen: Vec<(Dest, Spot)> = Vec::new();
    rules.retain(|r| {
        let dup = seen
            .iter()
            .any(|(f, at)| same_dest(f, &r.file) && *at == r.at);
        if !dup {
            seen.push((r.file.clone(), r.at.clone()));
        }
        !dup
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::options::Value;

    fn file() -> Dest {
        "config:BepInEx/config/ProperSave.cfg".parse().unwrap()
    }

    fn other_case() -> Dest {
        "config:bepinex/config/propersave.cfg".parse().unwrap()
    }

    #[test]
    fn the_most_specific_rule_or_exception_wins() {
        let mut rules = Vec::new();
        let f = file();
        let auto = Spot::setting("Main", "AutoLoad");
        let start = Spot::setting("Main", "SaveOnStart");
        assert!(!is_synced(&rules, &f, &auto));

        sync(&mut rules, &f, &Spot::file());
        assert!(is_synced(&rules, &f, &auto));
        // matched ignoring case
        assert!(is_synced(&rules, &other_case(), &start));

        stop(&mut rules, &f, &auto);
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].except, std::slice::from_ref(&auto));
        assert!(!is_synced(&rules, &f, &auto));
        assert!(is_synced(&rules, &f, &start));

        // a group with an exception in it, then a setting in that
        stop(&mut rules, &f, &Spot::group("Main"));
        assert_eq!(rules[0].except, [Spot::group("Main")]);
        assert!(!is_synced(&rules, &f, &start));
        sync(&mut rules, &f, &start);
        assert!(is_synced(&rules, &f, &start));
        assert!(!is_synced(&rules, &f, &auto));
        assert!(is_synced(&rules, &f, &Spot::setting("Other", "X")));

        // syncing the whole file again takes the exceptions and the
        // rules inside it away
        sync(&mut rules, &f, &Spot::file());
        assert_eq!(rules, [SyncRule::new(f.clone(), Spot::file())]);

        // and stopping it takes everything
        sync(&mut rules, &f, &start);
        assert_eq!(rules.len(), 1, "already covered");
        stop(&mut rules, &other_case(), &Spot::file());
        assert!(rules.is_empty());
    }

    #[test]
    fn filtering_splits_edits_by_whether_theyre_synced() {
        let f = file();
        let mut rules = Vec::new();
        sync(&mut rules, &f, &Spot::group("Main"));
        stop(&mut rules, &f, &Spot::setting("Main", "AutoLoad"));
        let mut edits = Edits::new();
        let main = edits.entry("Main".into()).or_default();
        main.insert("AutoLoad".into(), Value::Bool(true));
        main.insert("SaveOnStart".into(), Value::Bool(true));
        edits
            .entry("Other".into())
            .or_default()
            .insert("X".into(), Value::Int(1));
        let all = FileEdits::from([(other_case(), edits)]);

        let synced = filter(&rules, &all, true);
        let kept = &synced[&other_case()];
        assert_eq!(kept.len(), 1);
        assert_eq!(kept["Main"].keys().collect::<Vec<_>>(), ["SaveOnStart"]);
        let not = filter(&rules, &all, false);
        let kept = &not[&other_case()];
        assert_eq!(kept["Main"].keys().collect::<Vec<_>>(), ["AutoLoad"]);
        assert!(kept.contains_key("Other"));
        assert_eq!(
            synced_in(&rules, &f, &all[&other_case()]),
            [Spot::setting("Main", "SaveOnStart")]
        );
    }

    #[test]
    fn rules_read_back_as_written() {
        let f = file();
        let mut rules = Vec::new();
        sync(&mut rules, &f, &Spot::file());
        stop(&mut rules, &f, &Spot::setting("Main", "AutoLoad"));
        let sodium: Dest = "config:config/sodium-options.json".parse().unwrap();
        sync(
            &mut rules,
            &sodium,
            &Spot::setting("quality", "render_distance"),
        );

        #[derive(Serialize, Deserialize)]
        struct Holder {
            synced: Vec<SyncRule>,
        }
        let text = toml::to_string(&Holder {
            synced: rules.clone(),
        })
        .unwrap();
        assert!(text.contains("[[synced]]"), "{text}");
        assert!(text.contains(r#"setting = "render_distance""#), "{text}");
        let back: Holder = toml::from_str(&text).unwrap();
        assert_eq!(back.synced, rules);
    }

    #[test]
    fn tidying_drops_what_a_hand_edit_got_wrong() {
        let f = file();
        let mut rules = vec![
            SyncRule {
                file: f.clone(),
                at: Spot {
                    group: None,
                    setting: Some("x".into()),
                },
                except: Vec::new(),
            },
            SyncRule {
                file: f.clone(),
                at: Spot::group("Main"),
                except: vec![Spot::group("Other"), Spot::setting("Main", "A")],
            },
            SyncRule::new(other_case(), Spot::group("Main")),
        ];
        tidy(&mut rules);
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].except, [Spot::setting("Main", "A")]);
    }
}
