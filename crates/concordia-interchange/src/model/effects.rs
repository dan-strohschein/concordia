//! Particle emitters (since 1.3): one emitter's spawning, motion and look, in the terms most
//! engines share (lengths in document units, times in seconds, colours linear RGBA).

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::id::IxId;

/// A particle emitter on a node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxParticles {
    /// Most particles alive at once.
    pub amount: u32,
    /// Seconds each particle lives.
    pub lifetime: f64,
    /// Fraction (0..1) by which a particle's lifetime may be shorter.
    #[serde(default)]
    pub lifetime_randomness: f64,
    /// Emits one cycle, then stops.
    #[serde(default)]
    pub one_shot: bool,
    /// Fraction (0..1) of a cycle's particles that spawn at its start.
    #[serde(default)]
    pub explosiveness: f64,
    /// Emitting when the scene starts.
    #[serde(default = "yes")]
    pub emitting: bool,
    /// Particles move with the node.
    #[serde(default)]
    pub local_coords: bool,
    /// A box holding every particle, relative to the node: min then max.
    #[serde(default)]
    pub bounds: Option<[f64; 6]>,
    /// Where particles spawn, relative to the node.
    pub emission: IxEmission,
    /// The direction particles start in.
    pub direction: [f64; 3],
    /// Half-angle around `direction`, degrees.
    pub spread_deg: f64,
    /// Start speed `[min, max]`.
    pub speed: [f64; 2],
    /// Constant acceleration.
    pub gravity: [f64; 3],
    /// Speed lost per second `[min, max]`.
    #[serde(default)]
    pub damping: [f64; 2],
    /// Size `[width, height]` at scale 1.
    pub size: [f64; 2],
    /// Scale `[min, max]`.
    #[serde(default = "unit_range")]
    pub scale: [f64; 2],
    /// Scale over normalized age, `(age, factor)` keys (empty: constant).
    #[serde(default)]
    pub scale_curve: Vec<[f64; 2]>,
    /// Colour at spawn.
    #[serde(default = "white")]
    pub color: [f64; 4],
    /// Colour multiplier over normalized age (empty: constant).
    #[serde(default)]
    pub color_ramp: Vec<IxGradientStop>,
    /// The particles' material (none: the engine default).
    #[serde(default)]
    pub material: Option<IxId>,
    /// Sprites cast shadows (since 1.21).
    #[serde(default)]
    pub cast_shadows: bool,
    /// Sprites stretch along their velocity rather than face the camera (since 1.21).
    #[serde(default)]
    pub align_velocity: bool,
    /// Initial sprite angle `[min, max]`, degrees (since 1.21).
    #[serde(default)]
    pub angle_deg: [f64; 2],
    /// A swirling noise flow pushing particles (since 1.21).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turbulence: Option<IxTurbulence>,
    /// Speed straight away from `velocity_pivot` `[min, max]`, never slowed by damping (since 1.27).
    #[serde(default)]
    pub radial_speed: [f64; 2],
    /// `radial_speed`'s factor over normalized age, `(age, factor)` keys (empty: 1; since 1.27).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub radial_curve: Vec<[f64; 2]>,
    /// The point radial speed moves away from, relative to the node (since 1.27).
    #[serde(default)]
    pub velocity_pivot: [f64; 3],
    /// Highest speed over normalized age, `(age, speed)` keys (empty: no limit; since 1.27).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub speed_limit: Vec<[f64; 2]>,
    /// Its name within a particle system (empty: `main`; since 1.27).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Seconds after the system starts before it spawns (since 1.27).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub delay: f64,
    /// How it spawns, in place of the cycle `amount`, `lifetime`, `one_shot` and `explosiveness`
    /// imply (`amount` stays the most alive at once; since 1.27).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spawn: Option<IxSpawn>,
    /// A second spawn colour: each particle's is drawn between `color` and this (since 1.27).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_alt: Option<[f64; 4]>,
    /// Per-axis scale factors `[min, max]` (width, height, depth), drawn per particle on top of
    /// `scale` (since 1.27).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale_axes: Option<[[f64; 3]; 2]>,
    /// Per-axis scale over normalized age, `(age, x, y, z)` keys, in place of `scale_curve`
    /// (empty: none; since 1.27).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scale_curve_axes: Vec<[f64; 4]>,
    /// Velocity added at spawn, drawn per axis between two corners (since 1.27).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub velocity_box: Option<[[f64; 3]; 2]>,
    /// Speed added at spawn straight away from a point (since 1.27).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub velocity_from: Option<IxPointVelocity>,
    /// Sprite spin `[min, max]` drawn per particle, degrees per second (since 1.27).
    #[serde(default, skip_serializing_if = "is_zero_range")]
    pub spin_deg: [f64; 2],
    /// Forces and colliders acting on the particles, in order (since 1.27).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forces: Vec<IxParticleForce>,
    /// A flipbook texture's cells and how particles pick one (since 1.27).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flipbook: Option<IxFlipbook>,
    /// How sprites blend, in place of the material's alpha mode (since 1.27).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blend: Option<super::material::IxAlphaMode>,
    /// Sprites are unshaded, in place of the material's shading (since 1.27).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unlit: Option<bool>,
    /// Sprites stand along this axis, facing the view around it (since 1.27).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub facing_axis: Option<[f64; 3]>,
    /// Sprites fade out over this distance in front of opaque surfaces (0: none; since 1.27).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub soft_fade: f64,
    /// Each particle draws this mesh rather than a sprite, scaled by its width (since 1.27).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mesh: Option<super::document::IxMeshRef>,
    /// Seconds simulated at once when it starts (Godot's `preprocess`, Niagara's Warmup Time;
    /// since 1.36).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub warmup: f64,
    /// The point of a sprite on its particle, which it turns about, in texture coordinates
    /// (0..1, v down; none: the centre; since 1.36).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pivot: Option<[f64; 2]>,
    /// Draw order among a system's emitters: higher draws on top (since 1.36).
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub sort_order: i32,
    /// Sprites fixed in space: `[up, normal]`, their height along `up` and their face toward
    /// `normal` (since 1.36).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub facing_custom: Option<[[f64; 3]; 2]>,
    /// How a drawn mesh is placed on its particle (since 1.36).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mesh_pose: Option<IxMeshPose>,
    /// Each particle's velocity set to its spawn velocity times a factor over its life (since
    /// 1.36).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub velocity_scale: Option<IxVelocityScale>,
    /// Particles placed on a turning circle (since 1.36).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orbit: Option<IxOrbit>,
    /// Per-particle values the material reads as its instance custom data, channel by channel
    /// (since 1.36).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material_params: Option<IxMaterialParams>,
    /// How fast the emitter's time runs (Godot's `speed_scale`, Niagara's time dilation; none:
    /// 1; since 1.40).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_scale: Option<f64>,
    /// The particles draw as trails: a strip joining the particles spawned at each source
    /// particle (Niagara's Ribbon renderer; since 1.40).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trail: Option<IxTrail>,
    /// The particles are pulled towards the emitter each step, so a trail traces its path (a
    /// projectile's tail; since 1.44).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow: Option<IxFollow>,
    /// How far each particle's emission time may slip later within its slot, as a share of the
    /// spawn interval (0..1; Godot's emission `randomness`; 0: evenly spaced; since 1.63).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub randomness: f64,
    /// The emission shape's scale per axis about its centre (Godot's `emission_shape_scale`,
    /// Niagara's shape scale; none: 1; since 1.63).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emission_scale: Option<[f64; 3]>,
}

