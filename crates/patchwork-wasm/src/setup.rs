//! Game setups. Their `plan` and `versions` can fetch (see `fetch`).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use async_trait::async_trait;
use patchwork_core::action::Fetch;
use patchwork_core::deploy::Os;
use patchwork_core::game_setup::{GameSetup, GameSetupContext, Install, Installed, Run};
use patchwork_core::provision::EnvValue;
use patchwork_core::{Error, Result};
use wasmtime::Store;

use crate::bindings::Extension as Bindings;
use crate::bindings::exports::patchwork::extension::meta::SetupInfo;
use crate::{Call, Env, Inner, rel, wit};

/// What's known of a path in the game's folder, to tell when it changes:
/// whether it's a folder, its size and its modification time, or none if
/// there's nothing there.
pub(crate) type Stamp = Option<(bool, u64, Option<SystemTime>)>;

pub(crate) fn stamp(path: &Path) -> Stamp {
    std::fs::metadata(path)
        .ok()
        .map(|m| (m.is_dir(), m.len(), m.modified().ok()))
}

/// What a status was found for: the call's context, and every file the
/// component read with what it was like then.
#[derive(PartialEq, Eq)]
struct StatusKey {
    dir: PathBuf,
    config: String,
    os: Os,
    wine: bool,
    reads: Vec<(PathBuf, Stamp)>,
}

pub(crate) struct WasmGameSetup {
    pub inner: Arc<Inner>,
    pub name: &'static str,
    pub info: SetupInfo,
    pub axis: Option<&'static str>,
    pub fetcher: Arc<dyn Fetch>,
    /// What `status` last found, kept until a file it read changes, since
    /// it's asked before every deploy.
    seen: Mutex<Option<(StatusKey, Installed)>>,
}

impl WasmGameSetup {
    pub fn new(inner: Arc<Inner>, info: SetupInfo, fetcher: Arc<dyn Fetch>) -> Self {
        let name: &'static str = Box::leak(info.name.clone().into_boxed_str());
        let axis = info
            .version_axis
            .clone()
            .map(|a| -> &'static str { Box::leak(a.into_boxed_str()) });
        Self {
            inner,
            name,
            info,
            axis,
            fetcher,
            seen: Mutex::new(None),
        }
    }

    fn error(&self, message: String) -> Error {
        self.inner.error(message)
    }

    /// Runs `f` on a fresh instance that can fetch and read the game's
    /// folder, `dir`.
    async fn fetching<R: Send + 'static>(
        &self,
        dir: &Path,
        f: impl FnOnce(&mut Store<Call>, &Bindings) -> wasmtime::Result<R> + Send + 'static,
    ) -> std::result::Result<R, String> {
        self.inner
            .fetching(&*self.fetcher, Some(dir.to_owned()), f)
            .await
    }
}

pub(crate) fn os(os: Os) -> wit::Os {
    match os {
        Os::Windows => wit::Os::Windows,
        Os::Linux => wit::Os::Linux,
        Os::Macos => wit::Os::Macos,
    }
}

fn setup_context(ctx: &GameSetupContext<'_>) -> wit::SetupContext {
    wit::SetupContext {
        game: ctx.game.id.clone(),
        config: ctx.config.to_string(),
        folder: ctx.path.display().to_string(),
        os: os(ctx.os),
        wine: ctx.wine,
    }
}

fn installed(i: wit::Installed) -> Installed {
    match i {
        wit::Installed::Missing => Installed::Missing,
        wit::Installed::Present(version) => Installed::Present { version },
    }
}

fn install(i: wit::Install) -> std::result::Result<Install, String> {
    Ok(Install {
        version: i.version,
        url: i.url,
        size: i.size,
        prefix: i.prefix,
        remove: i
            .remove
            .iter()
            .map(|p| rel(p))
            .collect::<std::result::Result<_, _>>()?,
        run: i
            .run
            .map(|r| {
                Ok::<_, String>(Run {
                    program: rel(&r.program)?,
                    args: r.args,
                    log: r.log.as_deref().map(rel).transpose()?,
                })
            })
            .transpose()?,
    })
}

#[async_trait]
impl GameSetup for WasmGameSetup {
    fn name(&self) -> String {
        self.info.title.clone()
    }

    fn page(&self) -> Option<String> {
        self.info.page.clone()
    }

    fn version_axis(&self) -> Option<&'static str> {
        self.axis
    }

    fn status(&self, ctx: &GameSetupContext<'_>) -> Result<Installed> {
        let wctx = setup_context(ctx);
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((key, installed)) = seen.as_ref()
            && key.dir == ctx.path
            && key.config == wctx.config
            && key.os == ctx.os
            && key.wine == ctx.wine
            && key.reads.iter().all(|(path, was)| stamp(path) == *was)
        {
            return Ok(installed.clone());
        }
        let env = Env {
            game_dir: Some(ctx.path),
            ..Env::default()
        };
        let (found, reads) = self
            .inner
            .call(env, None, |store, ext| {
                let found = ext.patchwork_extension_game_setup().call_status(
                    &mut *store,
                    self.name,
                    &wctx,
                )?;
                Ok((found, std::mem::take(&mut store.data_mut().reads)))
            })
            .map_err(|e| self.error(e))?;
        let found = installed(found.map_err(|e| self.error(e))?);
        *seen = Some((
            StatusKey {
                dir: ctx.path.to_owned(),
                config: wctx.config,
                os: ctx.os,
                wine: ctx.wine,
                reads,
            },
            found.clone(),
        ));
        Ok(found)
    }

    async fn plan(&self, ctx: &GameSetupContext<'_>, version: Option<&str>) -> Result<Install> {
        let wctx = setup_context(ctx);
        let name = self.name;
        let version = version.map(str::to_owned);
        let planned = self
            .fetching(ctx.path, move |store, ext| {
                ext.patchwork_extension_game_setup().call_plan(
                    store,
                    name,
                    &wctx,
                    version.as_deref(),
                )
            })
            .await
            .and_then(|r| r)
            .and_then(install)
            .map_err(|e| self.error(e))?;
        Ok(planned)
    }

    async fn versions(&self, ctx: &GameSetupContext<'_>) -> Result<Vec<EnvValue>> {
        let wctx = setup_context(ctx);
        let name = self.name;
        let values = self
            .fetching(ctx.path, move |store, ext| {
                ext.patchwork_extension_game_setup()
                    .call_versions(store, name, &wctx)
            })
            .await
            .and_then(|r| r)
            .map_err(|e| self.error(e))?;
        Ok(values
            .into_iter()
            .map(|v| EnvValue {
                value: v.value,
                note: v.note,
            })
            .collect())
    }

    fn is_version(&self, installed: &str, picked: &str) -> bool {
        self.inner
            .call(Env::default(), None, |store, ext| {
                ext.patchwork_extension_game_setup()
                    .call_is_version(store, self.name, installed, picked)
            })
            .unwrap_or(installed == picked)
    }
}
