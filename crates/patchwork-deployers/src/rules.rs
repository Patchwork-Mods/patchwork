use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, LazyLock, Mutex};

use globset::{Glob, GlobBuilder, GlobMatcher, GlobSet, GlobSetBuilder};
use patchwork_core::config::ConfigDef;
use patchwork_core::deploy::{
    DeployContext, Deployer, DesiredState, Dest, InstalledMod, ModFolders, Placement,
};
use patchwork_core::hash::ContentHash;
use patchwork_core::relpath::RelPath;
use patchwork_core::settings::{Choice, SettingKind, SettingSpec};
use patchwork_core::{Error, Result};
use serde::Deserialize;

/// A data-driven deployer: each file in a mod is matched against a list of
/// rules that say where it goes. Covers any game where installing a mod means
/// putting its files in the right folders. Patterns ignore case, since mods
/// are rarely consistent about it.
///
/// Mods are often packed with an extra folder around them, or sometimes
/// without the folder the game expects. If `root` is set, each mod's real top
/// is found first: the shallowest folder with a marker directly inside it.
/// Everything above that folder is stripped before the rules see the paths,
/// and files outside it are left out.
///
/// ```toml
/// [deployer]
/// kind = "rules"
/// rulesets = ["bepinex"]     # shared rules from the registry, tried after `rules`
/// unmatched = "warn"         # or "error"
///
/// [[deployer.rules]]
/// files = "*.pak"
/// to = "Content/Paks/~mods/{file}"
///
/// [[deployer.rules]]
/// folder = "plugins"         # a folder with this name, at any depth
/// to = "BepInEx/plugins/{mod}/{path}"
///
/// [[deployer.rules]]
/// kinds = "shader"           # mods whose source says they're this kind
/// to = "shaderpacks/{file}"
///
/// [[deployer.rules]]
/// sources = "modio"          # mods from these sources
/// to = "Mods/{mod}/{path}"
///
/// [[deployer.rules]]
/// sources = "nexus"
/// has = "BepInEx/core/BepInEx.Preloader*.dll"  # mods with a file like this
/// to = "{path}"
///
/// [[deployer.rules]]
/// kinds = "map"
/// to = "Levels/{id}/{path}"  # the mod's id at its source, for a folder of its own
///
/// [[deployer.rules]]
/// files = "**/*.pak"
/// to = "mods:{file}"         # in the game's `mods` root (see `[roots]`)
///
/// [[deployer.rules]]
/// ruleset = "bepinex"        # a ruleset's rules, at this point in the list
///
/// [deployer.root]
/// markers = ["Data", "meshes", "*.esp"]  # folder or file names
/// unless = ["fomod/ModuleConfig.xml"]    # mods with these are left as they are
/// ```
///
/// A ruleset can also say which files are config, with `[[config]]` as in a
/// game definition (see [`patchwork_core::config::ConfigDef`]); games that
/// use it get those too.
///
/// A ruleset or a game can name the folders the game loads every mod in
/// (`mod_folders`, as destinations are written), so that what's there that
/// patchwork didn't put there is pointed out, and what mods make in them
/// while the game runs (`generated`, globs ignoring case, matched against
/// those folders' entries), which isn't (see
/// [`patchwork_core::deploy::ModFolders`]):
///
/// ```toml
/// mod_folders = ["BepInEx/plugins"]
/// generated = ["BepInEx/plugins/MMHOOK"]
/// ```
pub struct RulesDeployer;

const UNMATCHED: &str = "unmatched";

