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
    /// Seconds after the instance starts before the emitter's rules spawn; times in `spawn` and
    /// `duration` count from then (none: at once).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delay: Option<f32>,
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

/// How an emitter's particles draw (M11 11.8: sprites and meshes; 11.9: ribbons).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum RendererDesc {
    /// A quad per particle, four vertices pulled from the attributes through the alive list.
    Sprite {
        /// The material (`asset:<id>`); particles use its first closure (closure budget 1).
        material: String,
        /// How it blends.
        blend: Blend,
        /// Lit by the scene's lights or unlit (no default: every emitter chooses).
        lighting: Lighting,
        /// Which way the quad faces.
        facing: Facing,
        /// How particles are ordered within the emitter.
        sort: SortMode,
        /// The `Float2` attribute holding width and height in metres (unwritten: 0.1 × 0.1).
        #[serde(default = "size_attr")]
        size_attr: String,
        /// The `Float4` attribute multiplying the material's color and alpha (unwritten: white).
        #[serde(default = "color_attr")]
        color_attr: String,
        /// A flipbook texture's grid of cells (none: the whole texture).
        #[serde(default)]
        flipbook: Option<Flipbook>,
        /// Metres over which the sprite fades out in front of opaque surfaces (none: no fade).
        #[serde(default)]
        soft_fade: Option<f32>,
        /// Writes its coverage into the lights' transmittance layers, so it shades what lies
        /// behind it from a light (M10 10.3b; off by default; never with `Additive`).
        #[serde(default)]
        cast_shadows: bool,
    },
    /// A strip joining each ribbon's particles (by `ribbon_id`) in spawn order (`spawn_index`).
    Ribbon {
        /// The material (`asset:<id>`); the strip uses its first closure (closure budget 1).
        material: String,
        /// How it blends.
        blend: Blend,
        /// Lit by the scene's lights or unlit (no default: every emitter chooses).
        lighting: Lighting,
        /// The `F32` (or `Float2`: its x) attribute holding the width in metres (unwritten: 0.1).
        #[serde(default = "size_attr")]
        width_attr: String,
        /// The `Float4` attribute multiplying the material's color and alpha (unwritten: white).
        #[serde(default = "color_attr")]
        color_attr: String,
        /// How the texture's u runs along the strip.
        uv: RibbonUv,
        /// Which way the strip faces.
        facing: RibbonFacing,
        /// The most segments drawn per ribbon (the newest ones).
        #[reflect(range(min = 1.0, max = 65536.0))]
        max_segments: u32,
        /// Neighbours farther apart than this (metres) are not joined, so the ribbon breaks there.
        #[reflect(range(min = 0.0, max = 100000.0))]
        max_gap: f32,
    },
    /// A mesh per particle, one indexed indirect draw per pool.
    Mesh {
        /// The mesh (`asset:<id>`).
        mesh: String,
        /// The material (`asset:<id>`; none: the mesh's own).
        #[serde(default)]
        material: Option<String>,
        /// Lit by the scene's lights or unlit (no default: every emitter chooses).
        lighting: Lighting,
        /// How each mesh turns.
        orient: Orient,
        /// How particles are ordered within the emitter.
        sort: SortMode,
    },
}

fn size_attr() -> String {
    "size".to_owned()
}

fn color_attr() -> String {
    "color".to_owned()
}

/// How a particle blends with what is behind it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum Blend {
    /// Adds light; never sorted.
    Additive,
    /// Premultiplied alpha over what is behind (sorted when `sort` is `ViewDepth`).
    PremultipliedAlpha,
    /// Opaque where the coverage reaches one half, nothing elsewhere; never sorted.
    AlphaClip,
}

/// Whether particles are lit (V6, Q16).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum Lighting {
    /// The material's emission and color times the particle's color, unshaded.
    Unlit,
    /// One closure lit by the sun (shadowed), the clustered lights and the lighting volume.
    Lit,
}

/// Which way a sprite faces.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
pub enum Facing {
    /// Toward the camera (turned by the `rotation` attribute when it is written).
    Camera,
    /// Its height along the particle's velocity, its width across the view.
    Velocity,
    /// Its height along a fixed world axis, its width across the view.
    Axis([f32; 3]),
}

/// How a ribbon's texture u runs along it (v runs across, 0 to 1).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
pub enum RibbonUv {
    /// Once from the oldest drawn point (0) to the newest (1).
    Stretch,
    /// Repeating every this many metres along the strip, from its oldest drawn point.
    Tile(f32),
}

/// Which way a ribbon faces.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
pub enum RibbonFacing {
    /// Its width across the view at each point.
    Camera,
    /// Its width across this world axis (the strip lies in the plane the axis is normal to).
    Axis([f32; 3]),
}

/// A flipbook texture's grid: cells left to right, then top to bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct Flipbook {
    /// Cells across.
    #[reflect(range(min = 1.0, max = 256.0))]
    pub columns: u32,
    /// Cells down.
    #[reflect(range(min = 1.0, max = 256.0))]
    pub rows: u32,
}

/// How a mesh particle turns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum Orient {
    /// Not at all.
    None,
    /// Its +Y along the particle's velocity.
    Velocity,
    /// By the `rotation` attribute about +Y.
    Rotation,
}

/// How particles are ordered within an emitter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum SortMode {
    /// Unsorted (alive-list order).
    None,
    /// Back to front by view depth, ties by `Id` (a bitonic sort on the GPU).
    ViewDepth,
}

/// Writes `effect` as canonical `.vfx.ron` text (ADR-0009).
pub fn write_effect(effect: &Effect) -> Result<String, concordia_scene::SceneError> {
    concordia_scene::write_document(effect)
}
