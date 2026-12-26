//! SMF 3's conditions: Rune expressions, as its manifests' options and
//! requirements give them, like
//! `mod_enabled("Author.SomeMod@1.0.0") && game.platform == Platform::Steam`.
//!
//! What a condition can use is what SMF 3 gives its conditions:
//!
//! - `mod_enabled(reference)`: whether a mod (`Id@range`, see
//!   [`crate::version`]) is being deployed, in a version the range takes in.
//! - `mod_option(reference, option)`: that mod's option's setting as SMF 3
//!   keeps it (see [`crate::manifest3::Options3::stored_values`]), as
//!   `Some(value)`, or `None` if the mod isn't being deployed or keeps no
//!   such setting.
//! - `game.platform`, compared with `Platform::Steam`, `Epic`, `Microsoft`
//!   or `GOG`, and `game.version`, compared with `GlacierGame::H3` and the
//!   rest. Here they're plain strings, and the platform is `"unknown"` if
//!   patchwork can't tell it.
//! - `config`, SMF's settings: `mod_options` (by mod id and option id, each
//!   with its `value`) and `deploy_order` (mod ids) from the mods being
//!   deployed, and SMF's defaults for `skip_intro`, `developer_mode`,
//!   `ui_locale` and `boot_scene`, which patchwork has no settings for.
//!
//! SMF 3 also installs its scripting API, which conditions could reach
//! but have no reason to; a condition using it fails to compile, and says
//! so.
//!
//! Rune scripts run sandboxed, and each condition only gets so many
//! instructions, so one that loops forever fails rather than hanging.

use std::cell::OnceCell;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use rune::runtime::{RuntimeContext, budget};
use rune::{Context, Diagnostics, Module, Source, Sources, Unit, Vm};
use serde_json::{Map, Value as Json, json};

use crate::env::{Env, ModState};
use crate::version::{refers_to, split_ref};

/// How many instructions a condition gets.
const BUDGET: usize = 1_000_000;

struct Engine {
    context: Context,
    runtime: Arc<RuntimeContext>,
}

static ENGINE: LazyLock<Result<Engine, String>> =
    LazyLock::new(|| engine().map_err(|e| format!("Rune couldn't be set up: {e}")));

fn engine() -> Result<Engine, rune::support::Error> {
    let mut context = Context::with_default_modules()?;
    let mut helpers = Module::new();
    helpers
        .function("__ref_id", |reference: &str| {
            split_ref(reference).0.to_owned()
        })
        .build()?;
    helpers
        .function(
            "__ref_matches",
            |reference: &str, id: &str, version: &str| {
                refers_to(
                    reference,
                    id,
                    crate::version::parse_version(version).as_ref(),
                )
            },
        )
        .build()?;
    context.install(helpers)?;
    let mut platform = Module::with_crate("Platform")?;
    for (name, value) in [
        ("Steam", "steam"),
        ("Epic", "epic"),
        ("Microsoft", "microsoft"),
        ("GOG", "gog"),
    ] {
        platform.constant(name, value).build()?;
    }
    context.install(platform)?;
    let mut games = Module::with_crate("GlacierGame")?;
    for (name, value) in [("H1", "h1"), ("H2", "h2"), ("H3", "h3"), ("FL", "fl")] {
        games.constant(name, value).build()?;
    }
    context.install(games)?;
    let runtime = Arc::new(context.runtime()?);
    Ok(Engine { context, runtime })
}

/// A condition compiled, or why it can't be.
type Compiled = Result<Arc<Unit>, String>;

/// Conditions compiled so far, by their text.
static UNITS: LazyLock<Mutex<HashMap<String, Compiled>>> = LazyLock::new(Default::default);

/// The condition inside a function that gives it its helpers.
fn source(condition: &str) -> String {
    format!(
        "pub fn main(game, mods, mod_options, deploy_order) {{
    let config = #{{
        skip_intro: false,
        developer_mode: false,
        ui_locale: \"en\",
        boot_scene: None,
        deploy_order: deploy_order,
        mod_options: mod_options,
    }};
    let mod_enabled = |reference| __find(mods, reference).is_some();
    let mod_option = |reference, option| match __find(mods, reference) {{
        Some(m) => m.options.get(option),
        None => None,
    }};
    {condition}
}}

