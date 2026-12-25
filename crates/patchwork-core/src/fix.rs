//! What the user can do about an error or an [`Issue`](crate::issue::Issue).
//!
//! An error that has something in the way of what was asked, rather than
//! something broken, says what that is with a [`Blocker`] (see
//! [`Error::blocker`](crate::Error::blocker)): a title, a detail, and the
//! [`Fix`]es that clear it. Each case is written once, here or where the
//! error is raised; the GUI shows each fix as a button and the CLI prints
//! [`Fix::command`].
//!
//! Every error that carries a blocker has to be raised before anything was
//! changed, since frontends try what failed again once it's cleared.

use std::path::PathBuf;

use serde::{Deserialize, Serialize, Serializer};

use crate::i18n::and_list;
use crate::source::VersionReq;
use crate::tr;

/// Something in the way, and what clears it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Blocker {
    /// What's in the way, short enough for a dialog's heading.
    pub title: String,
    /// Why it's in the way, and what the fixes do.
    pub detail: String,
    /// What clears it, the one to suggest first. Empty when nothing
    /// patchwork can do will: the user deals with it themselves (the detail
    /// says how) and tries again. Goes to frontends with each fix's `label`
    /// and `doing` alongside, for its button.
    #[serde(serialize_with = "labelled_all")]
    pub fixes: Vec<Fix>,
}

impl Blocker {
    /// A blocker cleared by `fix`.
    pub fn new(title: impl Into<String>, detail: impl Into<String>, fix: Fix) -> Self {
        Self::with_fixes(title, detail, vec![fix])
    }

    /// A blocker cleared by any of `fixes`, the first being the one to
    /// suggest.
    pub fn with_fixes(
        title: impl Into<String>,
        detail: impl Into<String>,
        fixes: Vec<Fix>,
    ) -> Self {
        Self {
            title: title.into(),
            detail: detail.into(),
            fixes,
        }
    }

    /// A blocker only the user can clear, outside patchwork, after which
    /// what failed can be tried again; `detail` says how.
    pub fn try_again(title: impl Into<String>, detail: impl Into<String>) -> Self {
        Self::with_fixes(title, detail, Vec::new())
    }

    /// The fix to suggest, if there is one.
    pub fn fix(&self) -> Option<&Fix> {
        self.fixes.first()
    }
}

/// A fix with its [`Fix::label`] and [`Fix::doing`] alongside, for
/// frontends that show it as a button. Reading it back as a [`Fix`] ignores
/// them.
#[derive(Serialize)]
struct Labelled<'a> {
    #[serde(flatten)]
    fix: &'a Fix,
    label: String,
    doing: String,
}

impl<'a> From<&'a Fix> for Labelled<'a> {
    fn from(fix: &'a Fix) -> Self {
        Labelled {
            fix,
            label: fix.label(),
            doing: fix.doing(),
        }
    }
}

/// Serializes a fix as [`Labelled`].
pub(crate) fn labelled<S: Serializer>(fix: &Option<Fix>, s: S) -> Result<S::Ok, S::Error> {
    fix.as_ref().map(Labelled::from).serialize(s)
}

/// Serializes fixes as [`Labelled`].
pub(crate) fn labelled_all<S: Serializer>(fixes: &[Fix], s: S) -> Result<S::Ok, S::Error> {
    s.collect_seq(fixes.iter().map(Labelled::from))
}

/// A profile a [`Fix`] is about, by id and by the name users know it by.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileName {
    /// Its [`ProfileRef`](crate::profile::ProfileRef).
    pub id: String,
    /// `<game>/<name>`.
    pub label: String,
}

/// A dependency the user says a mod goes without; see [`Fix::GoWithout`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LeftOut {
    /// `source:id` of the mod that lists it.
    pub key: String,
    /// `source:id` of the dependency, as the mod names it.
    pub dependency_key: String,
}

/// What going back to a deploy (a revert or a rollback) does with the
/// shared sets that have changed since.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SetsThen {
    /// Put them back as they were, for every profile that includes them.
    Restore,
    /// Copy them in as they were, as ordinary folders of the profile's own.
    Copy,
    /// Keep them as they are, going back for the rest.
    Keep,
}

impl SetsThen {
    /// As the CLI's `--sets` takes it.
    pub fn as_str(self) -> &'static str {
        match self {
            SetsThen::Restore => "restore",
            SetsThen::Copy => "copy",
            SetsThen::Keep => "keep",
        }
    }
}

