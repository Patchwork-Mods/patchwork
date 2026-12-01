//! The `java` runner: starts a game that a provisioner set up to be run
//! with Java (see [`crate::provision::JavaLaunch`]), in a profile's
//! instance, as the account it's signed in as.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::runner::{Fit, RunContext, Runner, fill, unset};
use super::{Launch, Via};
use crate::Result;
use crate::deploy::Os;
use crate::provision::{self, JavaLaunch};
use crate::settings::{SettingKind, SettingSpec, SettingState, Suggestion};

pub mod detect;

/// What games' setups call it.
pub const ID: &str = "java";

/// How much memory the game gets if neither its arguments nor the user
/// say. Mojang's launcher gives 2G, which mods soon outgrow; Prism gives
/// 4G.
const DEFAULT_MEMORY: &str = "4G";

const PROGRAM: SettingSpec = SettingSpec::new("program", "Java", SettingKind::Path)
    .help("The Java to run the game with, or its folder. Automatic is the one patchwork downloaded for the game, or else an installed Java of the version the game needs.");
const MEMORY: SettingSpec = SettingSpec::new("memory", "Memory", SettingKind::Text)
    .help("The most memory the game can use, as Java takes it: 4G, or 4096M.");
const ARGS: SettingSpec = SettingSpec::new("args", "Java arguments", SettingKind::Text)
    .help("More arguments for Java, separated by spaces, such as -XX:+UseZGC.");

/// A game set up by a provisioner, as the `java` runner is given it.
#[derive(Debug, Clone, Copy)]
pub struct Provisioned<'a> {
    pub launch: &'a provision::Launch,
    /// The folder the setup's files were downloaded to.
    pub runtime: &'a Path,
    /// Placeholders from whatever starts it: the account it's signed in
    /// as, say.
    pub vars: &'a BTreeMap<String, String>,
}

pub(super) struct Java;

/// The Java to start it with, and whether it's the system's.
struct Found<'a> {
    java: &'a JavaLaunch,
    runtime: &'a Path,
    vars: &'a BTreeMap<String, String>,
    exe: PathBuf,
}

impl Java {
    fn find<'a>(ctx: &'a RunContext<'_>) -> std::result::Result<Found<'a>, Fit> {
        let Some(provisioned) = ctx.provisioned else {
            return Err(Fit::Unsuited(
                "Java only starts games that patchwork set up itself".to_owned(),
            ));
        };
        #[allow(unreachable_patterns)] // more ways will come
        let java = match provisioned.launch {
            provision::Launch::Java(java) => java,
            _ => {
                return Err(Fit::Unsuited(format!(
                    "{} isn't set up to be run with Java",
                    ctx.game.name
                )));
            }
        };
        let exe = match ctx.setup.setting(ID, PROGRAM.key) {
            // the Java's own folder will do as well as its program
            Some(program) => {
                let program = PathBuf::from(program);
                match detect::exe_in(&program) {
                    Some(exe) if program.is_dir() => exe,
                    _ => program,
                }
            }
            None => match &java.java_exe {
                Some(exe) => {
                    let exe = exe.under(provisioned.runtime);
                    if !exe.is_file() {
                        return Err(Fit::Missing(format!(
                            "the Java patchwork downloaded for {} isn't at {} any more; set the game up again",
                            ctx.game.name,
                            exe.display()
                        )));
                    }
                    exe
                }
                None => installed_java(ctx, java.java)?,
            },
        };
        Ok(Found {
            java,
            runtime: provisioned.runtime,
            vars: provisioned.vars,
            exe,
        })
    }
}

impl Runner for Java {
    fn id(&self) -> &str {
        ID
    }

    fn name(&self) -> &str {
        "Java"
    }

    fn settings(&self) -> Vec<SettingState> {
        self.settings_for(None)
    }

    fn settings_for(&self, provisioned: Option<Provisioned<'_>>) -> Vec<SettingState> {
        let installed = detect::installed();
        let downloaded = provisioned.map_or_else(Vec::new, |p| detect::downloaded(p.runtime));
        let java = provisioned.and_then(|p| match p.launch {
            provision::Launch::Java(java) => Some((java, p.runtime)),
            #[allow(unreachable_patterns)] // more ways will come
            _ => None,
        });
        let automatic = java.map(|(java, runtime)| automatic(java, runtime, &installed));
        let suggestions = downloaded
            .iter()
            .map(|java| {
                (
                    java,
                    format!("Java {}, downloaded by patchwork", java.version),
                )
            })
            .chain(
                installed
                    .iter()
                    .filter(|java| java.runs_here())
                    .map(|java| (java, java.label())),
            )
            .map(|(java, label)| Suggestion {
                label,
                value: java.exe.to_string_lossy().into_owned(),
            })
            .collect();
        vec![
            SettingState {
                suggestions,
                automatic,
                ..unset(PROGRAM, None)
            },
            unset(MEMORY, Some(DEFAULT_MEMORY)),
            unset(ARGS, None),
        ]
    }

    fn check(&self, ctx: &RunContext<'_>) -> Fit {
        Self::find(ctx).map_or_else(|fit| fit, |_| Fit::Ready)
    }

