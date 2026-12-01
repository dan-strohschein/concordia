//! `vfx.stats` (M11 11.11b): what each effect instance in play is doing, from the renderer's
//! telemetry (counts read back two frames late) and the module's reload state.

use concordia_api::{ApiError, CallCtx, Engine, EntityRef, Method, WorldSel};
use concordia_assets::AssetRef;
use concordia_core::id::EntityId;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::engine::reload::{EffectStatus, ReloadOutcome};
use crate::engine::telemetry::{EmitterCounts, TelemetryFrame};
use crate::engine::{VfxEffect, VfxState};
use crate::validate::VfxDiagnostic;

/// Measure the effects playing in the play world: per instance and emitter, particles alive,
/// capacity, spawned, killed and dropped (read back from the GPU two frames late: `counts_frame`
/// says which frame), the simulation's GPU time when the frame was timed (perf mode), and the
/// effect's kernel generation and last reload (with its diagnostics when it failed).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct VfxStats;

/// `vfx.stats` params: every instance, or only one entity's or one effect's.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct VfxStatsParams {
    /// Only this entity's instance.
    #[serde(default)]
    pub entity: Option<EntityRef>,
    /// Only instances of this effect ("asset:<id>").
    #[serde(default)]
    pub effect: Option<AssetRef>,
}

/// `vfx.stats` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct VfxStatsResult {
    /// The rendered frame the counts describe (null before a frame with effects was read back,
    /// or without a renderer).
    pub counts_frame: Option<u64>,
    /// GPU time of that frame's particle passes, when it was timed (perf mode).
    pub gpu_us: ParticleGpuTime,
    /// Every matching instance in the play world, by entity.
    pub instances: Vec<InstanceStats>,
}

/// The particle passes' GPU time (µs), each null when not measured.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
pub struct ParticleGpuTime {
    /// `sparx.simulate`: every definition's spawn and update.
    pub simulate: Option<f64>,
    /// `sparx.sort`: the view-depth sorts.
    pub sort: Option<f64>,
    /// The particle draws (sprites, ribbons and meshes): the sum of their spans in the forward
    /// pass when `draw_timing` is `measured`, the replay pass's time when it is `replayed`.
    pub draw: Option<f64>,
    /// How the draws were timed: `measured` in place, `replayed` in a pass of their own (Apple
    /// GPUs, M7 7.0b2), `unsupported` where passes can't be timed, `off` without perf mode.
    pub draw_timing: super::DrawTiming,
}

/// One effect instance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct InstanceStats {
    /// Its entity.
    pub entity: EntityId,
    /// Its effect.
    pub effect: AssetRef,
    /// Whether it spawns.
    pub playing: bool,
    /// The effect's kernel generation (0: never built; one more per good reload).
    pub kernel_generation: u32,
    /// What the last check of the effect's files did, and its problems when it failed (null
    /// before the effect's first check).
    pub reload: Option<ReloadReport>,
    /// Its emitters, by name.
    pub emitters: Vec<EmitterStats>,
}

/// The last reload of an effect.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ReloadReport {
    /// `loaded`, `reloaded` or `failed` (the last good kernels keep running).
    pub outcome: ReloadOutcome,
    /// Why it failed (empty otherwise).
    pub diagnostics: Vec<VfxDiagnostic>,
    /// Emitters whose layout the last good reload changed (their particles restarted).
    pub pool_reset: Vec<String>,
}

/// One emitter of an instance; counts are null until the renderer has read them back.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct EmitterStats {
    /// Its name.
    pub name: String,
    /// Particles alive.
    pub alive: Option<u32>,
    /// Particles it holds at most.
    pub capacity: Option<u32>,
    /// Particles spawned since the instance started.
    pub spawned: Option<u32>,
    /// Particles that died since the instance started.
    pub killed: Option<u32>,
    /// Spawns refused for want of a free slot.
    pub dropped: Option<u32>,
}

