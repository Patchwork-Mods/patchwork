//! Problems with a profile that are worth showing the user. Every check
//! reports through [`Issue`], so a frontend can show them all in one place
//! without knowing about each kind.

use serde::Serialize;

use crate::check::Problem;
use crate::compat::GameVersions;
use crate::deploy::{Dest, Drift};
use crate::environment::GameEnv;
use crate::fix::Fix;
use crate::i18n::{and_list_more, or_list};
use crate::lock::UnmetRequirement;
use crate::source::VersionReq;
use crate::tr;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Issue {
    pub severity: Severity,
    /// The profile's mods it's about, by name. Empty for issues with the
    /// whole profile.
    pub mods: Vec<String>,
    /// Says what's wrong in a sentence, for frontends that don't know the
    /// kind.
    pub message: String,
    pub kind: IssueKind,
    /// What deals with it, if something does. Goes to frontends with its
    /// `label` and `doing` alongside, for a button.
    #[serde(
        serialize_with = "crate::fix::labelled",
        skip_serializing_if = "Option::is_none"
    )]
    pub fix: Option<Fix>,
    /// Other things that deal with it, if there's a choice, sent the same
    /// way as `fix`.
    #[serde(
        serialize_with = "crate::fix::labelled_all",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub other_fixes: Vec<Fix>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Severity {
    /// Something to look at when there's time, which changes nothing about
    /// deploying, like settings someone sent.
    Notice,
    /// Deploying still works, but something might not.
    Warning,
    /// Deploying won't work until it's dealt with.
    Error,
}

/// The details of an [`Issue`], for frontends that want to do more than
/// show its message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum IssueKind {
    /// See [`UnmetRequirement`].
    #[serde(rename_all = "camelCase")]
    UnmetRequirement {
        dependency: String,
        needs: VersionReq,
        found: String,
        pinned: bool,
    },
    /// The game install isn't what it was when the profile was deployed,
    /// most likely because the game updated.
    GameChanged { from: GameEnv, to: GameEnv },
    /// Files patchwork deployed aren't there any more, or something else is
    /// in their place, most likely because the game updated. Deploying
    /// puts them back.
    FilesChanged { missing: usize, changed: usize },
    /// A mod says it doesn't work with the installed version of the game.
    IncompatibleGame {
        version: String,
        supports: GameVersions,
    },
    /// A mod says it doesn't work with what the profile picks for one of
    /// the game's `[env]` axes, such as its mod loader.
    IncompatibleEnv {
        axis: String,
        value: String,
        supports: Vec<String>,
    },
    /// One of `mods` says it doesn't work with the other, `with` (by
    /// name), or with the version of it the profile has.
    IncompatibleMod { with: String },
    /// A dependency the user turned off, which the profile's mods need.
    DependencyOff { dependency: String },
    /// The game turns on an extension (see [`crate::ext`]) this build of
    /// patchwork doesn't have, so whatever it adds is missing.
    MissingExtension { id: String },
    /// The game's `[ext.<extension>]` turns off something the extension
    /// doesn't have, most likely a typo.
    UnknownHook { ext: String, name: String },
    /// Something wrong with one of the game's ordered lists (see
    /// [`crate::list`]) as the profile has it, like an item that comes
    /// before one it needs.
    List { id: String },
    /// A locked mod downloads as a different file now, at the same version;
    /// see [`crate::Error::ArtifactChanged`]. Until the new file's taken,
    /// it can't be deployed.
    ArtifactChanged { key: String },
    /// Local mods added on another machine whose files haven't been synced
    /// here yet.
    OnAnotherPc,
    /// Locked mods that couldn't be downloaded in the background because
    /// something was in the way, like a source's missing API key. `title`
    /// is the [`Blocker`](crate::fix::Blocker)'s; downloading them again
    /// shows the whole of it, with what clears it.
    DownloadBlocked { title: String },
    /// The profile is kept up to date (see [`crate::keep`]), but the last
    /// try was held back by something the user has to decide, or a deploy
    /// that failed partway. `title` and `detail` say what, as a
    /// [`Blocker`](crate::fix::Blocker) would.
    KeepUpToDate { title: String, detail: String },
    /// The profile is kept up to date with its mods updated (see
    /// [`crate::keep`]), but the mod `key` couldn't be updated (to `to`,
    /// if its versions could be fetched), so it was left as it was while
    /// the rest went ahead.
    UpdateSkipped { key: String, to: Option<String> },
    /// The profile is kept up to date (see [`crate::keep`]), but only while
    /// patchwork's open, since the daemon that does it the rest of the
    /// time isn't set up to start (`reason` `notInstalled`), is off
    /// (`off`), or has the task turned off (`taskOff`).
    NotInBackground { reason: String },
    /// The profile includes a shared set that isn't on this machine:
    /// removed, or the profile came from another one.
    MissingSet { set: String },
    /// Mods in the game's mod folders that patchwork didn't put there
    /// (`paths`, as [`Dest`]s are written), which the game loads with the
    /// profile's; see [`crate::deploy::strays`].
    StrayMods { paths: Vec<String> },
    /// Someone the profile's synced with suggested calling it `name`,
    /// which the person can take or not; see
    /// [`Naming`](crate::profile::Naming).
    NameSuggested { name: String },
    /// Someone the profile's synced with changed one of its linked folders
    /// (`folder`, by id, named `name`), so it's the profile's own folder
    /// for now, while the set it came from is as it was in the other
    /// `profiles` that include it. `added`, `removed` and `changed` are
    /// the mods that differ from the set's, by name.
    FolderChanged {
        folder: String,
        name: String,
        profiles: Vec<String>,
        added: Vec<String>,
        removed: Vec<String>,
        changed: Vec<String>,
    },
    /// Something the game needs installed into its folder, its game
    /// setup `setup` (by hook id), which installs `name`, isn't there; see
    /// [`crate::game_setup`]. It can't be deployed until it is.
    GameSetupMissing { setup: String, name: String },
    /// The game's folder has version `installed` of its game setup `setup`
    /// (by hook id), which installs `name`, but the profile picks
    /// `wanted`. It can't be deployed until that's installed instead.
    GameSetupVersion {
        setup: String,
        name: String,
        installed: String,
        wanted: String,
    },
    /// The game changed `count` of the profile's synced settings on this
    /// computer (see [`Patchwork::changed_in_game`]), which the next
    /// deploy puts back.
    ///
    /// [`Patchwork::changed_in_game`]: crate::Patchwork::changed_in_game
    SyncedInGame { count: usize },
    /// Someone sent `count` settings over sync (see
    /// [`Patchwork::received_sent`]), received as `id`; `suggestion` if
    /// it's a follower suggesting them for everyone.
    ///
    /// [`Patchwork::received_sent`]: crate::Patchwork::received_sent
    SentSettings {
        id: uuid::Uuid,
        count: usize,
        suggestion: bool,
    },
    /// What an extension's [`Check`](crate::check::Check) found.
    Check {
        /// The check's id, `<extension>.<check>`.
        id: String,
        /// The id of the list it's about, if it's about one.
        list: Option<String>,
    },
}

