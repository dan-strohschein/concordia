//! `RigViewSource` (M12 12.13a, R10): what viewports draw and drag of a character's rig, its
//! controls and solver chains in world space, without the renderer depending on the rig crate.

use std::collections::BTreeMap;
use std::fmt;

use concordia_core::id::EntityId;
use concordia_core::math::{Mat4, Vec3};
use concordia_scene::builtin::Transform;
use concordia_terra::World;

use crate::clip_text::ChannelName;
use crate::pose::transform_matrix;

/// The kind of value a control holds, as a viewport sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlKind {
    /// Translation, rotation and scale.
    Transform,
    /// A position.
    Vec3,
    /// A rotation.
    Rotation,
    /// A number or a flag (no gizmo).
    Scalar,
}

/// The outline a control is drawn with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlShapeKind {
    /// A circle around the control's +Y axis.
    Circle,
    /// A wire box.
    Box,
    /// Three great circles.
    Sphere,
    /// A wire octahedron.
    Diamond,
    /// An arrow along the control's +Y axis.
    Arrow,
}

/// How a control is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ControlShape {
    /// The outline.
    pub kind: ControlShapeKind,
    /// Its radius (half extent, arrow length) in metres.
    pub size: f32,
    /// Linear RGB.
    pub color: [f32; 3],
}

/// One control as a viewport shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewControl {
    /// Its name in the rig.
    pub name: String,
    /// The kind of value it holds.
    pub kind: ControlKind,
    /// The world matrix of the space its value is in.
    pub space: Mat4,
    /// Its value in that space (a position is a translation, a rotation a rotation).
    pub value: Transform,
    /// How it is drawn (none: not drawn, not picked).
    pub shape: Option<ControlShape>,
}

impl ViewControl {
    /// Its world matrix: the value carried by its space.
    pub fn world(&self) -> Mat4 {
        self.space * transform_matrix(&self.value)
    }
}

/// One solver's chain after a solve, in world space.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewChain {
    /// The solver unit's name.
    pub unit: String,
    /// Joint positions from the chain's root to its tip.
    pub joints: Vec<Vec3>,
    /// Where the tip was sent.
    pub target: Vec3,
    /// The point the middle joint bends toward, if the solver has one.
    pub pole: Option<Vec3>,
    /// What was left unreached (metres, or radians for aims), never NaN.
    pub reach_error: f32,
    /// Whether the solver reached its tolerance.
    pub converged: bool,
}

/// A character's rig as a viewport shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct RigView {
    /// The character.
    pub entity: EntityId,
    /// Its controls, by name.
    pub controls: Vec<ViewControl>,
    /// Its solvers' chains, in the order they ran.
    pub chains: Vec<ViewChain>,
}

impl RigView {
    /// The control named `name`.
    pub fn control(&self, name: &str) -> Option<&ViewControl> {
        self.controls.iter().find(|c| c.name == name)
    }
}

/// Supplies rig views for overlays, picking and control drags (the rig module implements it).
pub trait RigViewSource: Send + Sync + fmt::Debug {
    /// `entity`'s rig in `world`, solved now with `channels` (clip channel → value, e.g. a
    /// preview's) over its controls, if it has one.
    fn view(
        &self,
        world: &World,
        entity: EntityId,
        channels: &BTreeMap<String, f32>,
    ) -> Option<RigView>;

    /// Control `control`'s clip channels and their values, for a `kind` value given as a
    /// transform in its space (rotations as Euler degrees, as clips key them; none for a scalar).
    fn channels(
        &self,
        control: &str,
        kind: ControlKind,
        value: &Transform,
    ) -> Vec<(ChannelName, f32)>;

    /// A `kind` control's value, given as a transform in its space, as `RigInstance.controls`
    /// stores it (`None` for a scalar).
    fn encode(&self, kind: ControlKind, value: &Transform) -> Option<serde_json::Value>;
}
