//! Dependencies, replacements, compatibility and conflicts between mods.

use anyhow::{Context, Result, bail};
use patchwork_core::Patchwork;
use patchwork_core::compat::GameVersions;
use patchwork_core::conflicts::Conflicts;
use patchwork_core::lock::mod_key;
use patchwork_core::source::Need;

use crate::common::selected;

/// Each mod's conflicts, in load order, as how many files it shares with
/// each other mod, or every file of `only`'s.
pub(crate) fn print_conflicts(conflicts: &Conflicts, only: Option<&str>) {
    let files = |n: usize| {
        if n == 1 {
            "1 file".to_owned()
        } else {
            format!("{n} files")
        }
    };
    let by_mod = conflicts.by_mod();
    let shown: Vec<_> = by_mod
        .iter()
        .filter(|(name, _)| only.is_none_or(|only| only == *name))
        .collect();
    if shown.is_empty() {
        match only {
            Some(only) => println!("{only} doesn't provide any of the same files as other mods"),
            None => println!("no two mods provide the same file"),
        }
        return;
    }
    for (name, of) in &shown {
        if !of.matters() {
            continue;
        }
        let lost = if of.lost() {
            "  (every one of its files is overwritten by later mods)"
        } else {
            ""
        };
        println!("{name}{lost}");
        for (verb, list) in [
            ("overrides", &of.overrides),
            ("overridden by", &of.overridden_by),
        ] {
            for other in list {
                println!("  {verb} {} ({})", other.mod_name, files(other.files.len()));
                if only.is_some() {
                    for file in &other.files {
                        println!("    {file}");
                    }
                }
            }
        }
    }
    let identical = match shown.as_slice() {
        [(_, of)] if only.is_some() => of.identical,
        _ => conflicts.files.iter().filter(|f| f.identical).count(),
    };
    if identical > 0 {
        println!(
            "{} the same in every mod that has them, so they aren't listed",
            match identical {
                1 => "1 more file is".to_owned(),
                n => format!("{n} more files are"),
            }
        );
    }
}

#[derive(clap::Args)]
pub(crate) struct Supports {
    /// The mod, by name.
    name: String,
    /// Version ranges, any of which will do: `1.5.97`, `1.6.*`,
    /// `">=1.6.640 <1.7"`.
    versions: Vec<String>,
    /// Go back to what the mod's source says.
    #[arg(long, conflicts_with = "versions")]
    reset: bool,
}

/// `patchwork supports`.
pub(crate) fn supports(pw: &Patchwork, explicit: &Option<String>, args: Supports) -> Result<()> {
    let Supports {
        name,
        versions,
        reset,
    } = args;
    let (profile, mut loaded) = selected(pw, explicit)?;
    if reset || !versions.is_empty() {
        let versions = if reset {
            None
        } else {
            Some(GameVersions::try_from(versions).map_err(anyhow::Error::msg)?)
        };
        pw.set_game_versions(&profile, &name, versions)?;
        loaded = pw.load_profile(&profile)?;
    }
    let m = loaded
        .mods
        .iter()
        .find(|m| m.name == name)
        .with_context(|| format!("{} has no mod named `{name}`", loaded.label()))?;
    let locked = pw.load_lock(&profile)?.and_then(|lock| {
        let key = mod_key(&m.source, &m.id);
        lock.mods.into_iter().find(|l| l.key() == key)
    });
    match (&m.game_versions, locked.and_then(|l| l.game_versions)) {
        (Some(v), _) => println!("{name} works with {v} (set in the profile)"),
        (None, Some(v)) => println!("{name} works with {v} (going by its source)"),
        (None, None) => {
            println!("{name} works with any version, as far as patchwork knows")
        }
    }
    Ok(())
}

#[derive(clap::Args)]
pub(crate) struct Kind {
    /// The mod, by name.
    name: String,
    /// One of the game's kinds of mod, like `resourcepack`; without it,
    /// the ones the game has are listed.
    kind: Option<String>,
    /// Go back to what the mod's source says.
    #[arg(long, conflicts_with = "kind")]
    reset: bool,
}

