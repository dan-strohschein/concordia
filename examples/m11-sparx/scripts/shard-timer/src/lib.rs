//! The M11 sample's shard burst timer (`examples/m11-sparx`, the gate's shard burst scene): every
//! `every` seconds of simulation, an entity with a `shards.Timer` raises the engine's `VfxBurst` on
//! itself, so its `VfxEffect` spawns `count` particles from `emitter` on the next tick. The
//! engine's signal is mirrored by name (ADR-0062), with no WIT change.
//!
//! Built as WASM by `just wasm` (into `examples/m11-sparx/build/shard_timer.wasm`).

use concordia_reflect::Reflect;
use concordia_script_guest::{
    Module, ModuleDesc, Phase, RunCtx, describe_type, export_module, processor,
};
use serde::{Deserialize, Serialize};

/// A burst timer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "shards.Timer", default)]
pub struct Timer {
    /// Seconds between bursts.
    #[reflect(range(min = 0.01, max = 3600.0))]
    pub every: f32,
    /// Seconds since the last burst.
    pub elapsed: f32,
    /// The emitter bursting.
    pub emitter: String,
    /// Particles per burst.
    pub count: u32,
}

impl Default for Timer {
    fn default() -> Self {
        Self {
            every: 1.5,
            elapsed: 0.0,
            emitter: "shards".into(),
            count: 24,
        }
    }
}

/// The engine's `VfxBurst`, mirrored field for field.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "VfxBurst", default)]
pub struct VfxBurst {
    /// The emitter.
    pub emitter: String,
    /// Particles to spawn.
    pub count: u32,
}

/// The module.
pub struct ShardTimer;

impl Module for ShardTimer {
    fn describe() -> ModuleDesc {
        ModuleDesc {
            name: "shards".into(),
            version: 1,
            types: Vec::new(),
            components: vec![describe_type::<Timer>()],
            signals: Vec::new(),
            traits: Vec::new(),
            processors: vec![
                processor("shards.tick", Phase::PostPhysics)
                    .writes::<Timer>()
                    .build(),
            ],
            ..Default::default()
        }
    }

    fn run(name: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        match name {
            "shards.tick" => tick(ctx),
            other => Err(format!("unknown processor {other}")),
        }
    }
}

/// Advances every timer by `dt`; a timer past `every` raises its burst and starts again.
fn tick(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let dt = ctx.dt();
    let ids = ctx.ids().to_vec();
    let mut timers: Vec<Timer> = ctx.read()?;
    for (id, timer) in ids.into_iter().zip(&mut timers) {
        timer.elapsed += dt;
        if timer.elapsed >= timer.every {
            timer.elapsed -= timer.every;
            let burst = VfxBurst {
                emitter: timer.emitter.clone(),
                count: timer.count,
            };
            ctx.signal(id, &burst)?;
        }
    }
    ctx.write(&timers)
}

export_module!(ShardTimer);
