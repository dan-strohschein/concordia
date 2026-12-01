//! What the GPU simulation reports back (M11 11.11b, ADR-0241 item 6): each instance's emitter
//! counters, read from a ring of readback buffers two frames late, and the passes' GPU time
//! where it was measured. `concordia-render::sparx` implements [`VfxTelemetry`]; the `vfx`
//! module only reads it, so it never depends on the renderer.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use concordia_assets::AssetRef;
use concordia_core::id::EntityId;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// One instance's emitter as last read back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub struct EmitterCounts {
    /// The entity playing the effect.
    pub entity: EntityId,
    /// The effect.
    pub effect: AssetRef,
    /// The emitter.
    pub emitter: String,
    /// Particles alive.
    pub alive: u32,
    /// Particles the instance's slice holds at most.
    pub capacity: u32,
    /// Particles spawned since the instance started.
    pub spawned: u32,
    /// Particles that died since the instance started.
    pub killed: u32,
    /// Spawns refused for want of a free slot since the instance started.
    pub dropped: u32,
}

/// The counts of one rendered frame, and the GPU time of the passes that frame was timed with.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
pub struct TelemetryFrame {
    /// The frame these counts describe, numbered as `render.stats` numbers frames (two frames
    /// before the latest).
    pub counts_frame: u64,
    /// Every simulated instance's emitters, by entity, effect and emitter.
    pub emitters: Vec<EmitterCounts>,
    /// `sparx.simulate`'s GPU time (µs), when the frame's passes were timed (perf mode).
    pub simulate_us: Option<f64>,
    /// `sparx.sort`'s GPU time (µs), when timed.
    pub sort_us: Option<f64>,
    /// The particle draws' GPU time (µs): the sum of their spans in the forward pass when
    /// `draw_timing` is `measured`, the replay pass's time when it is `replayed`.
    pub draw_us: Option<f64>,
    /// Whether the particle draws were timed.
    pub draw_timing: DrawTiming,
}

/// Whether a frame's particle draws were timed (ADR-0089 amendment, 2026-12-01).
#[allow(non_camel_case_types)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum DrawTiming {
    /// Perf mode is off.
    #[default]
    off,
    /// Perf mode is on, but the draws weren't timed (the device can't time passes).
    unsupported,
    /// Each span of particle draws in the forward pass was timed, and `draw_us` is their sum.
    measured,
    /// The device can't time draws inside a render pass (Apple GPUs sample only at encoder
    /// boundaries), so the particle draws were re-issued in a timed pass of their own after the
    /// forward pass (`sparx.draw_replay`, M7 7.0b2), and `draw_us` is its time.
    replayed,
}

/// The renderer's side of `vfx.stats`: the latest counts read back, without waiting on the GPU.
pub trait VfxTelemetry: Send + Sync + std::fmt::Debug {
    /// The latest frame's counts (`None` before any frame with effects was read back).
    fn latest(&self) -> Option<TelemetryFrame>;
}

/// The instance emitters already reported as dropping spawns (each is logged once).
#[derive(Debug, Clone, Default)]
pub(crate) struct DropLog(Arc<Mutex<BTreeSet<(EntityId, AssetRef, String)>>>);

impl DropLog {
    /// Logs every emitter in `frame` that drops spawns and wasn't reported yet.
    pub(crate) fn report(&self, frame: &TelemetryFrame) {
        let mut seen = self.0.lock().unwrap_or_else(|e| e.into_inner());
        for e in frame.emitters.iter().filter(|e| e.dropped > 0) {
            if seen.insert((e.entity, e.effect.clone(), e.emitter.clone())) {
                tracing::warn!(target: "concordia::vfx", entity = %e.entity, effect = %e.effect, emitter = %e.emitter, dropped = e.dropped, capacity = e.capacity, counts_frame = frame.counts_frame, "particle spawns dropped: the emitter's pool is full (raise its capacity or lower its rate)");
            }
        }
    }
}
