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
use crate::settings::{SettingKind, SettingSpec, SettingState};

/// What games' setups call it.
pub const ID: &str = "java";

/// How much memory the game gets if neither its arguments nor the user
/// say. Mojang's launcher gives 2G, which mods soon outgrow; Prism gives
/// 4G.
const DEFAULT_MEMORY: &str = "4G";

const PROGRAM: SettingSpec = SettingSpec::new("program", "Java", SettingKind::Path)
    .help("The Java to run the game with, instead of the one patchwork downloaded for it or the system's.");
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
            Some(program) => PathBuf::from(program),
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
                None => system_java(ctx.setup.os).ok_or_else(|| {
                    let version = java.java.map_or(String::new(), |v| format!(" {v}"));
                    Fit::Missing(format!(
                        "{} needs Java{version}, and patchwork couldn't find it; install it, or set the Java runner's `program` to it",
                        ctx.game.name
                    ))
                })?,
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
        vec![
            unset(PROGRAM, None),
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

/// The system's Java, from `PATH`: `javaw` on Windows, so the game doesn't
/// open a console.
fn system_java(os: Os) -> Option<PathBuf> {
    let name = match os {
        Os::Windows => "javaw.exe",
        _ => "java",
    };
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join(name))
        .find(|p| p.is_file())
}
