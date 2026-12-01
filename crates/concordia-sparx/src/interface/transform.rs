//! `transform`: the effect entity's world transform this tick and last tick (for
//! `inherit_velocity`), and the transforms of entities passed as `Entity` parameters.
//!
//! Record: this tick's affine rows (12 words, row-major 3 × 4), last tick's (12), the seconds
//! between them, the entity count, then 12 words per entity (by parameter name).

use std::collections::BTreeMap;

use concordia_core::id::EntityId;
use concordia_core::math::{Mat3, Mat4, Vec3};

use super::{
    DataInterface, FrameInputs, InterfaceBinding, InterfaceError, InterfaceMirror, InterfaceParam,
    mirror_any, point,
};

const API: &str = include_str!("slang/transform.slang");

/// The `transform` interface.
#[derive(Debug, Clone, Copy, Default)]
pub struct TransformInterface;

impl TransformInterface {
    /// Its name.
    pub const NAME: &'static str = "transform";
}

/// The 12 words of an affine matrix's top three rows, row-major.
pub fn affine_rows(m: &Mat4) -> [f32; 12] {
    let c = m.to_cols_array_2d();
    let mut out = [0.0; 12];
    for row in 0..3 {
        for col in 0..4 {
            out[row * 4 + col] = c[col][row];
        }
    }
    out
}

impl DataInterface for TransformInterface {
    fn name(&self) -> &str {
        Self::NAME
    }

    fn version(&self) -> u32 {
        3
    }

    fn slang_api(&self) -> String {
        API.to_owned()
    }

    fn params(&self) -> Vec<InterfaceParam> {
        let p = |name: &str, signature: &str, doc: &str| InterfaceParam {
            name: name.to_owned(),
            signature: signature.to_owned(),
            doc: doc.to_owned(),
        };
        vec![
            p(
                "sparx_transform_point",
                "float3 sparx_transform_point(SparxCtx ctx, float3 p)",
                "The effect entity's world transform this tick applied to a point.",
            ),
            p(
                "sparx_transform_previous_point",
                "float3 sparx_transform_previous_point(SparxCtx ctx, float3 p)",
                "Last tick's world transform applied to a point.",
            ),
            p(
                "sparx_transform_vector",
                "float3 sparx_transform_vector(SparxCtx ctx, float3 v)",
                "The transform's rotation and scale applied to a direction.",
            ),
            p(
                "sparx_transform_local_vector",
                "float3 sparx_transform_local_vector(SparxCtx ctx, float3 v)",
                "A world direction in the emitter's space (the inverse of `sparx_transform_vector`; \
                 zero for a singular transform).",
            ),
            p(
                "sparx_transform_position",
                "float3 sparx_transform_position(SparxCtx ctx)",
                "The effect entity's world position this tick.",
            ),
            p(
                "sparx_transform_previous_position",
                "float3 sparx_transform_previous_position(SparxCtx ctx)",
                "Its world position last tick.",
            ),
            p(
                "sparx_transform_velocity",
                "float3 sparx_transform_velocity(SparxCtx ctx)",
                "Its velocity from last tick to this one (zero on its first tick).",
            ),
            p(
                "sparx_transform_entity_position",
                "float3 sparx_transform_entity_position(SparxCtx ctx, uint index)",
                "The world position of the entity an `Entity` parameter names (pass the \
                 parameter with `Param(..)`).",
            ),
        ]
    }

    fn bind(&self, inputs: &FrameInputs) -> Result<InterfaceBinding, InterfaceError> {
        let i = inputs.instance;
        let mut b = InterfaceBinding::default();
        b.floats(&affine_rows(&i.world))
            .floats(&affine_rows(&i.previous_world))
            .float(i.tick_dt)
            .word(i.entities.len() as u32);
        for m in i.entities.values() {
            b.floats(&affine_rows(m));
        }
        Ok(b)
    }

    fn cpu_mirror(&self, inputs: &FrameInputs) -> Result<Box<dyn InterfaceMirror>, InterfaceError> {
        let i = inputs.instance;
        Ok(Box::new(TransformMirror {
            world: i.world,
            previous: i.previous_world,
            dt: i.tick_dt,
            entities: i.entities.values().copied().collect(),
        }))
    }
}

