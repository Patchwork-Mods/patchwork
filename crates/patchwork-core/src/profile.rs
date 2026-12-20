use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::compat::GameVersions;
use crate::config::Edits;
use crate::deploy::Dest;
use crate::edits::ModEdits;
use crate::ext::ExtTables;
use crate::hash::ContentHash;
use crate::list::ListEntry;
use crate::source::VersionReq;
use crate::synced::SyncRule;
use crate::versions::Channel;
use crate::{Error, tr};

/// Schema 2 added `id` and `name`; profiles used to be identified by their
/// directory, `<game>/<name>`. Schema 3 moved the plugin load order
/// (`[[plugin]]`) and mods' FOMOD picks (`[[mod.fomod]]`) into extensions'
/// state, so builds that would drop extensions' state don't open profiles
/// that have it. Schema 4 added `[[include]]`s of shared sets; a profile
/// that doesn't include one is still saved as 3 (see [`Profile::saved_schema`]).
/// Schema 5 added optional folders ([`Folder::optional`]), whose mods are
/// stored off and turned on by each person's opt-ins, which older builds
/// would publish for everyone; a profile with none is saved as before.
/// Schema 6 added starting files ([`Profile::starting_files`]), which older
/// builds would drop when they saved it; a profile without is saved as
/// before. Schema 7 added synced settings ([`Profile::synced`]), which
/// older builds would let each person's own settings win over; a profile
/// without is saved as before.
pub const PROFILE_SCHEMA: u32 = 7;

/// The schema a profile with starting files, but no synced settings, is
/// saved as.
pub const SCHEMA_WITHOUT_SYNCED: u32 = 6;

/// The schema a profile with optional folders, but no starting files, is
/// saved as.
pub const SCHEMA_WITHOUT_STARTING_FILES: u32 = 5;

/// The schema a profile that includes sets, but has no optional folders,
/// is saved as.
pub const SCHEMA_WITHOUT_OPTIONAL: u32 = 4;

/// The schema a profile with no includes is saved as, so builds from
/// before sets still open it.
pub const SCHEMA_WITHOUT_INCLUDES: u32 = 3;

/// Where schema 2's plugin load order went: the Bethesda extension's
/// `plugins` list.
pub const LEGACY_PLUGINS: (&str, &str) = ("bethesda", "plugins");

/// Where schema 2's FOMOD picks went: the `fomod` extension's state for
/// the mod, as `picks`.
pub const LEGACY_FOMOD: (&str, &str) = ("fomod", "picks");