/// Particles pulled towards their emitter (since 1.44).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxFollow {
    /// The share of the pull, 0..=1: 1 locks particles to the point, less lags behind.
    pub strength: f64,
    /// The point they are pulled to, relative to the node.
    #[serde(default)]
    pub offset: [f64; 3],
}

/// A trail drawn through an emitter's particles (since 1.40).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxTrail {
    /// The most segments drawn per trail (the newest).
    pub segments: u32,
    /// Its width along a fixed axis rather than across the view (none: facing the camera).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis: Option<[f64; 3]>,
}

/// How a mesh sits on its particle (since 1.36).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxMeshPose {
    /// The mesh's own turn, a unit quaternion (x, y, z, w).
    pub rotation: [f64; 4],
    /// Its own scale per axis.
    pub scale: [f64; 3],
    /// The axis a particle's rotation spins it about.
    pub spin_axis: [f64; 3],
    /// It turns its +Z toward the camera.
    #[serde(default)]
    pub face_camera: bool,
}

/// A velocity rescaled over life (since 1.36).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxVelocityScale {
    /// The factor per axis.
    pub scale: [f64; 3],
    /// Its multiplier over normalized age, `(age, factor)` keys (empty: 1).
    #[serde(default)]
    pub curve: Vec<[f64; 2]>,
}

