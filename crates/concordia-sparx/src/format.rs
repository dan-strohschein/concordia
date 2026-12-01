//! The effect model: the contents of a `.vfx.ron` file (ADR-0015), read and written canonically.

use std::collections::BTreeMap;

use concordia_core::id::EntityId;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// The only format version this crate reads and writes.
pub const FORMAT_VERSION: u32 = 1;

/// The largest number of live particles one emitter may hold.
pub const MAX_CAPACITY: u32 = 4_194_304;

/// A particle effect: parameters the game may set and named emitters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct Effect {
    /// Format version (1).
    #[reflect(range(min = 1.0, max = 1.0))]
    pub version: u32,
    /// Parameters by name, with their types and defaults.
    #[serde(default)]
    pub params: BTreeMap<String, Value>,
    /// Emitters by name.
    pub emitters: BTreeMap<String, Emitter>,
}

/// One emitter: a particle pool, how particles spawn, the module stacks and the renderers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct Emitter {
    /// Most live particles at once.
    #[reflect(range(min = 1.0, max = 4194304.0))]
    pub capacity: u32,
    /// The space particles simulate in.
    #[serde(default)]
    pub sim_space: SimSpace,
    /// A box containing every particle, in the simulation space.
    pub bounds: Bounds,
    /// When particles spawn.
    #[serde(default)]
    pub spawn: Vec<SpawnRule>,
    /// Attributes beyond the built-in ones, by name.
    #[serde(default)]
    pub attributes: BTreeMap<String, AttrType>,
    /// Modules run once per new particle, in order.
    #[serde(default)]
    pub spawn_stack: Vec<ModuleUse>,
    /// Modules run every tick per live particle, in order.
    #[serde(default)]
    pub update_stack: Vec<ModuleUse>,
    /// How particles draw.
    #[serde(default)]
    pub renderers: Vec<RendererDesc>,
    /// Seconds the emitter spawns for (none: until stopped).
    #[serde(default)]
    pub duration: Option<f32>,
    /// When the emitter stops simulating (none: never culled).
    #[serde(default)]
    pub cull: Option<Cull>,
}

/// The space an emitter's particles simulate in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum SimSpace {
    /// World space: particles stay behind when the emitter moves.
    #[default]
    World,
    /// The emitter's space: particles move with it.
    Local,
}

/// An axis-aligned box.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct Bounds {
    /// The lowest corner.
    pub min: [f32; 3],
    /// The highest corner.
    pub max: [f32; 3],
}

/// Distance culling of an emitter.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct Cull {
    /// Metres from the camera beyond which the emitter stops simulating.
    pub distance: f32,
}

/// When particles spawn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum SpawnRule {
    /// A steady rate.
    Rate {
        /// Particles per second (finite, ≥ 0).
        per_second: ParamValue,
    },
    /// A fixed count at one moment.
    Burst {
        /// Seconds after the emitter starts (finite, ≥ 0).
        at: f32,
        /// Particles spawned.
        count: u32,
    },
    /// A count per metre the emitter travels.
    PerDistance {
        /// Particles per metre (finite, ≥ 0).
        per_metre: ParamValue,
    },
}

/// One module in a stack, with its arguments by name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ModuleUse {
    /// The module (`builtin:vfx-module/<name>` or `asset:<id>`).
    pub module: String,
    /// Arguments by name.
    #[serde(default)]
    pub args: BTreeMap<String, ParamValue>,
}

/// Where a module argument (or a spawn rate) takes its value from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum ParamValue {
    /// A literal value.
    Lit(Value),
    /// An effect parameter, scaled.
    Param {
        /// The parameter's name.
        name: String,
        /// A factor applied to the parameter.
        #[serde(default = "one")]
        scale: f32,
    },
    /// A curve or gradient, sampled over the particle's normalized age: keys as text
    /// (`"0.0: 1.0, 1.0: 0.0"`) or a curve asset (`asset:<id>`).
    Curve(String),
    /// A texture asset, for a `U32` parameter of a module using the `texture` interface.
    Texture(String),
    /// In `VfxEffect.params` only: the value of a component field on the effect's entity,
    /// `"Component/field"` (a JSON Pointer after the component's name), read every tick.
    Bind(String),
    /// In `VfxEffect.params` only, for a `U32` parameter: an entity whose transform the
    /// `transform` interface passes (the parameter holds its index there).
    Entity(EntityId),
    /// A value drawn uniformly per particle between two literals.
    Random {
        /// The lowest value.
        min: Value,
        /// The highest value.
        max: Value,
    },
}

fn one() -> f32 {
    1.0
}

/// A typed literal.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
pub enum Value {
    /// A number.
    F32(f32),
    /// Two numbers.
    Float2([f32; 2]),
    /// Three numbers.
    Float3([f32; 3]),
    /// Four numbers.
    Float4([f32; 4]),
    /// An unsigned integer.
    U32(u32),
    /// A signed integer.
    I32(i32),
}

impl Value {
    /// The attribute type of this value.
    pub fn ty(&self) -> AttrType {
        match self {
            Self::F32(_) => AttrType::F32,
            Self::Float2(_) => AttrType::Float2,
            Self::Float3(_) => AttrType::Float3,
            Self::Float4(_) => AttrType::Float4,
            Self::U32(_) => AttrType::U32,
            Self::I32(_) => AttrType::I32,
        }
    }
}

/// The type of a particle attribute or parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum AttrType {
    /// A number.
    F32,
    /// Two numbers.
    Float2,
    /// Three numbers.
    Float3,
    /// Four numbers.
    Float4,
    /// An unsigned integer.
    U32,
    /// A signed integer.
    I32,
}

/// How an emitter's particles draw.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum RendererDesc {
    /// A camera- or velocity-facing quad per particle.
    Sprite {
        /// The material (`asset:<id>`).
        material: String,
        /// How it blends.
        blend: Blend,
        /// Which way the quad faces.
        facing: Facing,
        /// How particles are ordered within the emitter.
        sort: SortMode,
    },
    /// A strip joining particles in spawn order.
    Ribbon {
        /// The material (`asset:<id>`).
        material: String,
        /// How it blends.
        blend: Blend,
        /// Strip width in metres.
        #[reflect(range(min = 0.0, max = 1000.0))]
        width: f32,
    },
    /// A mesh per particle.
    Mesh {
        /// The mesh (`asset:<id>`).
        mesh: String,
        /// The material (`asset:<id>`; none: the mesh's own).
        #[serde(default)]
        material: Option<String>,
    },
}

/// How a particle blends with what is behind it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum Blend {
    /// Adds light; needs no sorting.
    Additive,
    /// Premultiplied alpha.
    Alpha,
    /// Writes depth; no blending.
    Opaque,
}

/// Which way a sprite faces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum Facing {
    /// Toward the camera.
    Camera,
    /// Stretched along the particle's velocity.
    Velocity,
}

/// How particles are ordered within an emitter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum SortMode {
    /// Unsorted (slot order).
    None,
    /// Back to front by view depth.
    ViewDepth,
    /// Oldest first.
    Age,
}

/// Writes `effect` as canonical `.vfx.ron` text (ADR-0009).
pub fn write_effect(effect: &Effect) -> Result<String, concordia_scene::SceneError> {
    concordia_scene::write_document(effect)
}
