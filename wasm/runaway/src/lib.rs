//! An extension whose check and build never finish, for `patchwork-wasm`'s
//! tests that a call is stopped once it's run too long, and a build once
//! its deploy is cancelled. Never published.

use std::hint::black_box;

use patchwork_ext::{
    BuildContext, Check, CheckContext, DeployContext, Deployer, DesiredState, Extension,
    InstalledMod, Problem, Registrar, Result,
};

pub struct Runaway;

impl Extension for Runaway {
    fn id(&self) -> &'static str {
        "runaway"
    }

    fn register(&self, ext: &mut Registrar) {
        ext.deployer(Forever).check("forever", Forever);
    }
}

patchwork_ext::export!(Runaway);

pub struct Forever;

/// Loops without calling the host, so only the host's time limits can stop
/// it.
fn spin() -> ! {
    let mut n = 0u64;
    loop {
        n = black_box(n.wrapping_add(1));
    }
}

impl Check for Forever {
    fn check(&self, _: &CheckContext, _: &[InstalledMod]) -> Vec<Problem> {
        spin()
    }
}

impl Deployer for Forever {
    fn kind(&self) -> &str {
        "runaway"
    }

    fn plan(&self, _: &DeployContext, _: &[InstalledMod]) -> Result<DesiredState> {
        Ok(DesiredState::default())
    }

    fn builds(&self, _: &DeployContext) -> bool {
        true
    }

    fn build(
        &self,
        _: &DeployContext,
        _: &BuildContext,
        _: &[InstalledMod],
    ) -> Result<DesiredState> {
        spin()
    }
}