/// What the user wants installed for a game. Meant to be readable and
/// hand-editable; the exact versions that were resolved live in the lockfile.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(from = "ProfileFile")]
pub struct Profile {
    pub schema: u32,
    /// Stays the same wherever the profile goes, so it can be recognized
    /// when it's shared even if it's been renamed.
    pub id: Uuid,
    pub game: String,
    pub name: String,
    /// Mods with any of these tags (matched ignoring case) are tucked away
    /// at the bottom of a frontend's mod list. It's only about how the list
    /// is shown: hidden mods are still installed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden_tags: Vec<String>,
    /// When there are any, only mods with one of these tags (matched
    /// ignoring case) stay in the main list, and the rest are tucked away
    /// like hidden ones. A mod with a hidden tag is tucked away even if it
    /// has one of these too. Only about how the list is shown, like
    /// `hidden_tags`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shown_tags: Vec<String>,
    /// What the profile picks for the game's `[env]` axes (see
    /// [`crate::game::EnvDefs`]), like `loader = "fabric"`. Axes left out
    /// get the game's default.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    /// The least stable versions its mods move to on their own, unless a
    /// mod says otherwise ([`ProfileMod::channel`]). See
    /// [`crate::versions`].
    #[serde(default, skip_serializing_if = "Channel::is_release")]
    pub channel: Channel,
    /// The files it starts an instance off with, as a tree in the store
    /// (a modpack's settings, say); see [`crate::starting`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starting_files: Option<ContentHash>,
    /// Groups of mods, for showing them together and turning them on or
    /// off at once; a mod's [`ProfileMod::folder`] says which it's in. Each
    /// folder's mods are kept next to each other in `mods` (see
    /// [`Profile::group_folders`]), so a folder has a place in the load
    /// order like a mod does.
    #[serde(default, rename = "folder", skip_serializing_if = "Vec::is_empty")]
    pub folders: Vec<Folder>,
    /// The shared sets (see [`crate::set`]) the profile includes. As
    /// loaded, their mods are in `mods` as linked folders; see
    /// [`crate::set::expand`].
    #[serde(default, rename = "include", skip_serializing_if = "Vec::is_empty")]
    pub includes: Vec<Include>,
    /// In load order: later mods win when two provide the same file.
    #[serde(default, rename = "mod")]
    pub mods: Vec<ProfileMod>,
    /// What extensions keep for the profile, by extension id; see
    /// [`crate::ext`]. Kept as it is for extensions this build doesn't
    /// have.
    #[serde(default, skip_serializing_if = "ExtTables::is_empty")]
    pub ext: ExtTables,
    /// Version requirements the user has said are fine though the locked
    /// dependency doesn't meet them: by the `source:id` of the mod with the
    /// requirement, then of the dependency. A mod's page may pin a
    /// dependency to the version that was out when it was uploaded, say,
    /// though it works with newer ones. Only that requirement is accepted:
    /// if the mod comes to need something else of the dependency, that's
    /// pointed out again. See [`crate::Patchwork::set_accepted`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub accepts: BTreeMap<String, BTreeMap<String, VersionReq>>,
    /// Dependencies the user has said a mod goes without, though its source
    /// says it needs them: by the `source:id` of the mod, then the
    /// dependencies' `source:id`s as the source names them. Sources get
    /// these wrong now and then, like a NeoForge build listing Fabric API
    /// because its author copied the Fabric build's list. They aren't
    /// locked, and the mod lists them with its soft dependencies so they
    /// can be put back. See [`crate::Patchwork::set_without`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub without: BTreeMap<String, BTreeSet<String>>,
    /// Dependencies a mod needs that its source didn't list, which the
    /// profile adds to it: by the `source:id` of the mod, then theirs. A
    /// check finds them in the mod's own files (see
    /// [`crate::check::Problem::needs`]). They're locked with it like the
    /// ones its source lists, so they go when it does. See
    /// [`crate::Patchwork::set_with`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub with: BTreeMap<String, BTreeSet<String>>,
    /// What the user has said a mod doesn't need, though its own files say
    /// it does: by the `source:id` of the mod, then the ids the game knows
    /// those mods by (see [`crate::check::Problem::needs`]). A check can't
    /// know everything the game comes with or another mod provides, so it
    /// isn't pointed out for that mod again. See
    /// [`crate::Patchwork::set_not_needed`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub not_needed: BTreeMap<String, BTreeSet<String>>,
    /// Dependencies (as `source:id`, as they're locked) the user has
    /// turned off: they're still locked and downloaded, so they can be
    /// turned on again, but they aren't deployed, nor is anything only
    /// they need. A profile mod is turned off with its own
    /// [`ProfileMod::enabled`] instead. See
    /// [`crate::Patchwork::set_dependency_enabled`].
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub disabled_dependencies: BTreeSet<String>,
    /// Versions the user has pinned dependencies to: by the dependency's
    /// `source:id` (as it's locked), the version to lock it at instead of
    /// the one its source picks. Every mod that needs it gets that
    /// version. A profile mod's own [`ProfileMod::version`] wins over
    /// this, so a dependency added to the profile goes by that. See
    /// [`crate::Patchwork::set_dependency_version`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub dependency_versions: BTreeMap<String, String>,
    /// The settings changed in config files, by where the file is
    /// deployed; see [`crate::config`]. Only what was changed is kept, so
    /// everything else stays as the file has it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub config: BTreeMap<Dest, Edits>,
    /// The settings in `config` everyone has the profile's value for, over
    /// their own; see [`crate::synced`]. Only synced profiles have any.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub synced: Vec<SyncRule>,
    /// As loaded, what of `config` is the personal layer's, and what of
    /// the profile's own that hides (see [`crate::set::merge_config`]).
    #[serde(skip)]
    pub personal_config: PersonalConfig,
    /// As loaded, the name a synced profile is shared under, when the
    /// person calls it something else (`name`); see [`Naming`].
    #[serde(skip)]
    pub naming: Naming,
}

/// A synced profile's name, as loaded, when the person's isn't the one
/// it's shared under. Renaming a synced profile only renames it for the
/// person (and their linked computers), unless they suggest the name to
/// everyone, which changes the shared name; each of the others then
/// decides whether to take it. The person's own name is kept in the
/// personal layer (see [`crate::personal::Personal::name`]), the shared
/// one in the profile's file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Naming {
    /// The name it's shared under, if the person's is different.
    pub shared: Option<String>,
    /// The shared name as it was when the person last chose their own
    /// (renaming it themselves, or keeping theirs over a suggestion): a
    /// different shared name is a new suggestion, to ask them about.
    pub kept: Option<String>,
}