/// A circle particles ride (since 1.36).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxOrbit {
    /// Its centre, relative to the node.
    pub center: [f64; 3],
    /// Its radius.
    pub radius: f64,
    /// Turns per second.
    pub rate: f64,
    /// The angle at age 0, in turns.
    pub phase: f64,
    /// The circle's plane: the direction at angle 0.
    pub x_axis: [f64; 3],
    /// The direction a quarter turn on.
    pub y_axis: [f64; 3],
}

/// Per-particle material values: four channels, each a constant or a curve over normalized
/// age (since 1.36).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxMaterialParams {
    /// Each channel's value over normalized age, `(age, value)` keys (one key: constant).
    pub channels: [Vec<[f64; 2]>; 4],
    /// The first two channels carry the particle's rotation (x) and flipbook cell plus life
    /// fraction (y), as Godot particles' `CUSTOM` does.
    #[serde(default)]
    pub life_channels: bool,
}

/// A particle system saved as its own resource, which scripts play by path (since 1.36).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxEffect {
    /// The resource's id (its source path).
    pub id: IxId,
    /// A display name.
    pub name: String,
    /// The system.
    pub system: IxParticleSystem,
}

impl Default for IxParticles {
    /// One particle a second from the node's origin, upwards at no speed, a unit white quad.
    fn default() -> Self {
        Self {
            amount: 1,
            lifetime: 1.0,
            lifetime_randomness: 0.0,
            one_shot: false,
            explosiveness: 0.0,
            emitting: true,
            local_coords: false,
            bounds: None,
            emission: IxEmission::Point { offset: [0.0; 3] },
            direction: [0.0, 1.0, 0.0],
            spread_deg: 0.0,
            speed: [0.0; 2],
            gravity: [0.0; 3],
            damping: [0.0; 2],
            size: [1.0; 2],
            scale: unit_range(),
            scale_curve: Vec::new(),
            color: white(),
            color_ramp: Vec::new(),
            material: None,
            cast_shadows: false,
            align_velocity: false,
            angle_deg: [0.0; 2],
            turbulence: None,
            radial_speed: [0.0; 2],
            radial_curve: Vec::new(),
            velocity_pivot: [0.0; 3],
            speed_limit: Vec::new(),
            name: String::new(),
            delay: 0.0,
            spawn: None,
            color_alt: None,
            scale_axes: None,
            scale_curve_axes: Vec::new(),
            velocity_box: None,
            velocity_from: None,
            spin_deg: [0.0; 2],
            forces: Vec::new(),
            flipbook: None,
            blend: None,
            unlit: None,
            facing_axis: None,
            soft_fade: 0.0,
            mesh: None,
            warmup: 0.0,
            pivot: None,
            sort_order: 0,
            facing_custom: None,
            mesh_pose: None,
            velocity_scale: None,
            orbit: None,
            material_params: None,
            time_scale: None,
            trail: None,
            follow: None,
            randomness: 0.0,
            emission_scale: None,
        }
    }
}

