//! `concordia.hello-wasm`, Evolve's sample WASM plugin (M6 6.4): a counter component and the
//! system that advances it, a method that spawns a counter through the Engine API, and a seeded
//! noise provider. The same code builds natively (its tests) and for `wasm32-wasip2`. The `v2`
//! feature adds the read-only method `hello-wasm.wave`, for hot-reload tests.

use concordia_evolve_api::wasm::{RunCtx, SimRng, WasmPlugin, describe_type, processor};
use concordia_evolve_api::{
    GenDesc, HostApi, MethodDesc, Phase, Plugin, PluginError, RegisterError, Registrar,
    export_plugin,
};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// A counter the `count` system advances every tick by a seeded step of 1 to 3.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "concordia.hello-wasm.Counter", default)]
pub struct Counter {
    /// The current count.
    pub count: u32,
}

/// `hello-wasm.spawn_counter` params.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct SpawnCounterParams {
    /// The counter's first value.
    pub start: u32,
}

/// `hello-wasm.spawn_counter` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct SpawnCounterResult {
    /// The spawned entity's id.
    pub id: String,
}

/// The `count` system's name.
pub const COUNT: &str = "concordia.hello-wasm.count";
/// The noise provider's id.
pub const NOISE: &str = "hello-wasm.noise";
/// The most samples one noise request may ask for (one second at 44.1 kHz).
pub const MAX_SAMPLES: u64 = 44_100;
/// The noise sample rate.
const SAMPLE_RATE: u32 = 22_050;

/// The plugin.
#[derive(Debug, Default)]
pub struct HelloWasm;

impl Plugin for HelloWasm {
    fn register(&self, r: &mut Registrar) -> Result<(), RegisterError> {
        r.component(describe_type::<Counter>())?;
        r.system(
            processor(COUNT, Phase::PostPhysics)
                .writes::<Counter>()
                .build(),
        )?;
        r.method(
            MethodDesc::new(
                "spawn_counter",
                "Spawns an entity with a hello-wasm Counter.",
            )
            .mutating()
            .params::<SpawnCounterParams>()
            .result::<SpawnCounterResult>(),
            spawn_counter,
        )?;
        if cfg!(feature = "v2") {
            r.method(
                MethodDesc::new("wave", "Waves (the v2 build only; read-only)."),
                |_, _| Ok(json!({"waved": true})),
            )?;
        }
        r.gen_provider(GenDesc {
            id: NOISE.into(),
            kind: "sfx".into(),
            extensions: vec!["wav".into()],
            request_schema: json!({
                "type": "object",
                "properties": {"samples": {"type": "integer", "minimum": 1, "maximum": MAX_SAMPLES}},
                "additionalProperties": false
            }),
            procedural: true,
            version: None,
        })
    }

    fn run(&self, processor: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        if processor != COUNT {
            return Err(format!("unknown system {processor}"));
        }
        let mut counters: Vec<Counter> = ctx.read()?;
        for counter in &mut counters {
            let step = 1 + ctx.rng().next_u32() % 3;
            counter.count = counter.count.wrapping_add(step);
        }
        ctx.write(&counters)
    }
}

impl WasmPlugin for HelloWasm {
    fn generate(&self, provider: &str, request: &Value, seed: u64) -> Result<Vec<u8>, PluginError> {
        if provider != NOISE {
            return Err(PluginError::InvalidParams(format!(
                "unknown provider {provider}"
            )));
        }
        Ok(noise_wav(samples(request)?, seed))
    }
}

/// Spawns `{Name, Counter}` through `entity.spawn` (needs `api.mutate` for `entity.spawn`).
fn spawn_counter(params: &Value, host: &mut dyn HostApi) -> Result<Value, PluginError> {
    let params: SpawnCounterParams = serde_json::from_value(params.clone())
        .map_err(|e| PluginError::InvalidParams(e.to_string()))?;
    let spawned = host.invoke(
        "entity.spawn",
        json!({"components": {
            "Name": "Counter",
            "concordia.hello-wasm.Counter": {"count": params.start}
        }}),
    )?;
    host.log("hello-wasm spawned a counter");
    Ok(json!({"id": spawned["id"]}))
}

/// The request's `samples` (default 2205), checked against [`MAX_SAMPLES`].
fn samples(request: &Value) -> Result<u32, PluginError> {
    let samples = match request.get("samples") {
        None => 2_205,
        Some(v) => v
            .as_u64()
            .filter(|n| (1..=MAX_SAMPLES).contains(n))
            .ok_or_else(|| {
                PluginError::InvalidParams(format!("samples must be 1..={MAX_SAMPLES}, got {v}"))
            })?,
    };
    u32::try_from(samples).map_err(|e| PluginError::InvalidParams(e.to_string()))
}

/// A mono 16-bit PCM WAV of white noise from `seed`, fading out linearly.
pub fn noise_wav(samples: u32, seed: u64) -> Vec<u8> {
    let data_len = samples * 2;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    let mut rng = SimRng::new(seed);
    for i in 0..samples {
        let raw = (rng.next_u32() >> 16) as i32 - 32_768;
        let fade = i64::from(samples - i);
        let sample = (i64::from(raw) * fade / i64::from(samples)) as i16;
        out.extend_from_slice(&sample.to_le_bytes());
    }
    out
}

export_plugin!(HelloWasm);