impl Naming {
    /// The shared name, if it's one the person hasn't been asked about
    /// yet: someone suggested it since they last chose their own.
    pub fn suggested(&self) -> Option<&str> {
        self.shared
            .as_deref()
            .filter(|s| self.kept.as_deref() != Some(*s))
    }
}

impl Profile {
    pub fn new(game: &str, name: &str) -> Self {
        Self {
            schema: PROFILE_SCHEMA,
            id: Uuid::new_v4(),
            game: game.to_owned(),
            name: name.to_owned(),
            hidden_tags: Vec::new(),
            shown_tags: Vec::new(),
            env: BTreeMap::new(),
            channel: Channel::Release,
            starting_files: None,
            folders: Vec::new(),
            includes: Vec::new(),
            mods: Vec::new(),
            ext: ExtTables::new(),
            accepts: BTreeMap::new(),
            without: BTreeMap::new(),
            with: BTreeMap::new(),
            not_needed: BTreeMap::new(),
            disabled_dependencies: BTreeSet::new(),
            dependency_versions: BTreeMap::new(),
            config: BTreeMap::new(),
            synced: Vec::new(),
            personal_config: PersonalConfig::default(),
            naming: Naming::default(),
        }
    }

    /// Whether `key` (`source:id`) is a dependency the user turned off; see
    /// [`Profile::disabled_dependencies`]. A profile mod never is, since
    /// its own switch says whether it's on.
    pub fn dependency_disabled(&self, key: &str) -> bool {
        self.disabled_dependencies.contains(key)
            && !self
                .mods
                .iter()
                .any(|m| crate::lock::is_key(&m.source, &m.id, key))
    }

    /// The version the user pinned dependency `key` (`source:id`) to, if
    /// they did; see [`Profile::dependency_versions`]. A profile mod's is
    /// never this, since its own `version` says.
    pub fn dependency_version(&self, key: &str) -> Option<&str> {
        self.dependency_versions
            .get(key)
            .filter(|_| {
                !self
                    .mods
                    .iter()
                    .any(|m| crate::lock::is_key(&m.source, &m.id, key))
            })
            .map(String::as_str)
    }

    pub fn reference(&self) -> ProfileRef {
        ProfileRef { uuid: self.id }
    }

    /// `<game>/<name>`, which is how users refer to the profile.
    pub fn label(&self) -> String {
        format!("{}/{}", self.game, self.name)
    }

    /// Whether this is `game`'s profile called `name` (see [`same_name`]).
    pub fn is_named(&self, game: &str, name: &str) -> bool {
        self.game == game && same_name(&self.name, name)
    }

    pub fn find(&self, name: &str) -> Option<&ProfileMod> {
        self.mods.iter().find(|m| m.name == name)
    }

    pub fn find_mut(&mut self, name: &str) -> Option<&mut ProfileMod> {
        self.mods.iter_mut().find(|m| m.name == name)
    }

    /// The channel mod `m` follows: its own, or else the profile's.
    pub fn channel_of(&self, m: &ProfileMod) -> Channel {
        m.channel.unwrap_or(self.channel)
    }

    /// The channel the mod `key` (`<source>:<id>`) follows: the profile
    /// mod's (see [`Profile::channel_of`]), or the profile's for a
    /// dependency that isn't one.
    pub fn channel_for(&self, key: &str) -> Channel {
        self.mods
            .iter()
            .find(|m| crate::lock::mod_key(&m.source, &m.id) == key)
            .map_or(self.channel, |m| self.channel_of(m))
    }

    /// The schema the profile is saved as: [`PROFILE_SCHEMA`] if it syncs
    /// settings, otherwise the one from before that if it has starting
    /// files, otherwise the one from before them if it has an
    /// optional folder, otherwise the one from before those if it includes
    /// a set, otherwise the one from before there were sets.
    pub fn saved_schema(&self) -> u32 {
        if !self.synced.is_empty() {
            PROFILE_SCHEMA
        } else if self.starting_files.is_some() {
            SCHEMA_WITHOUT_SYNCED
        } else if self.folders.iter().any(|f| f.optional) {
            SCHEMA_WITHOUT_STARTING_FILES
        } else if self.includes.is_empty() {
            SCHEMA_WITHOUT_INCLUDES
        } else {
            SCHEMA_WITHOUT_OPTIONAL
        }
    }

