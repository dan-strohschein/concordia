//! The effect model: the contents of a `.vfx.ron` file (ADR-0015), read and written canonically.

use std::collections::BTreeMap;

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

pub use concordia_script_protocol::vfx::{AttrType, ParamValue, Value};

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
    /// Seconds simulated at once when an instance starts, so it begins mid-play (Niagara's
    /// Warmup Time; none: it starts empty). Run in [`WARMUP_TICK`] steps, at most
    /// [`MAX_WARMUP_STEPS`].
    #[serde(default)]
    pub warmup: Option<f32>,
}

impl Effect {
    /// Whether another emitter spawns at `emitter`'s collisions (`SourceEvent::Collision`), so its
    /// Update kernel lists the particles that touched a collider (M21 21.56).
    pub fn collision_source(&self, emitter: &str) -> bool {
        self.emitters
            .values()
            .any(|e| e.source() == Some(emitter) && e.source_event() == SourceEvent::Collision)
    }
}

/// The step a warmup simulates in, in seconds (Niagara's Warmup Tick Delta).
pub const WARMUP_TICK: f32 = 1.0 / 30.0;

/// The most steps one warmup runs; a longer warmup takes longer steps.
pub const MAX_WARMUP_STEPS: u32 = 300;

/// A warmup's steps: their count and seconds each (none for no warmup).
pub fn warmup_steps(seconds: Option<f32>) -> Option<(u32, f32)> {
    let s = seconds.filter(|s| s.is_finite() && *s > 0.0)?;
    let n = ((s / WARMUP_TICK).ceil() as u32).clamp(1, MAX_WARMUP_STEPS);
    Some((n, s / n as f32))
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
    #[serde(default)]
    pub delay: Option<f32>,
    /// When the emitter stops simulating (none: never culled).
    #[serde(default)]
    pub cull: Option<Cull>,
    /// How fast the emitter's time runs: each step simulates `dt * time_scale` seconds
    /// (Niagara's time dilation per emitter; Godot's `speed_scale`; none: 1).
    #[serde(default)]
    pub time_scale: Option<f32>,
}

impl Emitter {
    /// The emitter's time scale (1 when unset).
    pub fn time_scale(&self) -> f32 {
        self.time_scale.unwrap_or(1.0)
    }

    /// The emitter whose particles it spawns from (`SpawnRule::FromParticles`), if any.
    pub fn source(&self) -> Option<&str> {
        self.spawn.iter().find_map(|s| match s {
            SpawnRule::FromParticles { emitter, .. } => Some(emitter.as_str()),
            _ => None,
        })
    }

    /// Which source particles it spawns at (`Location` when it has no source).
    pub fn source_event(&self) -> SourceEvent {
        self.spawn
            .iter()
            .find_map(|s| match s {
                SpawnRule::FromParticles { on, .. } => Some(*on),
                _ => None,
            })
            .unwrap_or_default()
    }

    /// Particles it spawns per source particle per step (0 when it has no source).
    pub fn per_source(&self) -> u32 {
        self.spawn
            .iter()
            .find_map(|s| match s {
                SpawnRule::FromParticles { count, .. } => Some(*count),
                _ => None,
            })
            .unwrap_or(0)
    }
}

/// The source particles a `FromParticles` emitter spawns at (Niagara's event handlers: location,
/// death and collision events; Godot's sub-emitter modes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum SourceEvent {
    /// Every live particle, each step (location events; Godot's `SUB_EMITTER_CONSTANT`).
    #[default]
    Location,
    /// Each particle killed in the source's last step, once (death events; Godot's
    /// `SUB_EMITTER_AT_END`).
    Death,
    /// Each particle that touched a collider (`collide_plane`, `collide_depth`, `collide_sdf`) in
    /// the source's last step, bounced or killed (M21 21.56: collision events; Godot's
    /// `SUB_EMITTER_AT_COLLISION`).
    Collision,
}