/// The mod a [`Fix::AddNeeded`] would add, as it was found on one of the
/// game's sources.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NeededMatch {
    pub source: String,
    pub id: String,
    /// What it's called on its source.
    pub name: String,
    /// What the source is called, like Modrinth.
    pub source_name: String,
}

/// Something that clears a [`Blocker`] or deals with an issue. Fixes about
/// "the profile" are about the one the command that failed was working on;
/// the rest say what they're about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Fix {
    /// Lock the mods in `keys` (as `<source>:<id>`, named `names`) to the
    /// files they're downloaded as now; see
    /// [`Patchwork::accept_changed`](crate::Patchwork::accept_changed).
    AcceptChanged {
        keys: Vec<String>,
        names: Vec<String>,
    },
    /// Move the mods in `keys` (as `<source>:<id>`, named `names`) to their
    /// newest versions; see
    /// [`Patchwork::lock_updating`](crate::Patchwork::lock_updating).
    UpdateMods {
        keys: Vec<String>,
        names: Vec<String>,
    },
    /// Take the mods named `names` out of the profile.
    RemoveMods { names: Vec<String> },
    /// Turn off dependency `key` (`source:id`, named `name`), so it isn't
    /// deployed; see
    /// [`Patchwork::set_dependency_enabled`](crate::Patchwork::set_dependency_enabled).
    DisableDependency { key: String, name: String },
    /// Turn dependency `key` (`source:id`, named `name`) back on.
    EnableDependency { key: String, name: String },
    /// Take every file patchwork put in `game`'s folder back out, or in
    /// `instance`'s folder for a profile with an instance of its own.
    /// Frontends confirm it first, since it changes the game.
    Undeploy {
        game: String,
        instance: Option<ProfileName>,
    },
    /// Stop the game running in `game`'s folder, or in `instance`'s (see
    /// [`Patchwork::stop_game`](crate::Patchwork::stop_game)). Anything it
    /// hasn't saved is lost.
    StopGame {
        game: String,
        instance: Option<ProfileName>,
    },
    /// Undeploy like [`Fix::Undeploy`], then, once what it was for is done
    /// (a change to the game's folders, or to how its mods are linked),
    /// deploy `profile`, which was deployed there, again: the mods move
    /// over to the game's new folder, or are placed the new way.
    /// Applying it only undeploys; frontends try what it was for again,
    /// then deploy.
    Redeploy {
        game: String,
        instance: Option<ProfileName>,
        profile: ProfileName,
    },
    /// Deploy the profile again.
    Deploy,
    /// Move the profile's mods to versions that fit the version of the game
    /// installed now, which has updated since it was deployed, then deploy
    /// it; see [`Patchwork::game_update`](crate::Patchwork::game_update).
    /// Frontends show what that does first, and ask about mods with
    /// nothing that fits.
    Migrate,
    /// Use `path` as where `game` is installed.
    SetGamePath { game: String, path: PathBuf },
    /// Install what `game` needs in its folder before its mods work: its
    /// game setup `setup` (by hook id), which installs `name` (Everest,
    /// say), at `version` (as the profile picked it), or its newest if
    /// that's `None`; see
    /// [`Patchwork::set_up_game`](crate::Patchwork::set_up_game).
    SetUpGame {
        game: String,
        setup: String,
        name: String,
        version: Option<String>,
    },
    /// Open `url`, the website of `name` (a game setup like Everest, say),
    /// for the user to get it there themselves. Only a frontend can do
    /// this, and it changes nothing, so what it was for stays until they
    /// have.
    OpenPage { name: String, url: String },
    /// Ask the user where `game` is installed. Only a frontend can do this;
    /// it ends in [`Fix::SetGamePath`].
    ChooseGamePath { game: String },
    /// Make a Wine prefix for `game` (named `name`) at `path`, or in
    /// patchwork's own folder for it, and run it there; see
    /// [`Patchwork::make_prefix`](crate::Patchwork::make_prefix).
    MakePrefix {
        game: String,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<PathBuf>,
    },
    /// Run `game` in the Wine prefix at `path`, which is there already
    /// (Wine's own, `~/.wine`, say).
    SetPrefix { game: String, path: PathBuf },
    /// Ask the user which Wine prefix `game` runs in. Only a frontend can
    /// do this; it ends in [`Fix::SetPrefix`].
    ChoosePrefix { game: String },
    /// Lock the profile, downloading what it needs.
    Lock,
    /// Get local mods' files from another of the user's machines, which
    /// syncing does as soon as one that has them is online.
    Sync,
    /// Update patchwork itself.
    UpdatePatchwork,
    /// Open the profile's settings, to pick something it needs. Only a
    /// frontend can do this.
    ProfileSettings,
    /// Open Settings at `source`'s settings (its API key, say), named
    /// `name`, to fill in something it needs. Only a frontend can do this.
    SourceSettings { source: String, name: String },
    /// Sign in with one of extension `ext`'s kinds of account, to play
    /// `game` (its name); see [`crate::account`]. Only a frontend can do
    /// this, since the user has to.
    SignIn { ext: String, game: String },
    /// Save the profile's folder `folder` (by id, named `name`), which a
    /// friend changed, to the set it came from and include that again, so
    /// it's the same in every profile that has it; see
    /// [`Patchwork::use_folder_everywhere`](crate::Patchwork::use_folder_everywhere).
    UseEverywhere { folder: String, name: String },
    /// Keep the profile's folder `folder` (by id, named `name`), which a
    /// friend changed, as its own, leaving the set it came from as it is
    /// for the other profiles; see
    /// [`Patchwork::keep_folder_here`](crate::Patchwork::keep_folder_here).
    KeepHere { folder: String, name: String },
    /// Make the folder `folder` (by id, named `name`) of the profile
    /// `profile` (by id, `label` being its `<game>/<name>`) required
    /// again, so it can be in other profiles too; see
    /// [`Patchwork::set_folder_optional`](crate::Patchwork::set_folder_optional).
    /// It's often another profile's folder, so it says which.
    MakeRequired {
        profile: String,
        label: String,
        folder: String,
        name: String,
    },
    /// Go back to the profile's last deploy (`number` `None`) or deploy
    /// `number` of its history, doing as `sets` says with the shared sets
    /// that have changed since; see
    /// [`Patchwork::go_back`](crate::Patchwork::go_back). Frontends show
    /// the profile it's gone back to rather than trying again.
    GoBack { number: Option<u32>, sets: SetsThen },
    /// Call the synced profile by the name `name` someone suggested for
    /// it, in place of the person's own; see
    /// [`Patchwork::take_shared_name`](crate::Patchwork::take_shared_name).
    UseSharedName { name: String },
    /// Keep calling the synced profile `name`, the person's own name for
    /// it, over the one someone suggested; see
    /// [`Patchwork::keep_own_name`](crate::Patchwork::keep_own_name).
    KeepOwnName { name: String },
    /// Stop the profile including the set `set` (by id), which can't be
    /// found; see [`IssueKind::MissingSet`](crate::issue::IssueKind::MissingSet).
    ForgetSet { set: String },
    /// Have the daemon keep profiles up to date (see [`crate::keep`]) while
    /// neither the app nor the CLI is open: set it up to start when the
    /// user logs in if `install`, turn it on if `turn_on`, and turn on its
    /// task that does it if `enable`. Each says what's off now.
    KeepInBackground {
        install: bool,
        turn_on: bool,
        enable: bool,
    },
    /// Stop pointing out that mod `key` (named `name`) needs `req` of
    /// dependency `dependency_key` (named `dependency`), which is locked
    /// at `found`, because the user says it works with that; see
    /// [`Patchwork::set_accepted`](crate::Patchwork::set_accepted).
    AcceptRequirement {
        key: String,
        name: String,
        dependency_key: String,
        dependency: String,
        req: VersionReq,
        found: String,
    },
    /// Lock the mods in `left_out` without those dependencies, which their
    /// sources say they need but which have nothing for the profile, since
    /// the user says they're listed by mistake; `mods` are the names of
    /// the mods that list them. See
    /// [`Patchwork::set_without`](crate::Patchwork::set_without).
    GoWithout {
        left_out: Vec<LeftOut>,
        mods: Vec<String>,
    },
    /// Make what the game changed the profile's synced settings to here
    /// everyone's; see
    /// [`Patchwork::share_in_game`](crate::Patchwork::share_in_game).
    ShareInGame,
    /// Let deploying put the profile's values back over what the game
    /// changed its synced settings to here; see
    /// [`Patchwork::put_back_in_game`](crate::Patchwork::put_back_in_game).
    /// With `deploy`, frontends deploy the profile once it's applied;
    /// without, what it was for is a deploy, which does it.
    PutBack { deploy: bool },
    /// Look at settings someone sent over sync, received as `id`, and take
    /// the ones wanted; see
    /// [`Patchwork::received_sent`](crate::Patchwork::received_sent).
    LookAtSent { id: uuid::Uuid },
    /// Put away settings someone sent over sync, received as `id`, without
    /// taking any; see [`Patchwork::sent_done`](crate::Patchwork::sent_done).
    DismissSent { id: uuid::Uuid },
    /// Import the profile being imported over `profile` (`<game>/<name>`),
    /// the one already here with its name or id, updating it (see
    /// [`ImportOptions::replace`](crate::ImportOptions::replace)). Only
    /// the frontend that's importing can apply it, since it holds what's
    /// being imported.
    ImportReplacing { profile: String },
    /// Import the profile being imported as a new one called `name`, which
    /// isn't taken. Only the frontend that's importing can apply it.
    ImportAs { name: String },
    /// Move `paths` (as [`Dest`](crate::deploy::Dest)s are written, named
    /// `names`), mods in the game's mod folders that patchwork didn't put
    /// there, into the backups; see
    /// [`Patchwork::set_aside_strays`](crate::Patchwork::set_aside_strays).
    SetAsideStrays {
        paths: Vec<String>,
        names: Vec<String>,
    },
    /// Leave `paths` (named `names`) where they are and stop pointing them
    /// out; see [`Patchwork::keep_strays`](crate::Patchwork::keep_strays).
    KeepStrays {
        paths: Vec<String>,
        names: Vec<String>,
    },
    /// Find the mod the game knows as `id` (a Minecraft mod's `modId`),
    /// which the profile's mods `mods` (by name) need, on the game's
    /// sources, and add it to them as a dependency; see
    /// [`Patchwork::add_needed`](crate::Patchwork::add_needed). `found` is
    /// what it was found as already, if it's been looked for (see
    /// [`Patchwork::look_for_needed`](crate::Patchwork::look_for_needed)),
    /// so the button can say what it adds.
    AddNeeded {
        id: String,
        mods: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        found: Option<NeededMatch>,
    },
    /// Search the game's sources for `text`, to pick a mod to add. Only a
    /// frontend can do this.
    SearchMods { text: String },
    /// Say that the profile's mods `mods` (by name) don't need the mod the
    /// game knows as `id`, though their files say they do (the game comes
    /// with it, say, or another mod provides it), so it isn't pointed out
    /// for them again; see
    /// [`Patchwork::set_not_needed`](crate::Patchwork::set_not_needed).
    NotNeeded { id: String, mods: Vec<String> },
}

