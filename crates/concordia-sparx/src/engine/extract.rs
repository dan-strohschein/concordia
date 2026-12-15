//! Extraction: an entity's `VfxEffect` and `VfxRuntime` as one `EffectInstance` record for the
//! renderer (`concordia-render`'s `SceneCache` carries it), with the fields `Bind(..)` overrides
//! read and the transforms `Entity(..)` overrides name. No GPU work here.

use std::collections::BTreeMap;

use concordia_assets::AssetRef;
use concordia_core::id::EntityId;
use concordia_core::math::Mat4;
use concordia_terra::World;

use crate::engine::component::{EffectCull, VfxEffect, VfxRuntime};
use crate::engine::seed::instance_seed;
use crate::format::ParamValue;
use crate::interface::read_bound_json;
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
    /// This tick's values of the fields `Bind(..)` overrides name, by parameter (fields that
    /// can't be read are left out, so the parameter keeps its default).
    pub bound: BTreeMap<String, serde_json::Value>,
    /// The world matrices of entities `Entity(..)` overrides name, by parameter (the identity
    /// for an entity without a transform, so indices stay put).
    pub entities: BTreeMap<String, Mat4>,
    /// The fixed seed, if any.
    pub seed: Option<u64>,
    /// Off-screen behaviour.
    pub cull: EffectCull,
    /// Local time, bursts and generation.
    pub runtime: VfxRuntime,
    /// Runs the effect's warmup when the instance starts.
    pub prewarm: bool,
}

impl EffectInstance {
    /// `entity`'s instance at `world`, or `None` without an `VfxEffect` or outside play (no
    /// `VfxRuntime`: the edit world never simulates particles).
    pub fn extract(world: &World, entity: EntityId, matrix: Mat4) -> Option<Self> {
        let effect = world.get::<VfxEffect>(entity)?;
        let runtime = world.get::<VfxRuntime>(entity)?;
        let (mut bound, mut entities) = (BTreeMap::new(), BTreeMap::new());
        for (name, value) in &effect.params {
            match value {
                ParamValue::Bind(path) => match read_bound_json(world, entity, path) {
                    Ok(json) => {
                        bound.insert(name.clone(), json);
                    }
                    Err(e) => {
                        tracing::debug!(target: "concordia::vfx", %entity, param = %name, error = %e, "binding not read");
                    }
                },
                ParamValue::Entity(other) => {
                    let m = concordia_scene::builtin::world_transform(world, *other)
                        .unwrap_or(Mat4::IDENTITY);
                    entities.insert(name.clone(), m);
                }
                _ => {}
            }
        }
        Some(Self {
            entity,
            world: matrix,
            effect: effect.effect.clone(),
            playing: effect.playing,
            params: effect.params.clone(),
            bound,
            entities,
            seed: effect.seed,
            cull: effect.cull,
            runtime: runtime.clone(),
            prewarm: effect.prewarm,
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