fn unmatched_setting() -> SettingSpec {
    SettingSpec::new(
        UNMATCHED,
        tr!("rules-unmatched-setting"),
        SettingKind::Choice {
            choices: vec![
                Choice::new("warn", tr!("rules-unmatched-warn")),
                Choice::new("error", tr!("rules-unmatched-error")),
            ],
        },
    )
    .help(tr!("rules-unmatched-help"))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    #[serde(default)]
    rules: Vec<Rule>,
    #[serde(default)]
    rulesets: Vec<String>,
    #[serde(default)]
    unmatched: Unmatched,
    root: Option<RootConfig>,
    #[serde(default)]
    mod_folders: Vec<String>,
    #[serde(default)]
    generated: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RootConfig {
    /// Folder names or file globs that a mod's top folder directly contains.
    markers: Vec<String>,
    /// Globs for paths from the archive's top. Mods with any of them are
    /// left exactly as they are.
    #[serde(default)]
    unless: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ruleset {
    #[serde(default)]
    rules: Vec<Rule>,
    /// Which files are config; see [`patchwork_core::config`].
    #[serde(default)]
    config: Vec<ConfigDef>,
    /// See [`ModFolders::folders`].
    #[serde(default)]
    mod_folders: Vec<String>,
    /// See [`ModFolders::generated`].
    #[serde(default)]
    generated: Vec<String>,
}

/// What the rulesets a game uses say besides their rules.
#[derive(Default)]
struct Extras {
    config: Vec<ConfigDef>,
    mod_folders: Vec<String>,
    generated: Vec<String>,
}

fn add_new<T: PartialEq>(out: &mut Vec<T>, items: Vec<T>) {
    for item in items {
        if !out.contains(&item) {
            out.push(item);
        }
    }
}

#[derive(Deserialize, Default, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Unmatched {
    #[default]
    Warn,
    Error,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    /// Includes a ruleset's rules in place of this one, which can't then set
    /// anything else.
    ruleset: Option<String>,
    files: Option<String>,
    folder: Option<String>,
    mods: Option<Patterns>,
    /// Globs for the kind of mod its source says it is. Mods whose source
    /// doesn't say never match.
    kinds: Option<Patterns>,
    /// Globs for the id of the source the mod came from, like `modio`, for
    /// games whose sources package mods differently.
    sources: Option<Patterns>,
    /// Globs for paths in the mod: the rule only applies to mods with a
    /// file matching one, e.g. to recognize a loader by what's in it.
    has: Option<Patterns>,
    #[serde(default)]
    strip: usize,
    to: Option<String>,
    #[serde(default)]
    skip: bool,
}

/// One glob, or a list of them.
#[derive(Deserialize)]
#[serde(untagged)]
enum Patterns {
    One(String),
    Many(Vec<String>),
}

struct CompiledRule {
    files: GlobMatcher,
    folder: Option<String>,
    mods: Option<GlobSet>,
    kinds: Option<GlobSet>,
    sources: Option<GlobSet>,
    has: Option<GlobSet>,
    strip: usize,
    to: String,
    skip: bool,
}

struct CompiledRoot {
    markers: GlobSet,
    unless: GlobSet,
}

/// Everything the game's config says, ready to plan with.
struct Setup {
    rules: Vec<CompiledRule>,
    root: Option<CompiledRoot>,
    unmatched: Unmatched,
    /// Tells this setup from others: a hash of the config and of every
    /// ruleset it took rules from.
    fingerprint: u64,
}

/// What one mod's share of a plan depends on, besides the [`Setup`]: what
/// rules can match it by, and its files.
#[derive(PartialEq, Eq, Hash)]
struct PlanKey {
    setup: u64,
    hash: ContentHash,
    name: String,
    id: String,
    source: String,
    kind: Option<String>,
    /// A hash of its files' paths, in order: a transform (like a FOMOD
    /// installer) can change them without changing the mod's hash.
    files: u64,
}

impl PlanKey {
    fn of(setup: &Setup, m: &InstalledMod) -> Self {
        let mut files = DefaultHasher::new();
        for f in &m.files {
            f.rel.as_str().hash(&mut files);
        }
        PlanKey {
            setup: setup.fingerprint,
            hash: m.hash,
            name: m.name.clone(),
            id: m.id.clone(),
            source: m.source.clone(),
            kind: m.kind.clone(),
            files: files.finish(),
        }
    }
}

/// Each mod's share of the plans made so far. Showing a profile plans it
/// several times over (its load order, its conflicts, ...), and matching
/// a big mod's thousands of files against the rules is most of that, so
/// it's only done again for a mod or rules that changed. Planning doesn't
/// look at anything outside the setup and the mod (see [`Deployer::plan`]),
/// so this never goes stale.
static PLANNED: LazyLock<Mutex<HashMap<PlanKey, Arc<DesiredState>>>> =
    LazyLock::new(Mutex::default);

/// Past this many, [`PLANNED`] is emptied rather than growing for ever as
/// mods are updated and rules edited.
const MAX_PLANNED: usize = 4096;

enum Outcome {
    Place(Dest),
    Skip,
    Unmatched,
}

impl RulesDeployer {
    fn load(&self, ctx: &DeployContext<'_>) -> Result<Setup> {
        let config: Config = toml::Value::Table(ctx.config.clone())
            .try_into()
            .map_err(|e| self.error(format!("bad config for {}: {e}", ctx.game.id)))?;
        // The rulesets looked up are part of the fingerprint, since the
        // registry can be reloaded with them changed.
        let looked_up = RefCell::new(Vec::new());
        let lookup = |id: &str| {
            let table = ctx.registry.data("rulesets", id).map(|e| &e.value);
            looked_up.borrow_mut().push((id.to_owned(), table));
            table
        };
        let mut setup = self.setup(config, &lookup)?;
        let mut fingerprint = DefaultHasher::new();
        ctx.config.to_string().hash(&mut fingerprint);
        for (id, table) in looked_up.into_inner() {
            id.hash(&mut fingerprint);
            table.map(toml::Table::to_string).hash(&mut fingerprint);
        }
        setup.fingerprint = fingerprint.finish();
        Ok(setup)
    }

    fn setup<'a>(
        &self,
        config: Config,
        lookup: &impl Fn(&str) -> Option<&'a toml::Table>,
    ) -> Result<Setup> {
        let mut rules = Vec::new();
        self.expand(lookup, config.rules, &mut rules, 0)?;
        for id in config.rulesets {
            self.include(lookup, &id, &mut rules, 0)?;
        }
        let root = config.root.map(|r| self.compile_root(r)).transpose()?;
        Ok(Setup {
            rules,
            root,
            unmatched: config.unmatched,
            fingerprint: 0,
        })
    }

    /// Compiles `rules` onto `out`, replacing includes with what they include.
    fn expand<'a>(
        &self,
        lookup: &impl Fn(&str) -> Option<&'a toml::Table>,
        rules: Vec<Rule>,
        out: &mut Vec<CompiledRule>,
        depth: usize,
    ) -> Result<()> {
        for rule in rules {
            match &rule.ruleset {
                Some(id) => {
                    let alone = rule.files.is_none()
                        && rule.folder.is_none()
                        && rule.mods.is_none()
                        && rule.kinds.is_none()
                        && rule.sources.is_none()
                        && rule.has.is_none()
                        && rule.strip == 0
                        && rule.to.is_none()
                        && !rule.skip;
                    if !alone {
                        return Err(self.error(format!(
                            "a rule that includes `{id}` can't set anything else"
                        )));
                    }
                    self.include(lookup, id, out, depth + 1)?;
                }
                None => out.push(self.compile(rule)?),
            }
        }
        Ok(())
    }

    /// What every ruleset `config` uses says besides its rules (its
    /// `[[config]]`, `mod_folders` and `generated`), directly or through
    /// another, in the order their rules are tried.
    fn extras<'a>(
        &self,
        lookup: &impl Fn(&str) -> Option<&'a toml::Table>,
        config: &Config,
    ) -> Result<Extras> {
        let mut extras = Extras::default();
        let included = config.rules.iter().filter_map(|r| r.ruleset.as_deref());
        for id in included.chain(config.rulesets.iter().map(String::as_str)) {
            self.ruleset_extras(lookup, id, &mut extras, 0)?;
        }
        Ok(extras)
    }

    fn ruleset_extras<'a>(
        &self,
        lookup: &impl Fn(&str) -> Option<&'a toml::Table>,
        id: &str,
        out: &mut Extras,
        depth: usize,
    ) -> Result<()> {
        if depth > 8 {
            return Err(self.error(format!("rulesets nest too deeply at `{id}`")));
        }
        let table = lookup(id).ok_or_else(|| self.error(format!("no ruleset named `{id}`")))?;
        let ruleset: Ruleset = toml::Value::Table(table.clone())
            .try_into()
            .map_err(|e| self.error(format!("bad ruleset `{id}`: {e}")))?;
        for rule in &ruleset.rules {
            if let Some(id) = &rule.ruleset {
                self.ruleset_extras(lookup, id, out, depth + 1)?;
            }
        }
        add_new(&mut out.config, ruleset.config);
        add_new(&mut out.mod_folders, ruleset.mod_folders);
        add_new(&mut out.generated, ruleset.generated);
        Ok(())
    }

    fn game_config(&self, ctx: &DeployContext<'_>) -> Result<Config> {
        toml::Value::Table(ctx.config.clone())
            .try_into()
            .map_err(|e| self.error(format!("bad config for {}: {e}", ctx.game.id)))
    }

    fn include<'a>(
        &self,
        lookup: &impl Fn(&str) -> Option<&'a toml::Table>,
        id: &str,
        out: &mut Vec<CompiledRule>,
        depth: usize,
    ) -> Result<()> {
        // Deep enough for any sensible nesting, and stops include cycles.
        if depth > 8 {
            return Err(self.error(format!("rulesets nest too deeply at `{id}`")));
        }
        let table = lookup(id).ok_or_else(|| self.error(format!("no ruleset named `{id}`")))?;
        let ruleset: Ruleset = toml::Value::Table(table.clone())
            .try_into()
            .map_err(|e| self.error(format!("bad ruleset `{id}`: {e}")))?;
        self.expand(lookup, ruleset.rules, out, depth)
    }

    fn glob(&self, pattern: &str) -> Result<Glob> {
        GlobBuilder::new(pattern)
            .literal_separator(true)
            .case_insensitive(true)
            .build()
            .map_err(|e| self.error(format!("bad pattern `{pattern}`: {e}")))
    }

    fn glob_set(&self, patterns: &[String]) -> Result<GlobSet> {
        let mut set = GlobSetBuilder::new();
        for pattern in patterns {
            set.add(self.glob(pattern)?);
        }
        set.build().map_err(|e| self.error(e.to_string()))
    }

    fn compile_root(&self, root: RootConfig) -> Result<CompiledRoot> {
        if root.markers.is_empty() {
            return Err(self.error("`root` needs at least one marker".to_owned()));
        }
        Ok(CompiledRoot {
            markers: self.glob_set(&root.markers)?,
            unless: self.glob_set(&root.unless)?,
        })
    }

    fn patterns(&self, patterns: Option<Patterns>) -> Result<Option<GlobSet>> {
        match patterns {
            None => Ok(None),
            Some(Patterns::One(p)) => self.glob_set(&[p]).map(Some),
            Some(Patterns::Many(ps)) => self.glob_set(&ps).map(Some),
        }
    }

    fn compile(&self, rule: Rule) -> Result<CompiledRule> {
        let mods = self.patterns(rule.mods)?;
        let kinds = self.patterns(rule.kinds)?;
        let sources = self.patterns(rule.sources)?;
        let has = self.patterns(rule.has)?;
        if let Some(folder) = &rule.folder
            && (folder.is_empty() || folder.contains(['/', '\\']))
        {
            return Err(self.error(format!("bad folder `{folder}`: must be a single name")));
        }
        Ok(CompiledRule {
            files: self
                .glob(rule.files.as_deref().unwrap_or("**"))?
                .compile_matcher(),
            folder: rule.folder,
            mods,
            kinds,
            sources,
            has,
            strip: rule.strip,
            to: rule.to.unwrap_or_else(|| "{path}".to_owned()),
            skip: rule.skip,
        })
    }

    /// Adds where `m`'s files go to `desired`.
    fn plan_mod(&self, setup: &Setup, m: &InstalledMod, desired: &mut DesiredState) -> Result<()> {
        let top = match &setup.root {
            Some(root) => root.find(m, &mut desired.warnings),
            None => Vec::new(),
        };
        let mut outside = 0;
        let mut files = Vec::new();
        for file in &m.files {
            if top.is_empty() {
                files.push((file, file.rel.clone()));
                continue;
            }
            let parts: Vec<_> = file.rel.components().collect();
            let inside = parts.len() > top.len()
                && parts.iter().zip(&top).all(|(p, t)| p.to_lowercase() == *t);
            if !inside {
                outside += 1;
                continue;
            }
            let rel = RelPath::new(&parts[top.len()..].join("/")).map_err(|e| self.error(e))?;
            files.push((file, rel));
        }
        let has = rules_had(&setup.rules, files.iter().map(|(_, rel)| rel));
        let who = Who {
            has: &has,
            ..Who::of(m)
        };
        let mut unmatched = Vec::new();
        let mut used = 0;
        for (file, rel) in &files {
            let outcome = place(&setup.rules, &who, rel)
                .map_err(|e| self.error(format!("`{}`: {e}", m.name)))?;
            match outcome {
                Outcome::Place(dst) => {
                    used += 1;
                    desired.placements.push(Placement {
                        dst,
                        src: m.src(file),
                        mod_name: m.name.clone(),
                    });
                }
                Outcome::Skip => {}
                Outcome::Unmatched => {
                    if setup.unmatched == Unmatched::Error {
                        return Err(self.error(tr!(
                            "rules-unmatched",
                            path = file.rel.as_str(),
                            name = m.name.as_str()
                        )));
                    }
                    unmatched.push(file.rel.as_str());
                }
            }
        }
        if !unmatched.is_empty() {
            desired
                .warnings
                .push(unmatched_warning(&m.name, &unmatched, used));
        }
        if outside > 0 {
            desired.warnings.push(tr!(
                "rules-outside-top",
                count = outside,
                name = m.name.as_str(),
                top = top.join("/")
            ));
        }
        Ok(())
    }

    fn error(&self, message: String) -> Error {
        Error::Deployer {
            kind: self.kind().to_owned(),
            message,
        }
    }
}