impl Fix {
    /// What a button that applies it says, in the language in use.
    pub fn label(&self) -> String {
        match self {
            Fix::AcceptChanged { names, .. } => {
                tr!("fix-accept-changed", count = names.len())
            }
            Fix::UpdateMods { .. } => tr!("fix-update-mods"),
            Fix::RemoveMods { names } => match names.as_slice() {
                [name] => tr!("fix-remove-mod", name = name.as_str()),
                _ => tr!("fix-remove-mods", count = names.len()),
            },
            Fix::DisableDependency { name, .. } => {
                tr!("fix-disable-dependency", name = name.as_str())
            }
            Fix::EnableDependency { name, .. } => {
                tr!("fix-enable-dependency", name = name.as_str())
            }
            Fix::Undeploy { .. } => tr!("fix-undeploy"),
            Fix::StopGame { .. } => tr!("fix-stop-game"),
            Fix::Redeploy { .. } => tr!("fix-redeploy"),
            Fix::Deploy => tr!("fix-deploy"),
            Fix::Migrate => tr!("fix-migrate"),
            Fix::SetGamePath { .. } => tr!("fix-set-game-path"),
            Fix::ChooseGamePath { .. } => tr!("fix-choose-game-path"),
            Fix::OpenPage { name, .. } => tr!("fix-open-page", name = name.as_str()),
            Fix::MakePrefix { path: None, .. } => tr!("fix-make-prefix"),
            Fix::MakePrefix { path: Some(_), .. } => tr!("fix-make-prefix-there"),
            Fix::SetPrefix { path, .. } => {
                tr!("fix-set-prefix", path = path.display().to_string())
            }
            Fix::ChoosePrefix { .. } => tr!("fix-choose-prefix"),
            Fix::SetUpGame { name, version, .. } => tr!(
                "fix-set-up-game",
                name = name.as_str(),
                version = version.as_deref().unwrap_or("none")
            ),
            Fix::Lock => tr!("fix-lock"),
            Fix::Sync => tr!("fix-sync"),
            Fix::UpdatePatchwork => tr!("fix-update-patchwork"),
            Fix::ProfileSettings => tr!("fix-profile-settings"),
            Fix::SourceSettings { .. } => tr!("fix-source-settings"),
            Fix::SignIn { .. } => tr!("fix-sign-in"),
            Fix::UseEverywhere { .. } => tr!("fix-use-everywhere"),
            Fix::KeepHere { .. } => tr!("fix-keep-here"),
            Fix::MakeRequired { name, .. } => tr!("fix-make-required", name = name.as_str()),
            Fix::GoBack { sets, .. } => match sets {
                SetsThen::Restore => tr!("fix-go-back-restore"),
                SetsThen::Copy => tr!("fix-go-back-copy"),
                SetsThen::Keep => tr!("fix-go-back-keep"),
            },
            Fix::ForgetSet { .. } => tr!("fix-forget-set"),
            Fix::UseSharedName { name } => tr!("fix-use-shared-name", name = name.as_str()),
            Fix::KeepOwnName { name } => tr!("fix-keep-own-name", name = name.as_str()),
            Fix::KeepInBackground { .. } => tr!("fix-keep-in-background"),
            Fix::AcceptRequirement { found, .. } => {
                tr!("fix-accept-requirement", version = found.as_str())
            }
            Fix::GoWithout { left_out, .. } => tr!("fix-go-without", count = left_out.len()),
            Fix::ShareInGame => tr!("fix-share-in-game"),
            Fix::PutBack { .. } => tr!("fix-put-back"),
            Fix::LookAtSent { .. } => tr!("fix-look-at-sent"),
            Fix::DismissSent { .. } => tr!("fix-dismiss-sent"),
            Fix::ImportReplacing { profile } => {
                tr!("fix-import-replacing", profile = profile_name(profile))
            }
            Fix::ImportAs { name } => tr!("fix-import-as", name = name.as_str()),
            Fix::SetAsideStrays { names, .. } => {
                tr!("fix-set-aside-strays", count = names.len())
            }
            Fix::KeepStrays { names, .. } => tr!("fix-keep-strays", count = names.len()),
            Fix::AddNeeded {
                found: Some(found), ..
            } => tr!(
                "fix-add-found",
                name = found.name.as_str(),
                source = found.source_name.as_str()
            ),
            Fix::AddNeeded { id, .. } => tr!("fix-add-needed", id = id.as_str()),
            Fix::SearchMods { text } => tr!("fix-search-mods", text = text.as_str()),
            Fix::NotNeeded { .. } => tr!("fix-not-needed"),
        }
    }