impl SourceEvent {
    /// Its record word (`SPARX_SOURCE_*` in `sparx_sim.slang`).
    pub fn word(self) -> u32 {
        match self {
            Self::Location => 0,
            Self::Death => 1,
            Self::Collision => 2,
        }
    }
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
        /// How far each particle's spawn time may slip later, as a share of the spawn interval
        /// (0..=1; Godot's emission `randomness`; 0: evenly spaced). Each particle's draw comes
        /// from the instance seed, so the GPU and the reference agree (M21 21.94).
        #[serde(default)]
        jitter: f32,
    },
    /// A count at one moment, repeating every `every` seconds when set (Niagara's Spawn Burst
    /// Instantaneous in a looping emitter).
    Burst {
        /// Seconds after the emitter starts (finite, ≥ 0).
        at: f32,
        /// Particles spawned (the least, when `most` is set).
        count: u32,
        /// Seconds between repeats (finite, > 0; none: once), while the emitter spawns.
        #[serde(default)]
        every: Option<f32>,
        /// The most particles a burst spawns: each firing draws its count from `count..=most`
        /// by the instance seed (Niagara's random Spawn Count; none: always `count`).
        #[serde(default)]
        most: Option<u32>,
    },
    /// `count` particles per step at each live particle of another emitter of the effect, in
    /// that emitter's alive-list order (Niagara's location event handler, Spawn Particles from
    /// Other Emitter): each new particle's spawn position is offset by its source particle's
    /// and its `ribbon_id` starts as the source's `Id`, so a ribbon draws one trail per source
    /// particle. The source is read after its own step; it must share this emitter's space
    /// and spawn from no other emitter.
    FromParticles {
        /// The source emitter's name.
        emitter: String,
        /// Particles per source particle per step (1..=64).
        #[reflect(range(min = 1.0, max = 64.0))]
        count: u32,
        /// Which source particles it spawns at (M21 21.52; default: every live one).
        #[serde(default)]
        on: SourceEvent,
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
        /// behind it from a light (M10 10.3b; off by default). An `Additive` sprite casts its
        /// whole quad, as an opaque caster does (M21 21.94).
        #[serde(default)]
        cast_shadows: bool,
        /// The point of the quad on the particle, which it turns about, in texture coordinates
        /// (0..1, v down; Niagara's Pivot Offset; default the centre).
        #[serde(default = "centre")]
        pivot: [f32; 2],
        /// Draw order among the effect's emitters: higher draws on top (Niagara's Sort Order
        /// Hint; default 0).
        #[serde(default)]
        sort_order: i32,
        /// The `Float4` attribute passed to the material as each particle's dynamic parameters
        /// (Niagara's Dynamic Material Parameters; the graph's `input.instance_custom`;
        /// unwritten: zero).
        #[serde(default = "param_attr")]
        param_attr: String,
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
        /// Draw order among the effect's emitters: higher draws on top (default 0).
        #[serde(default)]
        sort_order: i32,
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
        /// How particles are ordered within the emitter (`ViewDepth` sorts `PremultipliedAlpha`
        /// meshes back to front).
        sort: SortMode,
        /// How it blends: `AlphaClip` draws it opaque, writing depth; the others draw it among
        /// the blended draws, as Niagara's Mesh Renderer does a translucent material (default
        /// `AlphaClip`; M21 21.75).
        #[serde(default = "clip_blend")]
        blend: Blend,
        /// Metres over which a blended mesh fades out in front of opaque surfaces (none: no
        /// fade; M21 21.75).
        #[serde(default)]
        soft_fade: Option<f32>,
        /// The mesh's own turn before the particle's, a unit quaternion (x, y, z, w) (Niagara's
        /// mesh Rotation; default none).
        #[serde(default = "no_turn")]
        rotation: [f32; 4],
        /// The mesh's own scale per axis before it turns (Niagara's mesh Scale; default 1).
        #[serde(default = "unit3")]
        scale: [f32; 3],
        /// The axis `rotation` spins the mesh about (`Orient::Rotation` and `Camera`; default
        /// +Y).
        #[serde(default = "up3")]
        spin_axis: [f32; 3],
    },
}

/// The sprite pivot's default: the quad's centre.
pub const CENTRE: [f32; 2] = [0.5, 0.5];

/// The default dynamic-parameter attribute.
pub const PARAM_ATTR: &str = "dynamic_param";

fn centre() -> [f32; 2] {
    CENTRE
}

fn param_attr() -> String {
    PARAM_ATTR.to_owned()
}

fn clip_blend() -> Blend {
    Blend::AlphaClip
}

fn no_turn() -> [f32; 4] {
    [0.0, 0.0, 0.0, 1.0]
}

fn unit3() -> [f32; 3] {
    [1.0; 3]
}

fn up3() -> [f32; 3] {
    [0.0, 1.0, 0.0]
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
    /// Fixed in the world: its height along `up` and its face toward `normal`, turned by the
    /// `rotation` attribute (Niagara's Custom Alignment with a Custom Facing Vector).
    Custom {
        /// The quad's up.
        up: [f32; 3],
        /// The way its face looks.
        normal: [f32; 3],
    },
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
    /// By the `rotation` attribute about the renderer's spin axis.
    Rotation,
    /// Its +Z toward the camera, spun by the `rotation` attribute about the view (Niagara's
    /// Mesh Renderer facing the camera).
    Camera,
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
