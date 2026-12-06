//! Evolve's example native plugin (M6 6.3): the component `concordia.hello-native.Greeter`, the
//! system `concordia.hello-native.count` (`PostPhysics`, adds one to every greeter's `count`
//! each tick) and the method `hello-native.greet`, which spawns a greeter in the edit world
//! through the host.
//!
//! Built plainly, it links statically (`plugin()`); with the `dylib` feature its cdylib exports
//! the native C ABI. The `v2` feature counts by two and adds `hello-native.wave`, for reload
//! tests.

use concordia_evolve_api::{
    HostApi, MethodDesc, Phase, Plugin, PluginError, RegisterError, Registrar, export_plugin,
};
use concordia_reflect::Reflect;
use concordia_script_guest::{RunCtx, describe_type, processor};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The plugin's id (its `evolve.toml`'s).
const ID: &str = "concordia.hello-native";
/// The counting system.
pub const COUNT: &str = "concordia.hello-native.count";

/// Something that greets, and how many ticks it has been greeting.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[reflect(name = "concordia.hello-native.Greeter", default)]
pub struct Greeter {
    /// What it says.
    pub greeting: String,
    /// Ticks counted by `concordia.hello-native.count`.
    pub count: u32,
}

/// `hello-native.greet` params.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(default)]
pub struct GreetParams {
    /// Who to greet.
    pub name: String,
}

/// `hello-native.greet` result.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(default)]
pub struct GreetResult {
    /// The spawned entity's id.
    pub entity: String,
    /// Its greeting.
    pub greeting: String,
}

/// How much `count` adds per tick.
const STEP: u32 = if cfg!(feature = "v2") { 2 } else { 1 };

/// The plugin.
#[derive(Debug, Default)]
pub struct HelloNative;

impl Plugin for HelloNative {
    fn register(&self, r: &mut Registrar) -> Result<(), RegisterError> {
        r.component(describe_type::<Greeter>())?;
        r.system(
            processor(COUNT, Phase::PostPhysics)
                .writes::<Greeter>()
                .build(),
        )?;
        r.method(
            MethodDesc::new(
                "greet",
                "Spawns a Greeter saying hello to `name` in the open scene.",
            )
            .mutating()
            .params::<GreetParams>()
            .result::<GreetResult>(),
            greet,
        )?;
        if cfg!(feature = "v2") {
            r.method(
                MethodDesc::new("wave", "Waves (the v2 build only)."),
                |_, _| Ok(json!({"waved": true})),
            )?;
        }
        Ok(())
    }

    fn run(&self, system: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        match system {
            COUNT => count(ctx),
            other => Err(format!("{ID} has no system {other}")),
        }
    }
}

/// Adds [`STEP`] to every greeter's count.
fn count(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let mut greeters: Vec<Greeter> = ctx.read()?;
    for g in &mut greeters {
        g.count = g.count.saturating_add(STEP);
    }
    ctx.write(&greeters)
}

/// Spawns a greeter for `params.name` through the host (`entity.spawn`, as `plugin:<id>`).
fn greet(params: &Value, host: &mut dyn HostApi) -> Result<Value, PluginError> {
    let params: GreetParams = serde_json::from_value(params.clone())
        .map_err(|e| PluginError::InvalidParams(e.to_string()))?;
    if params.name.trim().is_empty() {
        return Err(PluginError::InvalidParams("name must not be empty".into()));
    }
    let greeting = format!("hello, {}", params.name);
    let greeter = Greeter {
        greeting: greeting.clone(),
        count: 0,
    };
    let spawned = host.invoke(
        "entity.spawn",
        json!({ "components": { "concordia.hello-native.Greeter": greeter } }),
    )?;
    host.log(&greeting);
    let entity = spawned["id"].as_str().unwrap_or_default().to_owned();
    Ok(json!(GreetResult { entity, greeting }))
}

export_plugin!(HelloNative, "concordia.hello-native");