fn __find(mods, reference) {{
    let id = __ref_id(reference);
    match mods.get(id) {{
        Some(m) => if __ref_matches(reference, id, m.version) {{ Some(m) }} else {{ None }},
        None => None,
    }}
}}
"
    )
}

fn compile(condition: &str) -> Compiled {
    let mut units = UNITS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(unit) = units.get(condition) {
        return unit.clone();
    }
    let unit = compile_now(condition);
    units.insert(condition.to_owned(), unit.clone());
    unit
}

fn compile_now(condition: &str) -> Compiled {
    let engine = ENGINE.as_ref()?;
    let mut sources = Sources::new();
    sources
        .insert(Source::memory(source(condition)).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let mut diagnostics = Diagnostics::new();
    let unit = rune::prepare(&mut sources)
        .with_context(&engine.context)
        .with_diagnostics(&mut diagnostics)
        .build();
    let fatal: Vec<String> = diagnostics
        .diagnostics()
        .iter()
        .filter_map(|d| match d {
            rune::diagnostics::Diagnostic::Fatal(f) => Some(f.to_string()),
            _ => None,
        })
        .collect();
    match unit {
        Ok(unit) => Ok(Arc::new(unit)),
        Err(_) if !fatal.is_empty() => Err(fatal.join("; ")),
        Err(e) => Err(e.to_string()),
    }
}

/// Decides conditions for one mod.
pub struct Checker<'a> {
    pub env: &'a Env,
    /// The mod the conditions are its, by id, with its options as they're
    /// being set rather than as they're saved.
    own: Option<(&'a str, &'a ModState)>,
    /// The arguments to `main` in [`source`] as Rune values, made when
    /// first needed.
    args: OnceCell<Result<[rune::Value; 4], String>>,
}

impl<'a> Checker<'a> {
    pub fn new(env: &'a Env, own: Option<(&'a str, &'a ModState)>) -> Self {
        Self {
            env,
            own,
            args: OnceCell::new(),
        }
    }

    fn args(&self) -> Result<[rune::Value; 4], String> {
        let to_rune = |json: Json| -> Result<rune::Value, String> {
            serde_json::from_value(json).map_err(|e| e.to_string())
        };
        self.args
            .get_or_init(|| {
                let mods = self.mods();
                let mod_options: Map<String, Json> = mods
                    .iter()
                    .map(|(id, m)| {
                        let options: Map<String, Json> = m["options"]
                            .as_object()
                            .into_iter()
                            .flatten()
                            .map(|(o, v)| (o.clone(), json!({ "value": v })))
                            .collect();
                        (id.clone(), Json::Object(options))
                    })
                    .collect();
                Ok([
                    to_rune(json!({
                        "platform": self.env.platform.name().unwrap_or("unknown"),
                        "version": "h3",
                    }))?,
                    to_rune(Json::Object(mods))?,
                    to_rune(Json::Object(mod_options))?,
                    to_rune(json!(self.env.order))?,
                ])
            })
            .clone()
    }

    /// The mods, as `mods` in [`source`]: by id, each with its version
    /// (`""` if it has none) and options.
    fn mods(&self) -> Map<String, Json> {
        let state = |s: &ModState| {
            json!({
                "version": s.version.as_ref().map(ToString::to_string).unwrap_or_default(),
                "options": s.values,
            })
        };
        let mut mods: Map<String, Json> = self
            .env
            .mods
            .iter()
            .map(|(id, s)| (id.clone(), state(s)))
            .collect();
        if let Some((id, s)) = self.own {
            mods.insert(id.to_owned(), state(s));
        }
        mods
    }

    /// Whether the mod `reference` is to is being deployed.
    pub fn mod_enabled(&self, reference: &str) -> bool {
        if let Some((id, s)) = self.own
            && refers_to(reference, id, s.version.as_ref())
        {
            return true;
        }
        self.env.find(reference).is_some()
    }