impl From<UnmetRequirement> for Issue {
    fn from(unmet: UnmetRequirement) -> Self {
        let fix = Fix::AcceptRequirement {
            key: unmet.key.clone(),
            name: unmet.name.clone(),
            dependency_key: unmet.dependency_key.clone(),
            dependency: unmet.dependency.clone(),
            req: unmet.req.clone(),
            found: unmet.found.clone(),
        };
        Issue {
            severity: Severity::Warning,
            mods: vec![unmet.name.clone()],
            message: unmet.to_string(),
            kind: IssueKind::UnmetRequirement {
                dependency: unmet.dependency,
                needs: unmet.req,
                found: unmet.found,
                pinned: unmet.pinned,
            },
            other_fixes: Vec::new(),
            fix: Some(fix),
        }
    }
}

impl Issue {
    pub fn incompatible_game(
        name: &str,
        game: &str,
        version: &str,
        supports: GameVersions,
    ) -> Self {
        Issue {
            severity: Severity::Warning,
            mods: vec![name.to_owned()],
            message: tr!(
                "issue-incompatible-game",
                name = name,
                game = game,
                supports = supports.to_string(),
                version = version
            ),
            kind: IssueKind::IncompatibleGame {
                version: version.to_owned(),
                supports,
            },
            other_fixes: Vec::new(),
            fix: None,
        }
    }

    /// `axis_name` is what the game definition calls `axis`.
    pub fn incompatible_env(
        name: &str,
        axis: &str,
        axis_name: &str,
        value: &str,
        supports: &[String],
    ) -> Self {
        Issue {
            severity: Severity::Warning,
            mods: vec![name.to_owned()],
            message: tr!(
                "issue-incompatible-env",
                name = name,
                axis = axis_name,
                supports = or_list(supports),
                value = value
            ),
            kind: IssueKind::IncompatibleEnv {
                axis: axis.to_owned(),
                value: value.to_owned(),
                supports: supports.to_vec(),
            },
            other_fixes: Vec::new(),
            fix: None,
        }
    }