    fn plan(&self, ctx: &RunContext<'_>) -> Result<Launch> {
        let found = Self::find(ctx).map_err(Fit::into_error)?;
        let java = found.java;
        let instance = &ctx.setup.install;
        let separator = java.vars.get("classpath_separator").map_or(
            match ctx.setup.os {
                Os::Windows => ";",
                _ => ":",
            },
            String::as_str,
        );
        let classpath = java
            .classpath
            .iter()
            .map(|p| p.under(found.runtime).to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(separator);

        let mut vars = java.vars.clone();
        for (key, dir) in &java.dirs {
            vars.insert(
                key.clone(),
                dir.under(found.runtime).to_string_lossy().into_owned(),
            );
        }
        vars.extend(found.vars.iter().map(|(k, v)| (k.clone(), v.clone())));
        vars.insert("classpath".to_owned(), classpath);
        vars.insert(
            "game_directory".to_owned(),
            instance.to_string_lossy().into_owned(),
        );
        vars.insert("launcher_name".to_owned(), "patchwork".to_owned());
        vars.insert(
            "launcher_version".to_owned(),
            env!("CARGO_PKG_VERSION").to_owned(),
        );

        let memory = ctx.setup.setting(ID, MEMORY.key).map(str::trim);
        let mut args = Vec::new();
        let own_memory = java.jvm_args.iter().any(|a| a.starts_with("-Xmx"));
        match memory.filter(|m| !m.is_empty()) {
            Some(memory) => args.push(format!("-Xmx{memory}")),
            None if !own_memory => args.push(format!("-Xmx{DEFAULT_MEMORY}")),
            None => {}
        }
        args.extend(
            java.jvm_args
                .iter()
                // the user's memory setting takes the place of the setup's
                .filter(|a| memory.is_none_or(str::is_empty) || !a.starts_with("-Xmx"))
                .map(|a| fill(a, &vars)),
        );
        if let Some(extra) = ctx.setup.setting(ID, ARGS.key) {
            args.extend(extra.split_whitespace().map(str::to_owned));
        }
        args.push(java.main_class.clone());
        args.extend(java.game_args.iter().map(|a| fill(a, &vars)));
        args.extend(ctx.args.iter().cloned());

        // Downloaded Java, and the game's native libraries whichever Java
        // runs them, expect the usual Linux file layout.
        let (program, args) = match &ctx.setup.fhs {
            Some(fhs) => {
                args.insert(0, found.exe.to_string_lossy().into_owned());
                (fhs.clone(), args)
            }
            None => (found.exe.clone(), args),
        };
        Ok(Launch {
            option: ctx.option.to_owned(),
            via: Via::Java { java: found.exe },
            program,
            args,
            env: ctx.env.clone(),
            cwd: instance.clone(),
            prefix_overrides: None,
        })
    }
}

/// What the Java setting comes to unset, for a game set up as `java` in
/// `runtime`: the Java patchwork downloaded for it, or else the installed
/// one [`installed_java`] would pick.
fn automatic(java: &JavaLaunch, runtime: &Path, installed: &[detect::Installed]) -> String {
    if let Some(exe) = &java.java_exe {
        let exe = exe.under(runtime);
        let home = exe.parent().and_then(Path::parent);
        return match home.and_then(detect::probe) {
            Some(found) => format!("Java {}, downloaded by patchwork", found.version),
            None if exe.is_file() => "the Java patchwork downloaded".to_owned(),
            None => {
                "the Java patchwork downloaded, which is missing; set the game up again".to_owned()
            }
        };
    }
    let on_path = detect::on_path();
    match detect::pick(installed, java.java, on_path.as_deref()) {
        Some(found) => found.label(),
        None if java.java.is_none() && on_path.is_some() => "the system's Java".to_owned(),
        None => match java.java {
            Some(v) => format!("none found; needs Java {v}"),
            None => "none found".to_owned(),
        },
    }
}

/// An installed Java for something that needs Java `wanted` (see
/// [`detect::pick`]), or why there's none.
fn installed_java(ctx: &RunContext<'_>, wanted: Option<u32>) -> std::result::Result<PathBuf, Fit> {
    let installed = detect::installed();
    let on_path = detect::on_path();
    if let Some(java) = detect::pick(&installed, wanted, on_path.as_deref()) {
        return Ok(java.exe.clone());
    }
    // one patchwork couldn't tell the version of is better than none
    if wanted.is_none()
        && let Some(exe) = on_path
    {
        return Ok(exe);
    }
    let version = wanted.map_or(String::new(), |v| format!(" {v}"));
    let found: Vec<_> = installed
        .iter()
        .map(|j| format!("{} at {}", j.label(), j.home.display()))
        .collect();
    let found = match found.is_empty() {
        true => "couldn't find any".to_owned(),
        false => format!("only found {}", found.join(", ")),
    };
    Err(Fit::Missing(format!(
        "{} needs Java{version}, and patchwork {found}; install it, or set the Java runner's `program` to it",
        ctx.game.name
    )))
}