/// One warning for all of a mod's files that no rule places, naming the
/// first few. `used` is how many of its files did go somewhere: when none
/// did, the mod is most likely a tool that runs on its own rather than
/// something the game loads, so the warning says that.
fn unmatched_warning(mod_name: &str, files: &[&str], used: usize) -> String {
    const SHOWN: usize = 3;
    let list = patchwork_core::i18n::and_list_more(files, SHOWN);
    let id = match used {
        0 => "rules-unmatched-all",
        _ => "rules-unmatched-some",
    };
    tr!(id, name = mod_name, count = files.len(), files = list)
}

impl CompiledRoot {
    /// The folders to strip from the front of `m`'s paths, lowercased: the
    /// shallowest folder with a marker directly inside it. None if the mod
    /// is already laid out from its top, if nothing marks it, if several
    /// folders could be the top, or if it has a file matching `unless`.
    fn find(&self, m: &InstalledMod, warnings: &mut Vec<String>) -> Vec<String> {
        if let Some(file) = m
            .files
            .iter()
            .find(|f| self.unless.is_match(f.rel.as_str()))
        {
            warnings.push(tr!(
                "rules-unless",
                name = m.name.as_str(),
                path = file.rel.as_str()
            ));
            return Vec::new();
        }
        // Each folder with a marker directly inside, shallowest first. Names
        // are lowercased so differently cased copies of a folder count once.
        let mut found = BTreeSet::new();
        for file in &m.files {
            let parts: Vec<_> = file.rel.components().collect();
            for (depth, name) in parts.iter().enumerate() {
                if self.markers.is_match(name) {
                    let folder: Vec<_> = parts[..depth].iter().map(|p| p.to_lowercase()).collect();
                    found.insert((depth, folder));
                }
            }
        }
        let Some((depth, _)) = found.first() else {
            return Vec::new();
        };
        let mut tops: Vec<_> = found
            .iter()
            .take_while(|(d, _)| d == depth)
            .map(|(_, folder)| folder.clone())
            .collect();
        if tops.len() > 1 {
            let names: Vec<_> = tops.iter().map(|t| format!("`{}`", t.join("/"))).collect();
            warnings.push(tr!(
                "rules-many-tops",
                name = m.name.as_str(),
                folders = patchwork_core::i18n::or_list(&names)
            ));
            return Vec::new();
        }
        tops.pop().unwrap_or_default()
    }
}