/// `patchwork kind`.
pub(crate) fn kind(pw: &Patchwork, explicit: &Option<String>, args: Kind) -> Result<()> {
    let Kind { name, kind, reset } = args;
    let (profile, mut loaded) = selected(pw, explicit)?;
    if reset || kind.is_some() {
        pw.set_mod_kind(&profile, &name, kind)?;
        loaded = pw.load_profile(&profile)?;
    }
    let m = loaded
        .find(&name)
        .with_context(|| format!("{} has no mod named `{name}`", loaded.label()))?;
    let registry = pw.registry();
    let game = &registry.game(&loaded.game)?.value;
    let shown = |kind: &str| match game.kinds.get(kind) {
        Some(def) => format!("{} ({kind})", def.name),
        None => kind.to_owned(),
    };
    let locked = pw.load_lock(&profile)?.and_then(|lock| {
        let key = mod_key(&m.source, &m.id);
        lock.mods.into_iter().find(|l| l.key() == key)
    });
    match (&m.kind, locked.and_then(|l| l.kind)) {
        (Some(k), _) => println!("{name}: {}, set in the profile", shown(k)),
        (None, Some(k)) => println!("{name}: {}, going by its source", shown(&k)),
        (None, None) => println!("{name} has no kind; its files go by their names"),
    }
    if m.kind.is_none() && !reset {
        if game.kinds.is_empty() {
            println!("{} has no kinds of mod to pick from", game.name);
        } else {
            println!("Kinds {} has:", game.name);
            for (id, def) in &game.kinds {
                match &def.description {
                    Some(d) => println!("  {id}: {}, {d}", def.name),
                    None => println!("  {id}: {}", def.name),
                }
            }
        }
    }
    Ok(())
}

/// `patchwork deps`.
pub(crate) fn deps(pw: &Patchwork, explicit: &Option<String>, all: bool) -> Result<()> {
    let (profile, loaded) = selected(pw, explicit)?;
    let Some(lock) = pw.load_lock(&profile)? else {
        println!("{} isn't locked yet; run `patchwork lock`", loaded.label());
        return Ok(());
    };
    let info: Vec<_> = lock
        .dependency_info(&loaded)
        .into_iter()
        .filter(|i| all || !i.in_profile)
        .collect();
    if info.is_empty() {
        println!("{} has no dependencies", loaded.label());
    }
    for i in info {
        let what = match (&i.replaced_by, &i.version) {
            (Some(with), _) => format!("replaced by {with}"),
            (None, Some(version)) if i.pinned.is_some() => format!("{version} (pinned)"),
            (None, Some(version)) => version.clone(),
            (None, None) => String::new(),
        };
        let needed = if i.needed_by.is_empty() {
            String::new()
        } else {
            format!("  needed by {}", i.needed_by.join(", "))
        };
        let off = if i.disabled {
            " (turned off)"
        } else if i.needed_by.is_empty() || i.in_use {
            ""
        } else {
            " (disabled)"
        };
        println!("{}{off}  {what}  ({}){needed}", i.name, i.key);
    }
    Ok(())
}

/// `patchwork soft-deps`.
pub(crate) fn soft_deps(
    pw: &Patchwork,
    explicit: &Option<String>,
    name: Option<String>,
    missing: bool,
) -> Result<()> {
    let (profile, loaded) = selected(pw, explicit)?;
    let Some(lock) = pw.load_lock(&profile)? else {
        println!("{} isn't locked yet; run `patchwork lock`", loaded.label());
        return Ok(());
    };
    if let Some(name) = &name
        && loaded.find(name).is_none()
    {
        bail!("{} has no mod named `{name}`", loaded.label());
    }
    let provided = pw.provided(&loaded.game)?;
    let mut any = false;
    for m in loaded
        .mods
        .iter()
        .filter(|m| name.as_ref().is_none_or(|n| *n == m.name))
    {
        let soft: Vec<_> = pw
            .soft_dependencies(&lock, &loaded, &mod_key(&m.source, &m.id), &provided)
            .into_iter()
            .filter(|d| !missing || d.missing())
            .collect();
        if soft.is_empty() {
            continue;
        }
        any = true;
        println!("{}:", m.name);
        for d in soft {
            let need = match d.dependency.need {
                _ if d.left_out => "required, left out (`patchwork without --undo` puts it back)",
                Need::Optional => "optional",
                Need::Unknown => "maybe needed",
            };
            let status = match (&d.installed, d.ignored) {
                (Some(by), _) => format!("have ({by})"),
                (None, true) => "ignored".to_owned(),
                (None, false) => "missing".to_owned(),
            };
            let label = d.dependency.label();
            let place = d
                .dependency
                .key
                .as_deref()
                .or(d.dependency.url.as_deref())
                .filter(|p| *p != label)
                .map(|p| format!("  ({p})"))
                .unwrap_or_default();
            println!("  {label}{place}  {need}, {status}");
            if let Some(notes) = &d.dependency.notes {
                println!("    {notes}");
            }
        }
    }
    if !any {
        println!("nothing to show");
    }
    Ok(())
}

#[derive(clap::Args)]
pub(crate) struct Ignore {
    /// The mod that lists it, by name.
    name: String,
    /// The soft dependency, by name or `source:id`, as `soft-deps` lists it.
    dependency: String,
    /// Point it out again.
    #[arg(long)]
    undo: bool,
}