    /// The optional folder (see [`Folder::optional`]) mod `m` is in, if
    /// it's in one. Only the profile's own folders can be.
    pub fn optional_folder(&self, m: &ProfileMod) -> Option<&Folder> {
        let id = m.folder?;
        self.folders.iter().find(|f| f.id == id && f.optional)
    }

    /// The profile's own folders, then the linked folders of the sets it
    /// includes (those that could be found).
    pub fn all_folders(&self) -> impl Iterator<Item = &Folder> {
        self.folders.iter().chain(
            self.includes
                .iter()
                .filter_map(|i| Some(&i.linked.as_ref()?.folder)),
        )
    }

    /// The folders to show: [`Profile::all_folders`], but not the
    /// personal layer while it has no mods (only settings, say).
    pub fn shown_folders(&self) -> impl Iterator<Item = &Folder> {
        self.all_folders()
            .filter(|f| f.id != self.id || self.mods.iter().any(|m| m.folder == Some(self.id)))
    }

    /// The folder `query` names, by name (ignoring case) or by id; a
    /// linked one too.
    pub fn find_folder(&self, query: &str) -> Result<&Folder, Error> {
        self.all_folders()
            .find(|f| f.name.eq_ignore_ascii_case(query) || f.id.to_string() == query)
            .ok_or_else(|| no_such_folder(&self.label(), query))
    }

    /// The folder mod `m` is shown in: `None` if it isn't in one, or if
    /// the profile doesn't have the folder it names (see [`ProfileMod::folder`]).
    pub fn folder_of(&self, m: &ProfileMod) -> Option<&Folder> {
        let id = m.folder?;
        self.all_folders().find(|f| f.id == id)
    }

    /// The include of the set whose linked folder is `id`, if it's one.
    pub fn include(&self, id: Uuid) -> Option<&Include> {
        self.includes.iter().find(|i| i.set == id)
    }

    /// Whether `m` comes from a set the profile includes, rather than
    /// being the profile's own.
    pub fn is_linked(&self, m: &ProfileMod) -> bool {
        m.folder.is_some_and(|id| self.include(id).is_some())
    }

    /// The include of the profile's personal layer (see
    /// [`crate::personal`]), if it has one: the private set whose id is
    /// the profile's own.
    pub fn personal(&self) -> Option<&Include> {
        self.include(self.id)
    }

    /// Whether `m` is in the profile's personal layer, or a set it
    /// includes personally, so it's only on this person's computers.
    pub fn is_personal(&self, m: &ProfileMod) -> bool {
        m.folder
            .is_some_and(|id| self.include(id).is_some_and(|i| i.personal))
    }

    /// Whether anything in the profile is only on this person's computers:
    /// a personal layer, or a set included personally.
    pub fn has_personal(&self) -> bool {
        self.includes.iter().any(|i| i.personal)
    }

    /// The includes of shared sets, leaving out the personal layer. Sets
    /// included personally are among them.
    pub fn shared_includes(&self) -> impl Iterator<Item = &Include> {
        self.includes.iter().filter(|i| i.set != self.id)
    }

    /// Puts each folder's mods next to each other, where the folder's
    /// first mod is, keeping their order otherwise. Hand edits, syncs and
    /// frontends' reorders can leave them apart.
    pub fn group_folders(&mut self) {
        if !self.mods.iter().any(|m| m.folder.is_some()) {
            return;
        }
        let mut groups: Vec<(Option<Uuid>, Vec<ProfileMod>)> = Vec::new();
        for m in self.mods.drain(..) {
            match m.folder {
                Some(id) => match groups.iter_mut().find(|(f, _)| *f == Some(id)) {
                    Some((_, group)) => group.push(m),
                    None => groups.push((Some(id), vec![m])),
                },
                None => groups.push((None, vec![m])),
            }
        }
        self.mods = groups.into_iter().flat_map(|(_, group)| group).collect();
    }

    /// What each replaced dependency (see [`ProfileMod::replaces`]) is
    /// replaced with, both as `source:id`. If two mods replace the same
    /// one, the first in the profile wins.
    pub fn replacements(&self) -> BTreeMap<String, String> {
        let mut map = BTreeMap::new();
        for m in &self.mods {
            let key = crate::lock::mod_key(&m.source, &m.id);
            for replaced in &m.replaces {
                if *replaced != key {
                    map.entry(replaced.clone()).or_insert_with(|| key.clone());
                }
            }
        }
        map
    }
}

