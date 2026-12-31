//! Calls that run too long are stopped (see `limits`), using
//! `wasm/runaway`, whose check and build never finish.

use std::sync::Arc;
use std::time::{Duration, Instant};

use patchwork_core::cancel::Cancel;

use super::tests::component;
use super::{Env, WasmExtension, context, limits};

fn runaway(busy: Duration) -> WasmExtension {
    let mut ext = WasmExtension::load(&component("runaway")).unwrap();
    Arc::get_mut(&mut ext.inner).unwrap().busy_ticks =
        (busy.as_millis() / limits::TICK.as_millis()) as u64;
    ext
}

#[test]
fn a_check_that_never_finishes_is_stopped() {
    let ext = runaway(Duration::from_millis(500));
    let started = Instant::now();
    let err = ext
        .inner
        .call(Env::default(), None, |store, ext| {
            ext.patchwork_extension_check().call_check(
                store,
                "forever",
                &context("test", &toml::Table::new()),
                &[],
            )
        })
        .unwrap_err();
    let took = started.elapsed();
    assert!(err.contains("stopped after keeping busy for"), "{err}");
    assert!(took >= Duration::from_millis(500), "{took:?}");
    assert!(took < Duration::from_secs(5), "{took:?}");
}

#[test]
fn a_build_runs_until_its_deploy_is_cancelled() {
    // a limit far below how long the build runs, which builds don't have
    let ext = runaway(Duration::from_millis(100));
    let tmp = tempfile::tempdir().unwrap();
    let (out, cache) = (tmp.path().join("out"), tmp.path().join("cache"));
    let cancel = Cancel::default();
    let started = Instant::now();
    let err = std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(Duration::from_secs(1));
            cancel.cancel();
        });
        let env = Env {
            cancel: Some(&cancel),
            ..Env::default()
        };
        ext.inner
            .call(env, Some((&out, &cache)), |store, ext| {
                ext.patchwork_extension_deployer().call_build(
                    store,
                    "runaway",
                    &context("test", &toml::Table::new()),
                    &[],
                )
            })
            .unwrap_err()
    });
    let took = started.elapsed();
    assert!(err.contains("cancelled"), "{err}");
    assert!(took >= Duration::from_secs(1), "{took:?}");
    assert!(took < Duration::from_secs(5), "{took:?}");
}