/// `patchwork ignore`.
pub(crate) fn ignore(pw: &Patchwork, explicit: &Option<String>, args: Ignore) -> Result<()> {
    let Ignore {
        name,
        dependency,
        undo,
    } = args;
    let (profile, loaded) = selected(pw, explicit)?;
    let m = loaded
        .find(&name)
        .with_context(|| format!("{} has no mod named `{name}`", loaded.label()))?;
    let provided = pw.provided(&loaded.game)?;
    let soft = pw
        .load_lock(&profile)?
        .map(|l| l.soft_dependencies(&loaded, &mod_key(&m.source, &m.id), &provided))
        .unwrap_or_default();
    let ident = soft
        .iter()
        .find(|d| d.ident == dependency || d.dependency.label() == dependency)
        .map(|d| d.ident.clone())
        .with_context(|| {
            format!("{name} lists nothing called `{dependency}`; see `patchwork soft-deps {name}`")
        })?;
    pw.set_ignored(&profile, &name, &ident, !undo)?;
    match undo {
        true => println!("{name}: pointing out {dependency} again"),
        false => println!("{name}: ignoring {dependency}"),
    }
    Ok(())
}

#[derive(clap::Args)]
pub(crate) struct Accept {
    /// The mod with the requirement, by name or `source:id`.
    name: String,
    /// The dependency it's about, by name or `source:id`.
    dependency: String,
    /// Point it out again.
    #[arg(long)]
    undo: bool,
}

/// `patchwork accept`.
pub(crate) fn accept(pw: &Patchwork, explicit: &Option<String>, args: Accept) -> Result<()> {
    let Accept {
        name,
        dependency,
        undo,
    } = args;
    let (profile, loaded) = selected(pw, explicit)?;
    let lock = pw
        .load_lock(&profile)?
        .with_context(|| format!("{} isn't locked yet", loaded.label()))?;
    let find = |given: &str| {
        lock.mods
            .iter()
            .find(|m| m.has_key(given) || m.name == given)
            .with_context(|| format!("{} has nothing locked called `{given}`", loaded.label()))
    };
    let m = find(&name)?;
    let dep = find(&dependency)?;
    let (key, dep_key) = (m.key(), dep.key());
    if undo {
        pw.set_accepted(&profile, &key, &dep_key, None)?;
        println!(
            "{}: pointing out what it needs of {} again",
            m.name, dep.name
        );
        return Ok(());
    }
    let req = m.requires.get(&dep_key).with_context(|| {
        format!(
            "{} doesn't need any particular version of {}",
            m.name, dep.name
        )
    })?;
    pw.set_accepted(&profile, &key, &dep_key, Some(req.clone()))?;
    let found = dep.version.as_deref().unwrap_or("the locked version");
    println!("{}: accepting {} {found}", m.name, dep.name);
    Ok(())
}

#[derive(clap::Args)]
pub(crate) struct Without {
    /// The mod that lists it, by name or `source:id`.
    name: String,
    /// The dependency, by `source:id` (or its name, if it's locked).
    dependency: String,
    /// Install it with the mod again.
    #[arg(long)]
    undo: bool,
}

/// `patchwork without`.
pub(crate) fn without(pw: &Patchwork, explicit: &Option<String>, args: Without) -> Result<()> {
    let Without {
        name,
        dependency,
        undo,
    } = args;
    let (profile, loaded) = selected(pw, explicit)?;
    let lock = pw.load_lock(&profile)?;
    let locked = lock.iter().flat_map(|l| &l.mods);
    // a mod that couldn't be locked for want of the dependency is only
    // in the profile, and the dependency nowhere
    let key_of = |given: &str| {
        if let Some(m) = loaded.find(given) {
            return Some(mod_key(&m.source, &m.id));
        }
        if let Some(m) = locked.clone().find(|m| m.name == given) {
            return Some(m.key());
        }
        given.contains(':').then(|| given.to_owned())
    };
    let key =
        key_of(&name).with_context(|| format!("{} has no mod called `{name}`", loaded.label()))?;
    let dep_key =
        key_of(&dependency).with_context(|| format!("give `{dependency}` as `source:id`"))?;
    pw.set_without(&profile, &key, &dep_key, !undo)?;
    match undo {
        true => println!("{name}: installing {dependency} with it again; run `patchwork lock`"),
        false => println!("{name}: going without {dependency}; run `patchwork lock`"),
    }
    Ok(())
}

#[derive(clap::Args)]
pub(crate) struct NotNeeded {
    /// The id the game knows the mod by (a Minecraft mod's `modId`, like
    /// `irons_lib`), as `patchwork status` names it.
    id: Option<String>,
    /// A mod that doesn't need it, by name (as `patchwork list` or `patchwork
    /// deps` names it). Every mod whose files say they need it, if none are
    /// given. Can be given more than once.
    #[arg(long = "mod", value_name = "NAME", requires = "id")]
    mods: Vec<String>,
    /// Point it out again.
    #[arg(long, requires = "id")]
    undo: bool,
}