/// A profile as saved, by any schema: [`Profile`] as it is now, along with
/// what older schemas had that has moved.
#[derive(Deserialize)]
struct ProfileFile {
    schema: u32,
    id: Uuid,
    game: String,
    name: String,
    #[serde(default)]
    hidden_tags: Vec<String>,
    #[serde(default)]
    shown_tags: Vec<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    #[serde(default)]
    channel: Channel,
    #[serde(default)]
    starting_files: Option<ContentHash>,
    #[serde(default, rename = "folder")]
    folders: Vec<Folder>,
    #[serde(default, rename = "include")]
    includes: Vec<Include>,
    #[serde(default, rename = "mod")]
    mods: Vec<ProfileMod>,
    #[serde(default)]
    ext: ExtTables,
    #[serde(default)]
    accepts: BTreeMap<String, BTreeMap<String, VersionReq>>,
    #[serde(default)]
    without: BTreeMap<String, BTreeSet<String>>,
    #[serde(default)]
    with: BTreeMap<String, BTreeSet<String>>,
    #[serde(default)]
    not_needed: BTreeMap<String, BTreeSet<String>>,
    #[serde(default)]
    disabled_dependencies: BTreeSet<String>,
    #[serde(default)]
    dependency_versions: BTreeMap<String, String>,
    #[serde(default)]
    config: BTreeMap<Dest, Edits>,
    #[serde(default)]
    synced: Vec<SyncRule>,
    /// Schema 2's plugin load order.
    #[serde(default, rename = "plugin")]
    plugins: Vec<ListEntry>,
}

impl From<ProfileFile> for Profile {
    fn from(file: ProfileFile) -> Self {
        let mut ext = file.ext;
        upgrade_plugins(&mut ext, file.plugins);
        let mut profile = Self {
            schema: file.schema,
            id: file.id,
            game: file.game,
            name: file.name,
            hidden_tags: file.hidden_tags,
            shown_tags: file.shown_tags,
            env: file.env,
            channel: file.channel,
            starting_files: file.starting_files,
            folders: file.folders,
            includes: file.includes,
            mods: file.mods,
            ext,
            accepts: file.accepts,
            without: file.without,
            with: file.with,
            not_needed: file.not_needed,
            disabled_dependencies: file.disabled_dependencies,
            dependency_versions: file.dependency_versions,
            config: file.config,
            synced: file.synced,
            personal_config: PersonalConfig::default(),
            naming: Naming::default(),
        };
        crate::synced::tidy(&mut profile.synced);
        profile.group_folders();
        profile
    }
}

/// The settings a profile's personal layer gives as loaded, so saving
/// can tell them from the profile's own; see [`Profile::personal_config`].
#[derive(Debug, Clone, Default)]
pub struct PersonalConfig {
    /// The settings the personal layer (and the sets it includes) give.
    pub given: BTreeMap<Dest, Edits>,
    /// The profile's own settings those hide, which are still its own.
    pub hidden: BTreeMap<Dest, Edits>,
}

/// A group of a profile's mods; see [`Profile::folders`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folder {
    /// Stays the same when it's renamed, so syncs agree on which folder a
    /// mod is in.
    pub id: Uuid,
    /// Unique within the profile, ignoring case.
    pub name: String,
    /// Whether it's optional in a synced profile: everyone it's synced
    /// with gets its mods, and each person opts in for themselves (see
    /// [`crate::personal::OptIn`]). Its mods are stored, and published,
    /// as off; as loaded, they're on as the person's opt-in has them.
    /// Only the profile's own folders can be.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub optional: bool,
}

impl Folder {
    pub fn new(name: &str) -> Self {
        Self {
            id: Uuid::new_v4(),
            name: name.to_owned(),
            optional: false,
        }
    }
}

/// A shared set a profile includes; see [`Profile::includes`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Include {
    /// The set's id.
    pub set: Uuid,
    /// The profile's own mod the set's mods come after; `None` for before
    /// all of them. One that names a mod the profile doesn't have puts
    /// them last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    /// The set's mods (by their names in the set) that are off in this
    /// profile. It's the only thing a profile changes about a set for
    /// itself.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub disabled: Vec<String>,
    /// The set as it was loaded, `None` if it couldn't be found. Never
    /// saved; see [`crate::set::expand`].
    #[serde(skip)]
    pub linked: Option<Linked>,
    /// Whether it's part of the profile's personal layer (see
    /// [`crate::personal`]): the layer's own include, or a set included
    /// only on this person's computers. Those are kept with the personal
    /// layer rather than in the profile's file, so this is never saved
    /// there.
    #[serde(skip)]
    pub personal: bool,
}

