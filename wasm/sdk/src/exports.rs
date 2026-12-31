//! What the component exports: the WIT interfaces, answered by the
//! extension that [`export!`](crate::export) names.

use std::path::Path;

use crate::bindings::exports::patchwork::extension::{check, deployer, meta, mod_transform};
use crate::bindings::patchwork::extension::types as wit;
use crate::{
    BuildContext, CheckContext, DeployContext, DesiredState, GameFiles, InstalledMod, ModContext,
    ModFile, ModPeek, Problem, RelPath, Severity, Src, loaded,
};

#[doc(hidden)]
pub struct Exports;

fn table(toml: &str) -> Result<toml::Table, String> {
    toml.parse::<toml::Table>()
        .map_err(|e| format!("bad config from patchwork: {e}"))
}

fn installed(m: wit::InstalledMod) -> Result<InstalledMod, String> {
    Ok(InstalledMod {
        name: m.name,
        source: m.source,
        id: m.id,
        version: m.version,
        hash: m.hash,
        files: m
            .files
            .into_iter()
            .map(|f| {
                Ok(ModFile {
                    rel: RelPath::new(&f.rel)?,
                })
            })
            .collect::<Result<_, String>>()?,
        kind: m.kind,
        state: m.state.as_deref().map(table).transpose()?,
    })
}

fn mods(mods: Vec<wit::InstalledMod>) -> Result<Vec<InstalledMod>, String> {
    mods.into_iter().map(installed).collect()
}

fn desired(d: DesiredState) -> wit::DesiredState {
    wit::DesiredState {
        placements: d
            .placements
            .into_iter()
            .map(|p| wit::Placement {
                dst: wit::Dest {
                    root: p.dst.root,
                    path: p.dst.path.0,
                },
                src: match p.src {
                    Src::Mod { hash, rel } => wit::Src::FromMod(wit::ModSrc { hash, rel: rel.0 }),
                    Src::Built(rel) => wit::Src::Built(rel.0),
                },
                mod_name: p.mod_name,
            })
            .collect(),
        warnings: d.warnings,
    }
}

fn deploy_context(ctx: wit::Context) -> Result<DeployContext, String> {
    Ok(DeployContext {
        game: ctx.game,
        config: table(&ctx.config)?,
    })
}

fn deployer(kind: &str) -> Result<&'static dyn crate::Deployer, String> {
    loaded()
        .registered
        .deployers
        .iter()
        .find(|d| d.kind() == kind)
        .map(|d| &**d)
        .ok_or_else(|| format!("no deployer `{kind}`"))
}

impl meta::Guest for Exports {
    fn id() -> String {
        loaded().ext.id().to_owned()
    }

    fn state_version() -> u32 {
        loaded().ext.state_version()
    }

    fn hooks() -> meta::Registered {
        let r = &loaded().registered;
        meta::Registered {
            deployers: r.deployers.iter().map(|d| d.kind().to_owned()).collect(),
            checks: r.checks.iter().map(|(n, _)| (*n).to_owned()).collect(),
            transforms: r.transforms.iter().map(|(n, _)| (*n).to_owned()).collect(),
        }
    }

    fn messages() -> Vec<(String, String)> {
        loaded()
            .ext
            .messages()
            .iter()
            .map(|(lang, ftl)| ((*lang).to_owned(), (*ftl).to_owned()))
            .collect()
    }
}

impl deployer::Guest for Exports {
    fn plan(
        kind: String,
        ctx: wit::Context,
        ms: Vec<wit::InstalledMod>,
    ) -> Result<wit::DesiredState, String> {
        let d = deployer(&kind)?;
        let plan = d.plan(&deploy_context(ctx)?, &mods(ms)?).map_err(|e| e.0)?;
        Ok(desired(plan))
    }

    fn builds(kind: String, ctx: wit::Context) -> bool {
        match (deployer(&kind), deploy_context(ctx)) {
            (Ok(d), Ok(ctx)) => d.builds(&ctx),
            _ => false,
        }
    }

    fn build(
        kind: String,
        ctx: wit::Context,
        ms: Vec<wit::InstalledMod>,
    ) -> Result<wit::DesiredState, String> {
        let d = deployer(&kind)?;
        let build = BuildContext {
            game: GameFiles(()),
            out: Path::new("/out"),
            cache: Path::new("/cache"),
        };
        let built = d
            .build(&deploy_context(ctx)?, &build, &mods(ms)?)
            .map_err(|e| e.0)?;
        Ok(desired(built))
    }

    fn fingerprint(kind: String, ctx: wit::Context) -> Result<Option<Vec<u8>>, String> {
        let d = deployer(&kind)?;
        let hash = d
            .fingerprint(&deploy_context(ctx)?, &GameFiles(()))
            .map_err(|e| e.0)?;
        Ok(hash.map(|h| h.0))
    }
}

fn problem(p: Problem) -> wit::Problem {
    wit::Problem {
        severity: match p.severity {
            Severity::Notice => wit::Severity::Notice,
            Severity::Warning => wit::Severity::Warning,
            Severity::Error => wit::Severity::Error,
        },
        mods: p.mods,
        list: p.list,
        message: p.message,
    }
}

impl check::Guest for Exports {
    fn check(name: String, ctx: wit::Context, ms: Vec<wit::InstalledMod>) -> Vec<wit::Problem> {
        let Some((_, check)) = loaded().registered.checks.iter().find(|(n, _)| *n == name) else {
            return vec![problem(Problem::error(format!("no check `{name}`")))];
        };
        let (config, ms) = match (table(&ctx.config), mods(ms)) {
            (Ok(config), Ok(ms)) => (config, ms),
            (Err(e), _) | (_, Err(e)) => return vec![problem(Problem::error(e))],
        };
        let ctx = CheckContext {
            game: ctx.game,
            config,
            files: GameFiles(()),
        };
        check.check(&ctx, &ms).into_iter().map(problem).collect()
    }
}

fn transform(name: &str) -> Result<&'static dyn crate::ModTransform, String> {
    loaded()
        .registered
        .transforms
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, t)| &**t)
        .ok_or_else(|| format!("no mod transform `{name}`"))
}

impl mod_transform::Guest for Exports {
    fn applies(name: String, ctx: wit::Context, m: wit::ModPeek) -> bool {
        let (Ok(t), Ok(config)) = (transform(&name), table(&ctx.config)) else {
            return false;
        };
        let ctx = ModContext {
            game: ctx.game,
            config,
            state: toml::Table::new(),
        };
        t.applies(
            &ctx,
            &ModPeek {
                name: m.name,
                kind: m.kind,
            },
        )
    }

    fn transform(
        name: String,
        ctx: wit::Context,
        m: wit::InstalledMod,
    ) -> Result<wit::Transformed, String> {
        let t = transform(&name)?;
        let m = installed(m)?;
        let ctx = ModContext {
            game: ctx.game,
            config: table(&ctx.config)?,
            state: m.state.clone().unwrap_or_default(),
        };
        let done = t.transform(&ctx, &m).map_err(|e| e.0)?;
        Ok(wit::Transformed {
            files: done.files.into_iter().map(|(a, b)| (a.0, b.0)).collect(),
            warnings: done.warnings,
        })
    }
}