/// How an emitter spawns (since 1.27).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum IxSpawn {
    /// `count` particles at once, again every `every` seconds when set.
    Burst {
        /// Particles per burst.
        count: u32,
        /// Seconds between bursts (none: one burst).
        #[serde(default)]
        every: Option<f64>,
        /// The most particles per burst: each draws its count from `count..=most` (none: always
        /// `count`; since 1.40).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        most: Option<u32>,
    },
    /// `count` particles per step at each live particle of another emitter of the same system
    /// (Niagara's location event handler; since 1.40), or once at each of its particles' deaths or
    /// collisions (`on`; since 1.44).
    FromEmitter {
        /// The source emitter's `name`.
        emitter: String,
        /// Particles per source particle per step.
        count: u32,
        /// Which of the source's particles it spawns at (default: every live one; since 1.44).
        #[serde(default, skip_serializing_if = "IxSpawnEvent::is_location")]
        on: IxSpawnEvent,
    },
    /// A steady rate.
    Rate {
        /// Particles per second.
        per_second: f64,
        /// Seconds it spawns for (none: until stopped).
        #[serde(default)]
        duration: Option<f64>,
    },
}

/// The source particles an `IxSpawn::FromEmitter` emitter spawns at (since 1.44): Niagara's
/// location, death and collision event handlers; Godot's sub-emitter modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum IxSpawnEvent {
    /// Every live particle, each step.
    #[default]
    Location,
    /// Each particle as it dies.
    Death,
    /// Each particle as it touches a collider.
    Collision,
}

impl IxSpawnEvent {
    /// Whether it is the default, every live particle.
    pub fn is_location(&self) -> bool {
        *self == Self::Location
    }
}

/// Speed away from a point (since 1.27).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxPointVelocity {
    /// The point, relative to the node.
    pub origin: [f64; 3],
    /// Speed `[min, max]` (negative moves towards the point).
    pub speed: [f64; 2],
}

/// Something acting on particles every tick (since 1.27); positions are relative to the node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum IxParticleForce {
    /// Spin around an axis line, pulled towards it.
    Vortex {
        /// A point on the axis line.
        center: [f64; 3],
        /// The axis direction (right-hand spin).
        axis: [f64; 3],
        /// Acceleration around the axis.
        strength: f64,
        /// Acceleration towards the axis (negative pushes out).
        #[serde(default)]
        pull: f64,
    },
    /// Pull towards a point, fading out to a radius.
    Attractor {
        /// The point.
        target: [f64; 3],
        /// Acceleration at the point (negative repels).
        strength: f64,
        /// Where the pull fades to nothing (0: everywhere).
        #[serde(default)]
        radius: f64,
    },
    /// Bounce off a plane.
    Plane {
        /// A point on the plane.
        origin: [f64; 3],
        /// The side particles stay on.
        normal: [f64; 3],
        /// Normal speed kept on a bounce (0..1).
        restitution: f64,
        /// Tangential speed lost on a bounce (0..1).
        friction: f64,
        /// A particle touches the plane this share of its size from its centre (0: its centre;
        /// since 1.36).
        #[serde(default, skip_serializing_if = "is_zero")]
        size_reach: f64,
        /// A particle that touches the plane dies instead of bouncing (Niagara's Kill Particles;
        /// Godot's hide on contact; since 1.41).
        #[serde(default, skip_serializing_if = "is_false")]
        kill: bool,
    },
    /// Collide with the scene's depth as last drawn: everything on screen, following the camera
    /// (Niagara's scene-depth collision; Godot's camera-following heightfield collider; since
    /// 1.41).
    SceneDepth {
        /// Normal speed kept on a bounce (0..1).
        restitution: f64,
        /// Tangential speed lost on a bounce (0..1).
        friction: f64,
        /// Metres behind a surface a particle still collides (0: the engine default, 0.5).
        #[serde(default, skip_serializing_if = "is_zero")]
        thickness: f64,
        /// A particle that touches the surface dies instead of bouncing.
        #[serde(default, skip_serializing_if = "is_false")]
        kill: bool,
    },
}

impl IxParticleForce {
    /// Whether it is placed relative to the node (scene-depth collision is in the world).
    pub fn is_placed(&self) -> bool {
        !matches!(self, Self::SceneDepth { .. })
    }
}

/// A flipbook (since 1.27).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxFlipbook {
    /// Cells across.
    pub columns: u32,
    /// Cells down.
    pub rows: u32,
    /// How particles pick their cell.
    pub frames: IxFrames,
}