/// `patchwork not-needed`.
pub(crate) fn not_needed(pw: &Patchwork, explicit: &Option<String>, args: NotNeeded) -> Result<()> {
    let NotNeeded { id, mods, undo } = args;
    let (profile, loaded) = selected(pw, explicit)?;
    let lock = pw.load_lock(&profile)?;
    let name_of = |key: &str| {
        loaded
            .mods
            .iter()
            .find(|m| mod_key(&m.source, &m.id) == key)
            .map(|m| m.name.clone())
            .or_else(|| {
                let locked = lock.iter().flat_map(|l| &l.mods);
                locked
                    .clone()
                    .find(|m| m.has_key(key))
                    .map(|m| m.name.clone())
            })
            .unwrap_or_else(|| key.to_owned())
    };
    let Some(id) = id else {
        if loaded.not_needed.is_empty() {
            println!("{} hasn't been told any mod isn't needed", loaded.label());
        }
        for (key, ids) in &loaded.not_needed {
            let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
            println!("{}: doesn't need {}", name_of(key), ids.join(", "));
        }
        return Ok(());
    };
    let changed = pw.set_not_needed(&profile, &id, &mods, !undo)?;
    let names: Vec<String> = changed.iter().map(|key| name_of(key)).collect();
    match (undo, names.is_empty()) {
        (false, true) => bail!(
            "no mod in {} needs `{id}`; see `patchwork status`",
            loaded.label()
        ),
        (true, true) => bail!("no mod in {} was said not to need `{id}`", loaded.label()),
        (false, false) => println!("{}: not pointing out {id} any more", names.join(", ")),
        (true, false) => println!("{}: pointing out {id} again", names.join(", ")),
    }
    Ok(())
}

#[derive(clap::Args)]
pub(crate) struct Replace {
    /// The mod to stand in, by name.
    name: String,
    /// The dependencies, by name as `deps` lists them, or as `source:id`.
    dependencies: Vec<String>,
    /// Stop it standing in for the dependencies given, or for all of
    /// them if none are.
    #[arg(long)]
    undo: bool,
}

/// `patchwork replace`.
pub(crate) async fn replace(
    pw: &Patchwork,
    explicit: &Option<String>,
    args: Replace,
) -> Result<()> {
    let Replace {
        name,
        dependencies,
        undo,
    } = args;
    let (profile, loaded) = selected(pw, explicit)?;
    let m = loaded
        .mods
        .iter()
        .find(|m| m.name == name)
        .with_context(|| format!("{} has no mod named `{name}`", loaded.label()))?;
    let lock = pw.load_lock(&profile)?;
    let key_of = |given: &String| {
        lock.iter()
            .flat_map(|l| &l.mods)
            .find(|m| m.name == *given)
            .map_or_else(|| given.clone(), |m| m.key())
    };
    if dependencies.is_empty() && !undo {
        if m.replaces.is_empty() {
            println!("{name} doesn't replace anything");
        }
        for key in &m.replaces {
            println!("{key}");
        }
        return Ok(());
    }
    let replaces: Vec<String> = if undo {
        let undone: Vec<String> = dependencies.iter().map(key_of).collect();
        m.replaces
            .iter()
            .filter(|k| !dependencies.is_empty() && !undone.contains(k))
            .cloned()
            .collect()
    } else {
        m.replaces.iter().cloned().chain(dependencies).collect()
    };
    pw.set_replaces(&profile, &name, &replaces)?;
    let lock = pw.lock(&profile, false).await?;
    let loaded = pw.load_profile(&profile)?;
    let info = lock.dependency_info(&loaded);
    let replaces = loaded
        .mods
        .iter()
        .find(|m| m.name == name)
        .map(|m| m.replaces.clone())
        .unwrap_or_default();
    if replaces.is_empty() {
        println!(
            "{name} doesn't replace anything ({} mods locked)",
            lock.mods.len()
        );
    } else {
        println!(
            "{name} replaces {} ({} mods locked)",
            replaces.join(", "),
            lock.mods.len()
        );
    }
    for key in replaces {
        if !info.iter().any(|i| i.key == key && !i.needed_by.is_empty()) {
            println!("  nothing needs {key}");
        }
    }
    Ok(())
}

/// `patchwork conflicts`.
pub(crate) fn conflicts(
    pw: &Patchwork,
    explicit: &Option<String>,
    name: Option<String>,
) -> Result<()> {
    let (profile, loaded) = selected(pw, explicit)?;
    if let Some(name) = &name
        && !loaded.mods.iter().any(|m| m.name == *name)
    {
        bail!("{} has no mod named `{name}`", loaded.label());
    }
    let conflicts = pw.conflicts(&profile)?;
    print_conflicts(&conflicts, name.as_deref());
    Ok(())
}