impl Method for VfxStats {
    const NAME: &'static str = "vfx.stats";
    const MUTATES: bool = false;
    type Params = VfxStatsParams;
    type Result = VfxStatsResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: VfxStatsParams,
    ) -> Result<VfxStatsResult, ApiError> {
        crate::engine::sync_effects(engine);
        let state = engine.state::<VfxState>().cloned();
        let telemetry = state
            .as_ref()
            .and_then(|s| s.telemetry.as_ref())
            .and_then(|t| t.latest());
        let Ok(world) = engine.world(WorldSel::play) else {
            return Ok(result(telemetry.as_ref(), Vec::new()));
        };
        let only = p.entity.as_ref().map(|e| e.resolve(world)).transpose()?;
        let mut instances = Vec::new();
        for id in world.entity_ids_sorted() {
            let Some(effect) = world.get::<VfxEffect>(id) else {
                continue;
            };
            if only.is_some_and(|o| o != id)
                || p.effect.as_ref().is_some_and(|e| *e != effect.effect)
            {
                continue;
            }
            let status = state
                .as_ref()
                .and_then(|s| s.reloads().effect(&effect.effect).cloned());
            instances.push(instance(id, effect, status.as_ref(), telemetry.as_ref()));
        }
        Ok(result(telemetry.as_ref(), instances))
    }
}

fn result(telemetry: Option<&TelemetryFrame>, instances: Vec<InstanceStats>) -> VfxStatsResult {
    VfxStatsResult {
        counts_frame: telemetry.map(|t| t.counts_frame),
        gpu_us: ParticleGpuTime {
            simulate: telemetry.and_then(|t| t.simulate_us),
            sort: telemetry.and_then(|t| t.sort_us),
            draw: telemetry.and_then(|t| t.draw_us),
            draw_timing: telemetry.map(|t| t.draw_timing).unwrap_or_default(),
        },
        instances,
    }
}

/// One instance's stats: its emitters from the read-back counts, else from its kernels.
fn instance(
    entity: EntityId,
    effect: &VfxEffect,
    status: Option<&EffectStatus>,
    telemetry: Option<&TelemetryFrame>,
) -> InstanceStats {
    let counted: Vec<&EmitterCounts> = telemetry
        .map(|t| {
            t.emitters
                .iter()
                .filter(|c| c.entity == entity && c.effect == effect.effect)
                .collect()
        })
        .unwrap_or_default();
    let mut names: Vec<String> = status
        .map(|s| s.kernels.keys().cloned().collect())
        .unwrap_or_default();
    names.extend(counted.iter().map(|c| c.emitter.clone()));
    names.sort();
    names.dedup();
    let emitters = names
        .into_iter()
        .map(|name| {
            let c = counted.iter().find(|c| c.emitter == name);
            let capacity = c.map(|c| c.capacity).or_else(|| {
                status
                    .and_then(|s| s.kernels.get(&name))
                    .map(|k| k.layout.capacity())
            });
            EmitterStats {
                alive: c.map(|c| c.alive),
                capacity,
                spawned: c.map(|c| c.spawned),
                killed: c.map(|c| c.killed),
                dropped: c.map(|c| c.dropped),
                name,
            }
        })
        .collect();
    InstanceStats {
        entity,
        effect: effect.effect.clone(),
        playing: effect.playing,
        kernel_generation: status.map_or(0, |s| s.generation),
        reload: status.map(|s| ReloadReport {
            outcome: s.outcome,
            diagnostics: s.diagnostics.clone(),
            pool_reset: s.pool_reset.clone(),
        }),
        emitters,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::DrawTiming;

    #[test]
    fn gpu_time_reports_the_draws_and_how_they_were_timed() {
        let frame = TelemetryFrame {
            counts_frame: 4,
            simulate_us: Some(120.0),
            sort_us: Some(30.0),
            draw_us: Some(45.5),
            draw_timing: DrawTiming::measured,
            ..TelemetryFrame::default()
        };
        let gpu = result(Some(&frame), Vec::new()).gpu_us;
        assert_eq!(gpu.draw, Some(45.5));
        assert_eq!(gpu.draw_timing, DrawTiming::measured);
        let none = result(None, Vec::new()).gpu_us;
        assert_eq!((none.draw, none.draw_timing), (None, DrawTiming::off));
    }
}
