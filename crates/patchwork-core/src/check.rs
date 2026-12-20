//! Checks: problems with a profile that an extension knows to look for,
//! like a Bethesda game having more plugins than it can load. A [`Check`]
//! looks at the mods a deploy would install and says what's wrong as
//! [`Problem`]s; core turns those into [`Issue`](crate::issue::Issue)s, so
//! they're shown with every other issue, and into the deploy's warnings.
//!
//! A problem can say it's about one of the extension's ordered lists, and
//! is then shown with the list too, as the user rearranges it.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::deploy::{GameFiles, InstalledMod};
use crate::environment::GameEnv;
use crate::game::GameDef;
use crate::issue::Severity;
use crate::list::List;

/// Looks for problems with a profile, registered with
/// [`Registrar::check`](crate::ext::Registrar::check).
pub trait Check: Send + Sync {
    /// What's wrong with installing `mods` (the profile's enabled mods, in
    /// load order, with their files as transforms leave them). Like an
    /// [`OrderedList`](crate::list::OrderedList), this may read mods' and
    /// the game's files, but not write anything. Called whenever a profile
    /// is shown, so it shouldn't do much more than that.
    fn check(&self, ctx: &CheckContext<'_>, mods: &[InstalledMod]) -> Vec<Problem>;

    /// The ids the game knows any of `mods` by, as their files say (a
    /// Minecraft mod's `modId` and those it provides), each with its index
    /// in `mods`. Core remembers which mod each id was, to find it by when
    /// another mod needs it (see [`Problem::needing`]). Called alongside
    /// [`Check::check`], so it should be as cheap. None by default.
    fn ids(&self, mods: &[InstalledMod]) -> Vec<(usize, Vec<String>)> {
        let _ = mods;
        Vec::new()
    }
}

/// What a [`Check`] gets to work with.
pub struct CheckContext<'a> {
    game: &'a GameDef,
    config: &'a toml::Table,
    ext: &'a str,
    files: &'a GameFiles<'a>,
    lists: &'a [List],
    env: Option<&'a GameEnv>,
    not_needed: Option<&'a BTreeMap<String, BTreeSet<String>>>,
}

impl<'a> CheckContext<'a> {
    /// Core makes these; this is for testing checks on their own. `lists`
    /// are the lists that are on for the game, as they are for the profile;
    /// the check sees those of extension `ext`.
    pub fn new(
        game: &'a GameDef,
        config: &'a toml::Table,
        ext: &'a str,
        files: &'a GameFiles<'a>,
        lists: &'a [List],
    ) -> Self {
        Self {
            game,
            config,
            ext,
            files,
            lists,
            env: None,
            not_needed: None,
        }
    }

    /// Says what the user has said the profile's mods don't need (see
    /// [`CheckContext::not_needed`]): the profile's
    /// [`not_needed`](crate::profile::Profile::not_needed).
    pub fn with_not_needed(mut self, not_needed: &'a BTreeMap<String, BTreeSet<String>>) -> Self {
        self.not_needed = Some(not_needed);
        self
    }

    /// Whether the user has said mod `m` doesn't need the mod the game
    /// knows as `id`, though its files say it does. A check that finds
    /// mods missing (see [`Problem::needs`]) leaves those out.
    pub fn not_needed(&self, m: &InstalledMod, id: &str) -> bool {
        self.not_needed
            .and_then(|n| n.get(&crate::lock::mod_key(&m.source, &m.id)))
            .is_some_and(|ids| ids.contains(id))
    }

    /// Says the profile runs on `env` (see [`CheckContext::env`]).
    pub fn with_env(mut self, env: Option<&'a GameEnv>) -> Self {
        self.env = env;
        self
    }

    /// What the profile runs on (its game version and what it picked for
    /// the game's `[env]`, like Minecraft's mod loader), if that's known.
    pub fn env(&self) -> Option<&GameEnv> {
        self.env
    }

    pub fn game(&self) -> &GameDef {
        self.game
    }

    /// The check's `[ext.<extension>.<check>]` table in the game
    /// definition.
    pub fn config(&self) -> &toml::Table {
        self.config
    }

    /// The game's own files, as they are without anything patchwork
    /// deployed. Empty if the game isn't set up.
    pub fn files(&self) -> &GameFiles<'a> {
        self.files
    }

    /// The extension's list called `name`, as the user has it, or `None`
    /// if the game turns it off.
    pub fn list(&self, name: &str) -> Option<&List> {
        let id = crate::ext::hook_id(self.ext, name);
        self.lists.iter().find(|l| l.id == id)
    }
}

/// Something wrong that a [`Check`] or an
/// [`OrderedList`](crate::list::OrderedList) found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Problem {
    pub severity: Severity,
    /// The profile's mods it's about, by name.
    pub mods: Vec<String>,
    /// The name of the extension's list it's about, if it's about one, so
    /// it's shown with the list.
    pub list: Option<String>,
    /// A whole sentence.
    pub message: String,
    /// Whether it's that the mods it's about don't work together, so core
    /// offers to take one out (or turn off a dependency) as it does for
    /// mods whose sources say so.
    #[serde(skip)]
    pub clash: bool,
    /// A mod that isn't there which the mods it's about need, by the id
    /// the game knows it by (a Minecraft mod's `modId`), so core offers to
    /// find it and add it.
    #[serde(skip)]
    pub needs: Option<String>,
}

impl Problem {
    /// Something that might not work, though deploying does.
    pub fn warning(message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Warning,
            mods: Vec::new(),
            list: None,
            message: message.into(),
            clash: false,
            needs: None,
        }
    }

    /// Something that means the game won't work as deployed.
    pub fn error(message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Error,
            ..Self::warning(message)
        }
    }

    /// Says it's about mod `name`, as well as any it was already about.
    pub fn about_mod(mut self, name: impl Into<String>) -> Self {
        let name = name.into();
        if !name.is_empty() && !self.mods.contains(&name) {
            self.mods.push(name);
        }
        self
    }

    /// Says it's that the mods it's about don't work together; see
    /// [`Problem::clash`].
    pub fn as_clash(mut self) -> Self {
        self.clash = true;
        self
    }

    /// Says it's that the mods it's about need the mod the game knows as
    /// `id`, which isn't there; see [`Problem::needs`].
    pub fn needing(mut self, id: impl Into<String>) -> Self {
        self.needs = Some(id.into());
        self
    }

    /// Says it's about the extension's list `name`.
    pub fn about_list(mut self, name: impl Into<String>) -> Self {
        self.list = Some(name.into());
        self
    }
}