    /// What to say while it runs, in the language in use.
    pub fn doing(&self) -> String {
        match self {
            Fix::AcceptChanged { names, .. } => {
                tr!("fix-accept-changed-doing", names = and_list(names))
            }
            Fix::UpdateMods { names, .. } => tr!("fix-update-mods-doing", names = and_list(names)),
            Fix::RemoveMods { names } => tr!("fix-remove-mods-doing", names = and_list(names)),
            Fix::DisableDependency { name, .. } => {
                tr!("fix-disable-dependency-doing", name = name.as_str())
            }
            Fix::EnableDependency { name, .. } => {
                tr!("fix-enable-dependency-doing", name = name.as_str())
            }
            Fix::Undeploy { .. } | Fix::Redeploy { .. } => tr!("fix-undeploy-doing"),
            Fix::StopGame { .. } => tr!("fix-stop-game-doing"),
            Fix::Deploy => tr!("fix-deploy-doing"),
            Fix::Migrate => tr!("fix-migrate-doing"),
            Fix::SetGamePath { .. } | Fix::ChooseGamePath { .. } => {
                tr!("fix-set-game-path-doing")
            }
            Fix::OpenPage { name, .. } => tr!("fix-open-page-doing", name = name.as_str()),
            Fix::MakePrefix { name, .. } => tr!("fix-make-prefix-doing", game = name.as_str()),
            Fix::SetPrefix { .. } | Fix::ChoosePrefix { .. } => tr!("fix-set-prefix-doing"),
            Fix::SetUpGame { name, version, .. } => tr!(
                "fix-set-up-game-doing",
                name = name.as_str(),
                version = version.as_deref().unwrap_or("none")
            ),
            Fix::Lock => tr!("fix-lock-doing"),
            Fix::Sync => tr!("fix-sync-doing"),
            Fix::UpdatePatchwork => tr!("fix-update-patchwork-doing"),
            Fix::ProfileSettings => tr!("fix-profile-settings-doing"),
            Fix::SourceSettings { .. } => tr!("fix-source-settings-doing"),
            Fix::SignIn { .. } => tr!("fix-sign-in-doing"),
            Fix::UseEverywhere { name, .. } => {
                tr!("fix-use-everywhere-doing", name = name.as_str())
            }
            Fix::KeepHere { name, .. } => tr!("fix-keep-here-doing", name = name.as_str()),
            Fix::MakeRequired { name, .. } => tr!("fix-make-required-doing", name = name.as_str()),
            Fix::GoBack { number: None, .. } => tr!("fix-revert-doing"),
            Fix::GoBack { .. } => tr!("fix-rollback-doing"),
            Fix::ForgetSet { .. } => tr!("fix-forget-set-doing"),
            Fix::UseSharedName { name } => {
                tr!("fix-use-shared-name-doing", name = name.as_str())
            }
            Fix::KeepOwnName { name } => tr!("fix-keep-own-name-doing", name = name.as_str()),
            Fix::KeepInBackground { .. } => tr!("fix-keep-in-background-doing"),
            Fix::AcceptRequirement {
                name, dependency, ..
            } => tr!(
                "fix-accept-requirement-doing",
                name = name.as_str(),
                dependency = dependency.as_str()
            ),
            Fix::GoWithout { mods, .. } => tr!("fix-go-without-doing", mods = and_list(mods)),
            Fix::ShareInGame => tr!("fix-share-in-game-doing"),
            Fix::PutBack { .. } => tr!("fix-put-back-doing"),
            Fix::LookAtSent { .. } => tr!("fix-look-at-sent-doing"),
            Fix::DismissSent { .. } => tr!("fix-dismiss-sent-doing"),
            Fix::ImportReplacing { profile } => {
                tr!(
                    "fix-import-replacing-doing",
                    profile = profile_name(profile)
                )
            }
            Fix::ImportAs { name } => tr!("fix-import-as-doing", name = name.as_str()),
            Fix::SetAsideStrays { names, .. } => {
                tr!("fix-set-aside-strays-doing", names = and_list(names))
            }
            Fix::KeepStrays { names, .. } => {
                tr!("fix-keep-strays-doing", names = and_list(names))
            }
            Fix::AddNeeded {
                found: Some(found), ..
            } => tr!("fix-add-found-doing", name = found.name.as_str()),
            Fix::AddNeeded { id, .. } => tr!("fix-add-needed-doing", id = id.as_str()),
            Fix::SearchMods { text } => tr!("fix-search-mods-doing", text = text.as_str()),
            Fix::NotNeeded { id, mods } => tr!(
                "fix-not-needed-doing",
                id = id.as_str(),
                mods = and_list(mods),
                count = mods.len()
            ),
        }
    }