    /// Whether `condition` holds.
    pub fn check(&self, condition: &str) -> Result<bool, String> {
        let unit = compile(condition)?;
        let engine = ENGINE.as_ref()?;
        let [game, mods, mod_options, order] = self.args()?;
        let mut vm = Vm::new(engine.runtime.clone(), unit);
        let output = budget::with(BUDGET, || {
            vm.call(["main"], (game, mods, mod_options, order))
        })
        .call()
        .map_err(|e| e.to_string())?;
        rune::from_value::<bool>(output)
            .map_err(|_| "it doesn't come out as true or false".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::env::Platform;

    fn env() -> Env {
        let mut env = Env {
            platform: Platform::Steam,
            ..Env::default()
        };
        let mut values = Map::new();
        values.insert("install-black".into(), json!("install-black-ruderuby"));
        values.insert("strength".into(), json!(5.0));
        values.insert("on".into(), json!(true));
        env.mods.insert(
            "Jojje.AdidasTracksuit".into(),
            ModState {
                version: semver::Version::parse("2.1.3").ok(),
                values,
            },
        );
        env.mods.insert(
            "BurnTheWitch.HeritageUI".into(),
            ModState {
                version: semver::Version::parse("14.0.3").ok(),
                values: Map::new(),
            },
        );
        env
    }

    #[test]
    fn documented_helpers() {
        let env = env();
        let checker = Checker::new(&env, None);
        let check = |c: &str| checker.check(c).unwrap_or_else(|e| panic!("{c}: {e}"));
        assert!(check(r#"mod_enabled("Jojje.AdidasTracksuit@2.1.0")"#));
        assert!(!check(r#"mod_enabled("Jojje.AdidasTracksuit@3.0.0")"#));
        assert!(!check("!mod_enabled(`BurnTheWitch.HeritageUI@14.0.3`)"));
        assert!(check(r#"!mod_enabled("Some.Other@1.0.0")"#));
        assert!(check(
            r#"mod_option("Jojje.AdidasTracksuit@2.1.0", "install-black") == Some("install-black-ruderuby")"#
        ));
        assert!(!check(
            r#"mod_option("Jojje.AdidasTracksuit@2.1.0", "install-black") == Some("install-black-dni") || mod_option("Jojje.AdidasTracksuit@2.1.0", "nope") == Some("x")"#
        ));
        assert!(check(
            r#"mod_option("Jojje.AdidasTracksuit@2.1.0", "on") == Some(true)"#
        ));
        assert!(check(
            r#"mod_option("Jojje.AdidasTracksuit@2.1.0", "strength") == Some(5.0)"#
        ));
        assert!(check(r#"mod_option("Missing.Mod@1.0.0", "on") == None"#));
        assert!(check(
            r#"mod_enabled("BurnTheWitch.HeritageUI@14.0.3") && game.platform == Platform::Steam"#
        ));
        assert!(!check("game.platform == Platform::Epic"));
        assert!(!check("game.platform == Platform::GOG"));
        assert!(check("game.version == GlacierGame::H3"));
        // References need a version, as in SMF 3.
        assert!(!check(r#"mod_enabled("BurnTheWitch.HeritageUI")"#));
    }

    #[test]
    fn config_has_the_mods_options_and_smfs_defaults() {
        let mut env = env();
        env.order = vec![
            "BurnTheWitch.HeritageUI".into(),
            "Jojje.AdidasTracksuit".into(),
        ];
        let checker = Checker::new(&env, None);
        let check = |c: &str| checker.check(c).unwrap_or_else(|e| panic!("{c}: {e}"));
        assert!(check(
            r#"config.mod_options["Jojje.AdidasTracksuit"]["install-black"].value == "install-black-ruderuby""#
        ));
        assert!(check(
            r#"config.deploy_order[0] == "BurnTheWitch.HeritageUI""#
        ));
        assert!(check("!config.skip_intro && !config.developer_mode"));
        assert!(check("config.boot_scene == None"));
    }

    #[test]
    fn own_options_are_the_ones_being_set() {
        let env = env();
        let mut own = ModState {
            version: semver::Version::parse("1.0.0").ok(),
            ..ModState::default()
        };
        own.values.insert("a".into(), json!("b"));
        let checker = Checker::new(&env, Some(("Me.Mod", &own)));
        assert!(
            checker
                .check(r#"mod_option("Me.Mod@1.0.0", "a") == Some("b")"#)
                .unwrap()
        );
        assert!(checker.mod_enabled("Me.Mod@1.0.0"));
    }

    #[test]
    fn what_it_cant_decide_is_an_error() {
        let env = env();
        let checker = Checker::new(&env, None);
        assert!(checker.check("undocumented_helper()").is_err());
        assert!(checker.check("1 +").is_err());
        assert!(checker.check(r#""not a bool""#).is_err());
        assert!(checker.check("loop {}").is_err());
    }
}
