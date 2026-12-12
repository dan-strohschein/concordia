//! The engine guest module (`engine`, M21 21.33): engine-wide state from a script.
//! `engine.drive` takes one step a tick on each `engine.Probe`. Every step notes the clocks
//! (`ticks`). Step 0 logs an error and a warning, halves the time dilation, applies settings
//! without saving them (frame-rate limit 30, resolution scale 0.5), and adds a `dash` action
//! bound to Space to the input map. Step 3 pauses the game; step 5 resumes it.

use concordia_reflect::Reflect;
use concordia_script_guest::{
    InputMapOp, Module, ModuleDesc, Phase, RunCtx, UserSettings, describe_type, export_module,
    processor,
};
use serde::{Deserialize, Serialize};

/// One tick's clocks, as the script read them.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "engine.Tick", default)]
pub struct Tick {
    /// Dilated seconds of unpaused play.
    pub game: f64,
    /// Dilated seconds of play.
    pub unpaused: f64,
    /// Unscaled seconds of play.
    pub real: f64,
    /// `Time.get_ticks_msec`.
    pub msec: u64,
    /// The dilation.
    pub dilation: f32,
    /// This tick's scaled `dt`.
    pub dt: f32,
}

/// The module's state and what it read.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "engine.Probe", default)]
pub struct Probe {
    /// The next step.
    pub step: u32,
    /// Each step's clocks.
    pub ticks: Vec<Tick>,
}

/// The module.
pub struct EngineProbe;

impl Module for EngineProbe {
    fn describe() -> ModuleDesc {
        ModuleDesc {
            name: "engine".into(),
            version: 1,
            components: vec![describe_type::<Tick>(), describe_type::<Probe>()],
            processors: vec![
                processor("engine.drive", Phase::PrePhysics)
                    .writes::<Probe>()
                    .build(),
            ],
            ..ModuleDesc::default()
        }
    }

    fn run(name: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        match name {
            "engine.drive" => drive(ctx),
            other => Err(format!("unknown processor {other}")),
        }
    }
}

fn drive(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let mut probes: Vec<Probe> = ctx.read()?;
    let ids = ctx.ids().to_vec();
    for (probe, id) in probes.iter_mut().zip(ids) {
        let clock = ctx.clock();
        probe.ticks.push(Tick {
            game: clock.game_time,
            unpaused: clock.unpaused_time,
            real: clock.real_time,
            msec: ctx.ticks_msec(),
            dilation: ctx.time_dilation(),
            dt: ctx.dt(),
        });
        match probe.step {
            0 => first(ctx, id)?,
            3 => ctx.set_paused(true),
            5 => ctx.set_paused(false),
            _ => {}
        }
        probe.step += 1;
    }
    ctx.write(&probes)
}

fn first(ctx: &mut RunCtx<'_>, id: concordia_script_guest::EntityId) -> Result<(), String> {
    ctx.error("the probe's error");
    ctx.warning("the probe's warning");
    ctx.set_time_dilation(0.5)?;
    let settings = UserSettings {
        frame_rate_limit: 30.0,
        resolution_scale: 0.5,
        ..UserSettings::default()
    };
    ctx.apply_user_settings_unsaved(&settings)?;
    let definition = serde_json::json!({"kind": "Button", "bindings": [{"Key": "Space"}]});
    ctx.edit_input_map(
        id,
        InputMapOp::AddAction {
            action: "dash".into(),
            definition,
        },
    )
}

export_module!(EngineProbe);