impl Include {
    pub fn new(set: Uuid) -> Self {
        Self {
            set,
            after: None,
            disabled: Vec::new(),
            linked: None,
            personal: false,
        }
    }
}

/// What expanding an [`Include`] needs to remember to split the profile
/// back up when it's saved. Deploy history keeps it too, as the set was
/// at the deploy.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Linked {
    /// The set's linked folder: its id and name.
    pub folder: Folder,
    /// The set's mods as they were loaded, to tell whether it's changed.
    #[serde(default, rename = "mod")]
    pub(crate) mods: Vec<ProfileMod>,
    /// The set's config edits as they were loaded, which the profile's own
    /// are told apart from. Deploy history doesn't keep them, as it doesn't
    /// keep the profile's.
    #[serde(skip)]
    pub(crate) config: crate::config::FileEdits,
    /// The set's mods left out because the profile has the same mod, by
    /// where they are in the set, so saving keeps them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) shadowed: Vec<(usize, ProfileMod)>,
    /// Mods shown under another name because the profile already uses
    /// theirs, as (shown, in the set).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) renamed: Vec<(String, String)>,
}

/// Puts schema 2's plugin load order where it's kept now (see
/// [`LEGACY_PLUGINS`]), unless something's already there.
pub fn upgrade_plugins(ext: &mut ExtTables, plugins: Vec<ListEntry>) {
    if plugins.is_empty() {
        return;
    }
    let (id, list) = LEGACY_PLUGINS;
    let table = ext.entry(id.to_owned()).or_insert_with(|| {
        toml::Table::from_iter([(crate::ext::VERSION_KEY.to_owned(), toml::Value::Integer(1))])
    });
    if !table.contains_key(list) {
        let entries = toml::Value::try_from(&plugins).expect("entries serialize");
        table.insert(list.to_owned(), entries);
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(from = "ProfileModFile")]
pub struct ProfileMod {
    /// Unique within the profile; how the user refers to the mod.
    pub name: String,
    pub source: String,
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The newest version the user already knows is out and doesn't want
    /// yet, from when they pinned it or ignored the update to it, so only a
    /// version newer than that is pointed out. For a mod that follows the
    /// latest version, an ignored update isn't counted or taken by Update
    /// all either, until a newer one's out. See
    /// [`crate::Patchwork::known_update`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen: Option<String>,
    /// For a mod pinned to a `version`: never point out newer versions of
    /// it, whatever [`ProfileMod::seen`] is. Unpinning it clears this.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ignore_updates: bool,
    /// The least stable versions it moves to on its own, in place of the
    /// profile's [`Profile::channel`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<Channel>,
    #[serde(default = "enabled_by_default")]
    pub enabled: bool,
    /// Mods with a higher priority load later, so they win over ones with a
    /// lower one when two provide the same file, wherever they are in the
    /// profile. Mods with the same priority go by their order in it. See
    /// [`crate::order::load_order`].
    #[serde(default, skip_serializing_if = "is_zero")]
    pub priority: i32,
    /// Which versions of the game the mod works with, in place of whatever
    /// its source says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_versions: Option<GameVersions>,
    /// What sort of thing the mod is (one of the game's
    /// [`crate::game::GameDef::kinds`]), in place of whatever its source
    /// says ([`crate::lock::LockedMod::kind`]). Deployer rules go by it,
    /// so a local file can be said to be a resource pack, say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// What extensions keep for the mod, like [`Profile::ext`].
    #[serde(default, skip_serializing_if = "ExtTables::is_empty")]
    pub ext: ExtTables,
    /// Dependencies (as `source:id`) this mod stands in for, like a fork of
    /// one: mods that need them get this mod instead, and they aren't
    /// downloaded. See [`Profile::replacements`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub replaces: Vec<String>,
    /// Soft dependencies (see [`crate::source::SoftDependency::ident`])
    /// the user doesn't want to hear about for this mod, because they've
    /// got them some other way or don't want them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ignores: Vec<String>,
    /// What the user has changed about how the mod is shown, like its name
    /// or picture. See [`crate::edits`].
    #[serde(default, skip_serializing_if = "ModEdits::is_empty")]
    pub edits: ModEdits,
    /// The [`Folder`] it's in, by id. One the profile doesn't have (removed
    /// on another machine while this one moved the mod into it, say) is
    /// kept, since the folder may still be on its way, but the mod is
    /// shown as not in a folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<Uuid>,
}

fn is_zero(n: &i32) -> bool {
    *n == 0
}

/// A mod as saved, by any schema, like [`ProfileFile`].
#[derive(Deserialize)]
struct ProfileModFile {
    name: String,
    source: String,
    id: String,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    seen: Option<String>,
    #[serde(default)]
    ignore_updates: bool,
    #[serde(default)]
    channel: Option<Channel>,
    #[serde(default = "enabled_by_default")]
    enabled: bool,
    #[serde(default)]
    priority: i32,
    #[serde(default)]
    game_versions: Option<GameVersions>,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    ext: ExtTables,
    #[serde(default)]
    replaces: Vec<String>,
    #[serde(default)]
    ignores: Vec<String>,
    #[serde(default)]
    edits: ModEdits,
    #[serde(default)]
    folder: Option<Uuid>,
    /// Schema 2's FOMOD picks.
    #[serde(default)]
    fomod: Option<toml::Value>,
}

impl From<ProfileModFile> for ProfileMod {
    fn from(file: ProfileModFile) -> Self {
        let mut ext = file.ext;
        if let Some(picks) = file.fomod {
            let (id, key) = LEGACY_FOMOD;
            let table = ext.entry(id.to_owned()).or_insert_with(|| {
                toml::Table::from_iter([(
                    crate::ext::VERSION_KEY.to_owned(),
                    toml::Value::Integer(1),
                )])
            });
            table.entry(key).or_insert(picks);
        }
        Self {
            name: file.name,
            source: file.source,
            id: file.id,
            version: file.version,
            seen: file.seen,
            ignore_updates: file.ignore_updates,
            channel: file.channel,
            enabled: file.enabled,
            priority: file.priority,
            game_versions: file.game_versions,
            kind: file.kind,
            ext,
            replaces: file.replaces,
            ignores: file.ignores,
            edits: file.edits,
            folder: file.folder,
        }
    }
}

fn enabled_by_default() -> bool {
    true
}

/// Identifies a profile on this machine. Users refer to profiles as
/// `<game>/<name>`; see `Patchwork::find_profile`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ProfileRef {
    pub uuid: Uuid,
}