/// How a particle picks its flipbook cell (since 1.27).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum IxFrames {
    /// The first cell only.
    First,
    /// Through every cell over its life, this many times.
    OverLife(f64),
    /// At this many cells a second, looping.
    PerSecond(f64),
    /// One random cell, kept.
    Random,
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

fn is_false(v: &bool) -> bool {
    !*v
}

fn is_zero_i32(v: &i32) -> bool {
    *v == 0
}

fn is_zero_range(v: &[f64; 2]) -> bool {
    *v == [0.0; 2]
}

/// A named group of emitters playing as one effect (since 1.27).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxParticleSystem {
    /// The emitters, each named uniquely.
    pub emitters: Vec<IxParticles>,
    /// Playing when the scene starts.
    #[serde(default = "yes")]
    pub playing: bool,
}

/// A noise flow pushing particles (since 1.21).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxTurbulence {
    /// Its push, in lengths per second squared.
    pub strength: f64,
    /// The size of its swirls, in lengths.
    pub scale: f64,
    /// How fast the pattern moves, in lengths per second.
    #[serde(default)]
    pub speed: [f64; 3],
    /// Each particle's share of the push `[min, max]`, drawn once per particle (Godot's
    /// `turbulence_influence_min`/`max`; since 1.63).
    #[serde(default = "unit_range", skip_serializing_if = "is_unit_range")]
    pub influence: [f64; 2],
    /// The influence's factor over normalized age, `(age, factor)` keys (empty: 1; Godot's
    /// `turbulence_influence_over_life`; since 1.63).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub influence_curve: Vec<[f64; 2]>,
    /// The push scales with each particle's own speed, so it steers motion and starts none
    /// (Godot's turbulence; `strength` is then per second; since 1.63).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub steer: bool,
}

fn is_unit_range(r: &[f64; 2]) -> bool {
    *r == [1.0, 1.0]
}

fn yes() -> bool {
    true
}

fn unit_range() -> [f64; 2] {
    [1.0, 1.0]
}

fn white() -> [f64; 4] {
    [1.0; 4]
}

/// Where particles spawn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum IxEmission {
    /// At one point.
    Point {
        /// The point.
        #[serde(default)]
        offset: [f64; 3],
    },
    /// Inside a sphere.
    Sphere {
        /// Its centre.
        #[serde(default)]
        offset: [f64; 3],
        /// Its radius.
        radius: f64,
        /// On its surface only (since 1.36).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        surface: bool,
        /// The part covered: the share of a turn around +Y and the share from the top (+Y)
        /// down (none: all of it; since 1.36).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        coverage: Option<[f64; 2]>,
    },
    /// Inside a box.
    Box {
        /// Its centre.
        #[serde(default)]
        offset: [f64; 3],
        /// Half its size along each axis.
        half_extents: [f64; 3],
    },
    /// Inside a ring: an annulus around `axis`, `height` tall (since 1.21).
    Ring {
        /// Its centre.
        #[serde(default)]
        offset: [f64; 3],
        /// The axis it turns around.
        axis: [f64; 3],
        /// Its outer radius.
        radius: f64,
        /// The hole's radius.
        #[serde(default)]
        inner_radius: f64,
        /// Its height along the axis, centred on `offset`.
        #[serde(default)]
        height: f64,
        /// The part of a turn it covers, `[start, end]` as shares of a turn (none: all the way
        /// round; since 1.52).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        arc: Option<[f64; 2]>,
    },
    /// Inside a torus round `axis`: uniform in angle round the ring, uniform over the tube's
    /// circular cross-section (Niagara's torus Shape Location; since 1.63).
    Torus {
        /// Its centre.
        #[serde(default)]
        offset: [f64; 3],
        /// The axis it turns around.
        axis: [f64; 3],
        /// The ring's radius, to the middle of the tube.
        radius: f64,
        /// The tube's radius.
        tube_radius: f64,
        /// The part of a turn it covers, `[start, end]` as shares of a turn (none: all the way
        /// round).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        arc: Option<[f64; 2]>,
    },
}

/// One stop of a colour gradient.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxGradientStop {
    /// Where (0..1).
    pub offset: f64,
    /// The colour there.
    pub color: [f64; 4],
}