    /// `name` says it doesn't work with `with`, or with its `version` if
    /// it only names some. Each comes with the profile mods that bring it
    /// in, for a dependency (none for one of the profile's own). `fixes`
    /// are the ways out, first one first.
    pub fn incompatible_mod(
        (name, name_by): (&str, &[String]),
        (with, with_by): (&str, &[String]),
        version: Option<&str>,
        mut fixes: Vec<Fix>,
    ) -> Self {
        let fix = (!fixes.is_empty()).then(|| fixes.remove(0));
        // "none" picks the variant without "(needed by …)"
        let by = |mods: &[String]| match mods {
            [] => "none".to_owned(),
            mods => and_list_more(mods, 3),
        };
        let (name_by, with_by) = (by(name_by), by(with_by));
        Issue {
            severity: Severity::Warning,
            mods: vec![name.to_owned(), with.to_owned()],
            message: match version {
                Some(version) => tr!(
                    "issue-incompatible-mod-version",
                    name = name,
                    name_by = name_by,
                    with = with,
                    with_by = with_by,
                    version = version
                ),
                None => tr!(
                    "issue-incompatible-mod",
                    name = name,
                    name_by = name_by,
                    with = with,
                    with_by = with_by
                ),
            },
            kind: IssueKind::IncompatibleMod {
                with: with.to_owned(),
            },
            fix,
            other_fixes: fixes,
        }
    }

    /// Dependency `key` (named `name`) is turned off, though `by` (the
    /// profile's mods that bring it in) need it.
    pub fn dependency_off(key: &str, name: &str, by: &[String]) -> Self {
        Issue {
            severity: Severity::Notice,
            mods: vec![name.to_owned()],
            message: tr!(
                "issue-dependency-off",
                name = name,
                mods = and_list_more(by, 3),
                count = by.len()
            ),
            kind: IssueKind::DependencyOff {
                dependency: name.to_owned(),
            },
            fix: Some(Fix::EnableDependency {
                key: key.to_owned(),
                name: name.to_owned(),
            }),
            other_fixes: Vec::new(),
        }
    }

    pub fn missing_extension(game: &str, id: &str) -> Self {
        Issue {
            severity: Severity::Warning,
            mods: Vec::new(),
            message: tr!("issue-missing-extension", game = game, id = id),
            kind: IssueKind::MissingExtension { id: id.to_owned() },
            other_fixes: Vec::new(),
            fix: Some(Fix::UpdatePatchwork),
        }
    }

    pub fn unknown_hook(game: &str, ext: &str, name: &str) -> Self {
        Issue {
            severity: Severity::Warning,
            mods: Vec::new(),
            message: tr!("issue-unknown-hook", game = game, ext = ext, name = name),
            kind: IssueKind::UnknownHook {
                ext: ext.to_owned(),
                name: name.to_owned(),
            },
            other_fixes: Vec::new(),
            fix: None,
        }
    }

    /// A problem with list `id`.
    pub fn list(id: &str, problem: Problem) -> Self {
        Issue {
            severity: problem.severity,
            mods: problem.mods,
            message: problem.message,
            kind: IssueKind::List { id: id.to_owned() },
            other_fixes: Vec::new(),
            fix: None,
        }
    }

    /// A problem check `id` of extension `ext` found.
    pub fn check(ext: &str, id: &str, problem: Problem) -> Self {
        Issue {
            severity: problem.severity,
            mods: problem.mods,
            message: problem.message,
            kind: IssueKind::Check {
                id: id.to_owned(),
                list: problem.list.map(|name| crate::ext::hook_id(ext, &name)),
            },
            other_fixes: Vec::new(),
            fix: None,
        }
    }

    pub fn artifact_changed(changed: &crate::error::ArtifactChanged) -> Self {
        let name = &changed.name;
        Issue {
            severity: Severity::Error,
            mods: vec![name.clone()],
            message: tr!("issue-artifact-changed", name = name.as_str()),
            kind: IssueKind::ArtifactChanged {
                key: changed.key.clone(),
            },
            other_fixes: Vec::new(),
            fix: Some(Fix::AcceptChanged {
                keys: vec![changed.key.clone()],
                names: vec![name.clone()],
            }),
        }
    }

    /// `names` are local mods whose files are on another machine.
    pub fn on_another_pc(names: Vec<String>) -> Self {
        let message = match names.as_slice() {
            [name] => tr!("issue-on-another-pc-one", name = name.as_str()),
            _ => tr!("issue-on-another-pc", count = names.len()),
        };
        Issue {
            severity: Severity::Error,
            mods: names,
            message,
            kind: IssueKind::OnAnotherPc,
            other_fixes: Vec::new(),
            fix: Some(Fix::Sync),
        }
    }