impl fmt::Display for ProfileRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.uuid)
    }
}

impl FromStr for ProfileRef {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let val = Uuid::from_str(s).map(|u| ProfileRef { uuid: u })?;
        Ok(val)
    }
}

/// The longest a profile name can be, in characters.
pub const MAX_NAME: usize = 64;

/// Collapses each run of whitespace in `name` to one space and trims it.
fn squash_spaces(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Tidies up a profile name as typed, then checks it. It's trimmed and its
/// runs of whitespace become one space. It can't be empty, longer than
/// [`MAX_NAME`] or have control characters, and it can't contain `/`, so that
/// `<game>/<name>` is unambiguous. Names are only labels (profiles are kept
/// by id), so anything else goes.
pub fn profile_name(name: &str) -> Result<String, Error> {
    let name = squash_spaces(name);
    if name.is_empty() {
        return Err(Error::invalid(tr!("profile-needs-name")));
    }
    if name.contains('/') {
        return Err(Error::invalid(tr!(
            "profile-name-slash",
            name = name.to_string()
        )));
    }
    if name.chars().any(char::is_control) {
        return Err(Error::invalid(tr!("profile-name-control")));
    }
    if name.chars().count() > MAX_NAME {
        return Err(Error::invalid(tr!("profile-name-long", max = MAX_NAME)));
    }
    Ok(name)
}

/// Makes a profile name out of one from elsewhere (an imported pack's,
/// say), leaving out what [`profile_name`] wouldn't take. It's never
/// empty: if nothing's left, it's `imported`.
pub fn profile_name_from(name: &str) -> String {
    let kept: String = name
        .chars()
        .map(|c| if c == '/' || c.is_control() { ' ' } else { c })
        .collect();
    let name: String = squash_spaces(&kept).chars().take(MAX_NAME).collect();
    match name.trim_end() {
        "" => "imported".to_owned(),
        name => name.to_owned(),
    }
}

/// Whether two profile names are the same as far as telling profiles apart
/// goes: ignoring case, so there can't be both `Default` and `default`.
pub fn same_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

pub(crate) fn no_such_mod(profile: &str, name: &str) -> Error {
    Error::invalid(tr!("no-such-mod", profile = profile, name = name))
}

pub(crate) fn no_such_folder(profile: &str, name: &str) -> Error {
    Error::invalid(tr!("no-such-folder", profile = profile, name = name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_names_can_be_almost_anything() {
        assert_eq!(profile_name("  My   Mods ").unwrap(), "My Mods");
        assert_eq!(profile_name("Café (2.0)!").unwrap(), "Café (2.0)!");
        assert_eq!(profile_name(&"x".repeat(MAX_NAME)).unwrap().len(), MAX_NAME);
        for bad in ["", "   ", "a/b", "a\u{7}b", &"x".repeat(MAX_NAME + 1)] {
            assert!(profile_name(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn names_from_elsewhere_are_made_valid() {
        assert_eq!(profile_name_from("My Cool Pack!"), "My Cool Pack!");
        assert_eq!(profile_name_from("  a  /  b "), "a b");
        assert_eq!(profile_name_from("a\nb"), "a b");
        assert_eq!(profile_name_from(" / "), "imported");
        let long = profile_name_from(&format!("{} tail", "x".repeat(MAX_NAME - 1)));
        assert_eq!(long, "x".repeat(MAX_NAME - 1));
        for name in ["My Cool Pack!", "a/b", &"y".repeat(100)] {
            profile_name(&profile_name_from(name)).unwrap();
        }
    }

    #[test]
    fn names_differing_only_in_case_are_the_same() {
        assert!(same_name("Default", "default"));
        assert!(!same_name("Default", "Default 2"));
    }

    #[test]
    fn schema_2s_fomod_picks_move_into_the_fomod_extension() {
        let profile: Profile = toml::from_str(
            r#"
            schema = 2
            id = "6c1d0f4e-6f53-4b8a-9d36-2b7e0c7f6a11"
            game = "skyrim-se"
            name = "default"

            [[mod]]
            name = "SkyUI"
            source = "nexus"
            id = "3863"

            [[mod.fomod]]
            step = "Main"
            group = "Version"
            options = ["SE"]
            "#,
        )
        .unwrap();
        let state = &profile.mods[0].ext["fomod"];
        assert_eq!(state["v"].as_integer(), Some(1));
        assert_eq!(state["picks"][0]["group"].as_str(), Some("Version"));
        assert_eq!(state["picks"][0]["options"][0].as_str(), Some("SE"));
        let saved = toml::to_string(&profile).unwrap();
        assert!(!saved.contains("[[mod.fomod]]"), "{saved}");
        assert!(saved.contains("[[mod.ext.fomod.picks]]"), "{saved}");
    }

    #[test]
    fn a_folders_mods_are_put_together_on_load() {
        let profile: Profile = toml::from_str(
            r#"
            schema = 3
            id = "6c1d0f4e-6f53-4b8a-9d36-2b7e0c7f6a11"
            game = "my-game"
            name = "default"

            [[folder]]
            id = "0b6d3c4e-6f53-4b8a-9d36-2b7e0c7f6a11"
            name = "QOL"

            [[mod]]
            name = "a"
            source = "local"
            id = "a"

            [[mod]]
            name = "b"
            source = "local"
            id = "b"
            folder = "0b6d3c4e-6f53-4b8a-9d36-2b7e0c7f6a11"

            [[mod]]
            name = "c"
            source = "local"
            id = "c"

            [[mod]]
            name = "d"
            source = "local"
            id = "d"
            folder = "0b6d3c4e-6f53-4b8a-9d36-2b7e0c7f6a11"
            "#,
        )
        .unwrap();
        let names: Vec<&str> = profile.mods.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["a", "b", "d", "c"]);
        assert_eq!(profile.folder_of(&profile.mods[1]).unwrap().name, "QOL");
        assert!(profile.folder_of(&profile.mods[0]).is_none());
        assert_eq!(profile.find_folder("qol").unwrap().name, "QOL");
    }

    #[test]
    fn schema_2s_plugins_move_into_the_bethesda_extension() {
        let profile: Profile = toml::from_str(
            r#"
            schema = 2
            id = "6c1d0f4e-6f53-4b8a-9d36-2b7e0c7f6a11"
            game = "skyrim-se"
            name = "default"

            [[plugin]]
            name = "A.esp"
            enabled = false
            "#,
        )
        .unwrap();
        let state = &profile.ext["bethesda"];
        assert_eq!(state["v"].as_integer(), Some(1));
        assert_eq!(state["plugins"][0]["name"].as_str(), Some("A.esp"));
        assert_eq!(state["plugins"][0]["enabled"].as_bool(), Some(false));
        let saved = toml::to_string(&profile).unwrap();
        assert!(!saved.contains("[[plugin]]"), "{saved}");
    }
}
