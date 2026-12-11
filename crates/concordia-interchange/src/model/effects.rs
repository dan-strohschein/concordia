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