    /// `names` are locked mods that couldn't be downloaded because of
    /// `blocker`. Their fix is downloading them again, from the
    /// frontend, which then shows `blocker` with its own fixes and tries
    /// again once one's applied.
    pub fn download_blocked(blocker: &crate::fix::Blocker, names: Vec<String>) -> Self {
        let title = blocker.title.as_str();
        let message = match names.as_slice() {
            [name] => tr!(
                "issue-download-blocked-one",
                name = name.as_str(),
                title = title
            ),
            _ => tr!("issue-download-blocked", count = names.len(), title = title),
        };
        Issue {
            severity: Severity::Error,
            mods: names,
            message,
            kind: IssueKind::DownloadBlocked {
                title: blocker.title.clone(),
            },
            other_fixes: Vec::new(),
            fix: Some(Fix::Lock),
        }
    }

    /// `game`'s game setup `setup` (by hook id), which installs `name`,
    /// isn't in its folder.
    pub fn game_setup_missing(game: &str, setup: &str, name: &str) -> Self {
        Issue {
            severity: Severity::Error,
            mods: Vec::new(),
            message: tr!("issue-game-setup-missing", game = game, name = name),
            kind: IssueKind::GameSetupMissing {
                setup: setup.to_owned(),
                name: name.to_owned(),
            },
            other_fixes: Vec::new(),
            fix: None,
        }
    }

    /// `game`'s folder has version `installed` of its game setup `setup`
    /// (by hook id), which installs `name`, but the profile picks `wanted`.
    pub fn game_setup_version(
        game: &str,
        setup: &str,
        name: &str,
        installed: &str,
        wanted: &str,
    ) -> Self {
        Issue {
            severity: Severity::Error,
            mods: Vec::new(),
            message: tr!(
                "issue-game-setup-wrong-version",
                game = game,
                name = name,
                installed = installed,
                wanted = wanted
            ),
            kind: IssueKind::GameSetupVersion {
                setup: setup.to_owned(),
                name: name.to_owned(),
                installed: installed.to_owned(),
                wanted: wanted.to_owned(),
            },
            other_fixes: Vec::new(),
            fix: None,
        }
    }

    /// `game` isn't what it was when the profile was deployed. If its
    /// version changed, and isn't one the profile picks, moving its mods
    /// to versions that fit it (`migrate`) comes before just deploying.
    pub fn game_changed(game: &str, from: GameEnv, to: GameEnv, migrate: bool) -> Self {
        let (fix, other_fixes) = match migrate {
            true => (Fix::Migrate, vec![Fix::Deploy]),
            false => (Fix::Deploy, Vec::new()),
        };
        Issue {
            severity: Severity::Warning,
            mods: Vec::new(),
            message: match migrate {
                true => tr!(
                    "issue-game-updated",
                    game = game,
                    from = from.to_string(),
                    to = to.to_string()
                ),
                false => tr!(
                    "issue-game-changed",
                    game = game,
                    from = from.to_string(),
                    to = to.to_string()
                ),
            },
            kind: IssueKind::GameChanged { from, to },
            other_fixes,
            fix: Some(fix),
        }
    }

    pub fn files_changed(drifted: &[(Dest, Drift)]) -> Self {
        let missing = drifted.iter().filter(|(_, d)| *d == Drift::Missing).count();
        let changed = drifted.len() - missing;
        Issue {
            severity: Severity::Warning,
            mods: Vec::new(),
            message: tr!("issue-files-changed", missing = missing, changed = changed),
            kind: IssueKind::FilesChanged { missing, changed },
            other_fixes: Vec::new(),
            fix: Some(Fix::Deploy),
        }
    }

    /// `strays` in game `game`'s (its name's) mod folders; see
    /// [`IssueKind::StrayMods`].
    pub fn stray_mods(game: &str, strays: &[Dest]) -> Self {
        let names = crate::patchwork::stray_names(strays);
        let mut fixes = crate::patchwork::strays_fixes(strays).into_iter();
        Issue {
            severity: Severity::Warning,
            mods: Vec::new(),
            message: tr!(
                "strays",
                count = strays.len(),
                names = and_list_more(&names, 3),
                game = game
            ),
            kind: IssueKind::StrayMods {
                paths: strays.iter().map(Dest::to_string).collect(),
            },
            fix: fixes.next(),
            other_fixes: fixes.collect(),
        }
    }
}
