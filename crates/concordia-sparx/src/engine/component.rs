//! Gameplay's side of effects: the hashed `VfxEffect` component and the `VfxBurst` signal, and the
//! presentation-only `VfxRuntime` that `vfx.triggers` writes (ADR-0242 items 1–3). The gameplay
//! types live in `concordia_script_protocol::vfx` (M21 21.40), so scripts share them.

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

pub use concordia_script_protocol::vfx::{EffectCull, EffectFinish, VfxBurst, VfxEffect, VfxReset};

/// An effect's simulated age since it (re)started (M21 21.40): the sum of game-time steps while
/// it plays, so a finite effect's `finish` happens on the same tick in every run. Simulation
/// data, kept by `vfx.finish` on effects whose `finish` isn't `Keep`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Effects", default)]
#[serde(default, deny_unknown_fields)]
pub struct VfxAge {
    /// Seconds since it (re)started.
    pub seconds: f64,
    /// Whether it was playing last tick (a restart begins again from zero).
    pub playing: bool,
}

/// A burst waiting for the particle update it spawns on.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Effects", default)]
#[serde(default, deny_unknown_fields)]
pub struct PendingBurst {
    /// The emitter.
    pub emitter: String,
    /// Particles to spawn.
    pub count: u32,
    /// The particle step ([`crate::engine::ParticleStep::step`]) it spawns on.
    pub step: u64,
}

/// An effect instance's particle-side state in play: presentation-only, never hashed and never
/// readable by simulation processors (ADR-0063 rule 4). Written only by `vfx.triggers`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Effects", presentation, default)]
#[serde(default, deny_unknown_fields)]
pub struct VfxRuntime {
    /// Particle seconds since the effect (re)started: the sum of scaled steps.
    pub local_time: f64,
    /// Bursts for the particle steps a frame may still simulate, in delivery order.
    pub bursts: Vec<PendingBurst>,
    /// Bumped when the effect restarts or changes its asset or seed (not on a reload: the
    /// renderer swaps kernels under a running instance, M11 11.11b).
    pub generation: u32,
    /// The session seed instance seeds derive from (`[sim] seed`).
    pub session_seed: u64,
}