    /// The CLI command that does the same, run on `profile` (as given to
    /// `--profile`; `None` for the current one).
    pub fn command(&self, profile: Option<&str>) -> String {
        let on = |rest: String| match profile {
            Some(p) => format!("patchwork --profile {p} {rest}"),
            None => format!("patchwork {rest}"),
        };
        match self {
            Fix::AcceptChanged { keys, .. } => {
                let accepts: Vec<_> = keys.iter().map(|k| format!("--accept {k}")).collect();
                on(format!("lock {}", accepts.join(" ")))
            }
            Fix::UpdateMods { keys, .. } => {
                let updates: Vec<_> = keys.iter().map(|k| format!("--update-mod {k}")).collect();
                on(format!("lock {}", updates.join(" ")))
            }
            Fix::RemoveMods { names } => {
                let removes: Vec<_> = names
                    .iter()
                    .map(|n| on(format!("remove {}", quoted(n))))
                    .collect();
                removes.join(" && ")
            }
            Fix::DisableDependency { key, .. } => on(format!("disable {key}")),
            Fix::EnableDependency { key, .. } => on(format!("enable {key}")),
            // the CLI doesn't try again for the user, so deploying after is
            // theirs to do, as with Undeploy
            Fix::Undeploy {
                instance: Some(p), ..
            }
            | Fix::Redeploy {
                instance: Some(p), ..
            } => format!("patchwork --profile {} undeploy", p.label),
            Fix::Undeploy { game, .. } | Fix::Redeploy { game, .. } => {
                format!("patchwork undeploy {game}")
            }
            Fix::StopGame {
                instance: Some(p), ..
            } => format!("patchwork --profile {} stop", p.label),
            Fix::StopGame { game, .. } => format!("patchwork stop {game}"),
            Fix::Deploy => on("deploy".to_owned()),
            Fix::Migrate => format!(
                "{} && {}",
                on("env --game-updated".to_owned()),
                on("deploy".to_owned())
            ),
            Fix::SetGamePath { game, path } => {
                format!("patchwork game set-path {game} {}", path.display())
            }
            Fix::ChooseGamePath { game } => format!("patchwork game set-path {game} <dir>"),
            Fix::OpenPage { url, .. } => {
                let open = match std::env::consts::OS {
                    "windows" => "start",
                    "macos" => "open",
                    _ => "xdg-open",
                };
                format!("{open} {url}")
            }
            Fix::MakePrefix { game, path, .. } => match path {
                Some(path) => format!(
                    "patchwork game make-prefix {game} {}",
                    quoted(&path.display().to_string())
                ),
                None => format!("patchwork game make-prefix {game}"),
            },
            Fix::SetPrefix { game, path } => format!(
                "patchwork game set {game} prefix {}",
                quoted(&path.display().to_string())
            ),
            Fix::ChoosePrefix { game } => format!("patchwork game set {game} prefix <dir>"),
            Fix::SetUpGame {
                game,
                setup,
                version,
                ..
            } => match version {
                Some(version) => format!(
                    "patchwork game setup {game} --install --setup {setup} --version {version}"
                ),
                None => format!("patchwork game setup {game} --install --setup {setup}"),
            },
            Fix::Lock => on("lock".to_owned()),
            Fix::Sync => "patchwork sync".to_owned(),
            Fix::UpdatePatchwork => "patchwork self-update".to_owned(),
            Fix::ProfileSettings => on("env".to_owned()),
            Fix::SourceSettings { source, .. } => {
                format!("patchwork config set {source}.api_key <key>")
            }
            Fix::SignIn { ext, .. } => format!("patchwork account add {ext}"),
            Fix::UseEverywhere { name, .. } => on(format!("folder everywhere {}", quoted(name))),
            Fix::KeepHere { name, .. } => on(format!("folder keep {}", quoted(name))),
            Fix::MakeRequired { label, name, .. } => format!(
                "patchwork --profile {} folder required {}",
                quoted(label),
                quoted(name)
            ),
            Fix::GoBack { number, sets } => {
                let number = number.map(|n| format!(" {n}")).unwrap_or_default();
                on(format!("rollback{number} --sets {}", sets.as_str()))
            }
            Fix::ForgetSet { set } => on(format!("set unlink {set}")),
            // renaming it to either name settles it
            Fix::UseSharedName { name } | Fix::KeepOwnName { name } => format!(
                "patchwork profile rename {} {}",
                profile.unwrap_or("<profile>"),
                quoted(name)
            ),
            Fix::AcceptRequirement {
                key,
                dependency_key,
                ..
            } => on(format!("accept {key} {dependency_key}")),
            Fix::GoWithout { left_out, .. } => left_out
                .iter()
                .map(|l| on(format!("without {} {}", l.key, l.dependency_key)))
                .collect::<Vec<_>>()
                .join(" && "),
            Fix::ShareInGame => on("settings --share-in-game".to_owned()),
            Fix::PutBack { .. } => on("deploy --put-back".to_owned()),
            Fix::LookAtSent { id } => on(format!("settings --take-sent {id} --dry-run")),
            Fix::DismissSent { id } => on(format!("settings --dismiss-sent {id}")),
            Fix::ImportReplacing { .. } => "patchwork profile import <input> --replace".to_owned(),
            Fix::ImportAs { name } => {
                format!("patchwork profile import <input> --name {}", quoted(name))
            }
            Fix::SetAsideStrays { paths, .. } => {
                let paths: Vec<_> = paths.iter().map(|p| quoted(p)).collect();
                on(format!("strays --set-aside {}", paths.join(" ")))
            }
            Fix::KeepStrays { paths, .. } => {
                let paths: Vec<_> = paths.iter().map(|p| quoted(p)).collect();
                on(format!("strays --keep {}", paths.join(" ")))
            }
            Fix::AddNeeded { id, .. } => on(format!("add --needed {}", quoted(id))),
            Fix::SearchMods { text } => on(format!("search {}", quoted(text))),
            Fix::NotNeeded { id, .. } => on(format!("not-needed {}", quoted(id))),
            Fix::KeepInBackground {
                install,
                turn_on,
                enable,
            } => {
                let steps: Vec<_> = [
                    (*install, "patchwork daemon install"),
                    (*turn_on, "patchwork daemon on"),
                    (*enable, "patchwork daemon enable autodeploy"),
                ]
                .into_iter()
                .filter_map(|(off, step)| off.then_some(step))
                .collect();
                if steps.is_empty() {
                    "patchwork daemon start".to_owned()
                } else {
                    steps.join(" && ")
                }
            }
        }
    }
}