/// What rules can match a mod by, besides its files.
struct Who<'a> {
    name: &'a str,
    /// Its id at its source.
    id: &'a str,
    /// What its source says it is, if it says.
    kind: Option<&'a str>,
    /// Its source's id.
    source: &'a str,
    /// For each rule, whether the mod has a file matching its `has`.
    has: &'a [bool],
}

impl<'a> Who<'a> {
    fn of(m: &'a InstalledMod) -> Self {
        Who {
            name: &m.name,
            id: &m.id,
            kind: m.kind.as_deref(),
            source: &m.source,
            has: &[],
        }
    }
}

/// For each of `rules`, whether a mod with these files has one matching its
/// `has`, worked out once per mod rather than for every file.
fn rules_had<'a>(
    rules: &[CompiledRule],
    files: impl Iterator<Item = &'a RelPath> + Clone,
) -> Vec<bool> {
    rules
        .iter()
        .map(|r| {
            r.has
                .as_ref()
                .is_some_and(|h| files.clone().any(|rel| h.is_match(rel.as_str())))
        })
        .collect()
}

/// Where the file at `rel` in the mod `who` goes.
fn place(rules: &[CompiledRule], who: &Who<'_>, rel: &RelPath) -> Result<Outcome, String> {
    let mod_name = who.name;
    let parts: Vec<_> = rel.components().collect();
    // Like r2modman, the outermost folder that any rule names claims the
    // file, so `config/plugins/x.cfg` is config even if plugins comes first.
    let dirs = &parts[..parts.len() - 1];
    let named = dirs.iter().position(|dir| {
        rules
            .iter()
            .filter_map(|r| r.folder.as_deref())
            .any(|f| f.eq_ignore_ascii_case(dir))
    });
    for (i, rule) in rules.iter().enumerate() {
        if !rule.files.is_match(rel.as_str())
            || rule.mods.as_ref().is_some_and(|m| !m.is_match(mod_name))
            || rule
                .kinds
                .as_ref()
                .is_some_and(|k| !who.kind.is_some_and(|kind| k.is_match(kind)))
            || rule
                .sources
                .as_ref()
                .is_some_and(|s| !s.is_match(who.source))
            || (rule.has.is_some() && !who.has.get(i).copied().unwrap_or(false))
        {
            continue;
        }
        let rest = match &rule.folder {
            None => &parts[..],
            Some(folder) => match named {
                Some(i) if parts[i].eq_ignore_ascii_case(folder) => &parts[i + 1..],
                _ => continue,
            },
        };
        if rest.len() <= rule.strip {
            continue;
        }
        if rule.skip {
            return Ok(Outcome::Skip);
        }
        let dst = rule
            .to
            .replace("{mod}", &mod_name.replace(['/', '\\'], "_"))
            .replace("{id}", &who.id.replace(['/', '\\'], "_"))
            .replace("{path}", &rest[rule.strip..].join("/"))
            .replace("{file}", rel.file_name());
        // `root:path`, or just a path in the game's folder.
        return dst.parse::<Dest>().map(Outcome::Place);
    }
    Ok(Outcome::Unmatched)
}