/// The CPU mirror of `transform`.
#[derive(Debug, Clone, PartialEq)]
pub struct TransformMirror {
    /// This tick's world matrix.
    pub world: Mat4,
    /// Last tick's.
    pub previous: Mat4,
    /// Seconds between them.
    pub dt: f32,
    /// Entity transforms, by parameter name order.
    pub entities: Vec<Mat4>,
}

mirror_any!(TransformMirror);

impl TransformMirror {
    /// `sparx_transform_point`.
    pub fn point(&self, p: [f32; 3]) -> [f32; 3] {
        point(&self.world, p)
    }

    /// `sparx_transform_previous_point`.
    pub fn previous_point(&self, p: [f32; 3]) -> [f32; 3] {
        point(&self.previous, p)
    }

    /// `sparx_transform_vector`.
    pub fn vector(&self, v: [f32; 3]) -> [f32; 3] {
        self.world.transform_vector3(Vec3::from(v)).to_array()
    }

    /// `sparx_transform_local_vector` (zero for a singular transform).
    pub fn local_vector(&self, v: [f32; 3]) -> [f32; 3] {
        let linear = Mat3::from_mat4(self.world);
        if linear.determinant().abs() <= 1e-12 {
            return [0.0; 3];
        }
        (linear.inverse() * Vec3::from(v)).to_array()
    }

    /// `sparx_transform_position`.
    pub fn position(&self) -> [f32; 3] {
        self.world.w_axis.truncate().to_array()
    }

    /// `sparx_transform_previous_position`.
    pub fn previous_position(&self) -> [f32; 3] {
        self.previous.w_axis.truncate().to_array()
    }

    /// `sparx_transform_velocity`.
    pub fn velocity(&self) -> [f32; 3] {
        if self.dt <= 0.0 {
            return [0.0; 3];
        }
        let (a, b) = (self.position(), self.previous_position());
        [0, 1, 2].map(|k| (a[k] - b[k]) / self.dt)
    }

    /// Metres the entity's origin moved since last tick (what `PerDistance` spawning scales by;
    /// the spawn pass takes it from here, not from the GPU).
    pub fn travelled(&self) -> f32 {
        let (a, b) = (self.position(), self.previous_position());
        let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
        (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
    }

    /// `sparx_transform_entity_position` (the origin for an index out of range).
    pub fn entity_position(&self, index: u32) -> [f32; 3] {
        self.entities
            .get(index as usize)
            .map_or([0.0; 3], |m| m.w_axis.truncate().to_array())
    }
}

/// Each entity's world matrix on the ticks it was seen, so a frame's binding gets this tick's
/// and last tick's (the renderer keeps one; GPU-free).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TransformHistory {
    seen: BTreeMap<EntityId, Seen>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Seen {
    tick: u64,
    world: Mat4,
    previous: Mat4,
    dt: f32,
}

impl TransformHistory {
    /// Records `entity` at `world` on `tick` (`dt` seconds after the previous tick). Observing
    /// one tick again replaces this tick's matrix and keeps last tick's.
    pub fn observe(&mut self, entity: EntityId, tick: u64, dt: f32, world: Mat4) {
        let next = match self.seen.get(&entity) {
            Some(s) if s.tick == tick => Seen { world, ..*s },
            Some(s) if s.tick + 1 == tick => Seen {
                tick,
                world,
                previous: s.world,
                dt,
            },
            _ => Seen {
                tick,
                world,
                previous: world,
                dt: 0.0,
            },
        };
        self.seen.insert(entity, next);
    }

    /// `entity`'s (this tick, last tick, seconds between), if seen.
    pub fn get(&self, entity: EntityId) -> Option<(Mat4, Mat4, f32)> {
        self.seen.get(&entity).map(|s| (s.world, s.previous, s.dt))
    }

    /// Forgets entities not in `live`.
    pub fn retain(&mut self, live: impl Fn(EntityId) -> bool) {
        self.seen.retain(|id, _| live(*id));
    }
}
