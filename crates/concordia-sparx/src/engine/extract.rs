//! Extraction: an entity's `VfxEffect` and `VfxRuntime` as one `EffectInstance` record for the
//! renderer (`concordia-render`'s `SceneCache` carries it). No GPU work here.

use std::collections::BTreeMap;

use concordia_assets::AssetRef;
use concordia_core::id::EntityId;
use concordia_core::math::Mat4;
use concordia_terra::World;

use crate::engine::component::{EffectCull, VfxEffect, VfxRuntime};
use crate::engine::seed::instance_seed;
use crate::format::ParamValue;
use crate::reference::random::RandomKey;

/// One effect instance as the renderer sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct EffectInstance {
    /// Its entity.
    pub entity: EntityId,
    /// The entity's world matrix.
    pub world: Mat4,
    /// The `.vfx.ron` effect.
    pub effect: AssetRef,
    /// Spawning.
    pub playing: bool,
    /// Parameter overrides.
    pub params: BTreeMap<String, ParamValue>,
    /// The fixed seed, if any.
    pub seed: Option<u64>,
    /// Off-screen behaviour.
    pub cull: EffectCull,
    /// Local time, bursts and generation.
    pub runtime: VfxRuntime,
}

impl EffectInstance {
    /// `entity`'s instance at `world`, or `None` without an `VfxEffect` or outside play (no
    /// `VfxRuntime`: the edit world never simulates particles).
    pub fn extract(world: &World, entity: EntityId, matrix: Mat4) -> Option<Self> {
        let effect = world.get::<VfxEffect>(entity)?;
        let runtime = world.get::<VfxRuntime>(entity)?;
        Some(Self {
            entity,
            world: matrix,
            effect: effect.effect.clone(),
            playing: effect.playing,
            params: effect.params.clone(),
            seed: effect.seed,
            cull: effect.cull,
            runtime: runtime.clone(),
        })
    }

    /// Emitter `emitter`'s instance seed (ADR-0242 item 6).
    pub fn emitter_seed(&self, emitter: &str) -> u64 {
        instance_seed(self.runtime.session_seed, self.entity, emitter, self.seed)
    }

    /// The random key of particle `id` in module `module` of `emitter` on `tick`.
    pub fn random_key(&self, emitter: &str, id: u32, module: u32, tick: u32) -> RandomKey {
        RandomKey {
            instance_seed: self.emitter_seed(emitter),
            id,
            module,
            tick,
        }
    }
}