impl Deployer for RulesDeployer {
    fn kind(&self) -> &str {
        "rules"
    }

    fn settings(&self) -> Vec<SettingSpec> {
        vec![unmatched_setting()]
    }

    fn config_files(&self, ctx: &DeployContext<'_>) -> Result<Vec<ConfigDef>> {
        let config = self.game_config(ctx)?;
        let lookup = |id: &str| ctx.registry.data("rulesets", id).map(|e| &e.value);
        Ok(self.extras(&lookup, &config)?.config)
    }

    fn mod_folders(&self, ctx: &DeployContext<'_>) -> Result<ModFolders> {
        let config = self.game_config(ctx)?;
        let lookup = |id: &str| ctx.registry.data("rulesets", id).map(|e| &e.value);
        let mut extras = self.extras(&lookup, &config)?;
        add_new(&mut extras.mod_folders, config.mod_folders);
        add_new(&mut extras.generated, config.generated);
        let folders = extras
            .mod_folders
            .iter()
            .map(|f| {
                f.parse::<Dest>()
                    .map_err(|e| self.error(format!("bad mod folder `{f}`: {e}")))
            })
            .collect::<Result<_>>()?;
        Ok(ModFolders {
            folders,
            generated: extras.generated,
        })
    }

    fn plan(&self, ctx: &DeployContext<'_>, mods: &[InstalledMod]) -> Result<DesiredState> {
        let setup = self.load(ctx)?;
        let planned = || PLANNED.lock().unwrap_or_else(|e| e.into_inner());
        let mut desired = DesiredState::default();
        for m in mods {
            let key = PlanKey::of(&setup, m);
            let known = planned().get(&key).cloned();
            let part = match known {
                Some(part) => part,
                None => {
                    let mut part = DesiredState::default();
                    self.plan_mod(&setup, m, &mut part)?;
                    let part = Arc::new(part);
                    let mut planned = planned();
                    if planned.len() >= MAX_PLANNED {
                        planned.clear();
                    }
                    planned.insert(key, part.clone());
                    part
                }
            };
            desired.placements.extend(part.placements.iter().cloned());
            desired.warnings.extend(part.warnings.iter().cloned());
        }
        Ok(desired)
    }
}

#[cfg(test)]
mod tests;
