//! Gameplay's side of effects: the hashed `VfxEffect` component and the `VfxBurst` signal, and the
//! presentation-only `VfxRuntime` that `vfx.triggers` writes (ADR-0242 items 1–3).

use std::collections::BTreeMap;

use concordia_assets::AssetRef;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::format::ParamValue;

/// Plays a `.vfx.ron` effect at the entity. Simulation data: hashed and saved like any component.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Effects")]
#[serde(deny_unknown_fields)]
pub struct VfxEffect {
    /// The `.vfx.ron` effect.
    pub effect: AssetRef,
    /// Spawning (default true); turning it back on restarts the effect.
    #[serde(default = "yes")]
    pub playing: bool,
    /// Overrides of the effect's parameters, by name.
    #[serde(default)]
    pub params: BTreeMap<String, ParamValue>,
    /// A fixed random seed (none: derived from the session seed and the entity).
    #[serde(default)]
    pub seed: Option<u64>,
    /// What happens while it is off screen.
    #[serde(default)]
    pub cull: EffectCull,
}

fn yes() -> bool {
    true
}

/// What an effect does while none of it is visible.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Effects")]
pub enum EffectCull {
    /// Keep simulating (not drawn).
    #[default]
    Simulate,
    /// Pause until it is visible again.
    PauseWhenHidden,
}

/// A signal: spawn `count` particles at once from emitter `emitter` of the target's `VfxEffect`.
/// Raised on tick t, it spawns on the particle update of tick t + 1 (ignored while stopped).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(signal, category = "Effects", default)]
#[serde(default, deny_unknown_fields)]
pub struct VfxBurst {
    /// The emitter's name in the effect.
    pub emitter: String,
    /// Particles to spawn.
    pub count: u32,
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