/// The name part of a profile's `<game>/<name>`.
fn profile_name(label: &str) -> &str {
    label.split_once('/').map_or(label, |(_, name)| name)
}

/// `arg` as one shell word.
fn quoted(arg: &str) -> String {
    if !arg.is_empty()
        && arg
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.:/+@".contains(c))
    {
        arg.to_owned()
    } else {
        format!("'{}'", arg.replace('\'', r"'\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixes_go_to_frontends_tagged_by_type() {
        let fix = Fix::SetGamePath {
            game: "g".to_owned(),
            path: "/games/g".into(),
        };
        let value = serde_json::to_value(&fix).unwrap();
        assert_eq!(value["type"], "setGamePath");
        assert_eq!(value["path"], "/games/g");
        assert_eq!(serde_json::from_value::<Fix>(value).unwrap(), fix);
        let undeploy = Fix::Undeploy {
            game: "g".to_owned(),
            instance: None,
        };
        assert_eq!(serde_json::to_value(&undeploy).unwrap()["type"], "undeploy");
    }

    #[test]
    fn commands_run_on_the_profile_given() {
        let accept = Fix::AcceptChanged {
            keys: vec!["nexus:1".to_owned()],
            names: vec!["A".to_owned()],
        };
        assert_eq!(accept.command(None), "patchwork lock --accept nexus:1");
        assert_eq!(
            accept.command(Some("g/p")),
            "patchwork --profile g/p lock --accept nexus:1"
        );
        let undeploy = Fix::Undeploy {
            game: "g".to_owned(),
            instance: None,
        };
        assert_eq!(undeploy.command(Some("g/p")), "patchwork undeploy g");
        let remove = Fix::RemoveMods {
            names: vec!["A".to_owned(), "It's B".to_owned()],
        };
        assert_eq!(
            remove.command(None),
            r"patchwork remove A && patchwork remove 'It'\''s B'"
        );
        let background = Fix::KeepInBackground {
            install: true,
            turn_on: false,
            enable: true,
        };
        assert_eq!(
            background.command(Some("g/p")),
            "patchwork daemon install && patchwork daemon enable autodeploy"
        );
    }

    #[test]
    fn blockers_go_to_frontends_with_labelled_fixes() {
        let blocker = Blocker::new("t", "d", Fix::Lock);
        let value = serde_json::to_value(&blocker).unwrap();
        assert_eq!(value["fixes"][0]["type"], "lock");
        assert_eq!(value["fixes"][0]["label"], "Download");
        assert_eq!(serde_json::from_value::<Blocker>(value).unwrap(), blocker);
        let retry = serde_json::to_value(Blocker::try_again("t", "d")).unwrap();
        assert_eq!(retry["fixes"], serde_json::json!([]));
    }
}
