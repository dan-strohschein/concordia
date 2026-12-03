//! The rig model and `.rig.ron` (12.1): a flat map of named units over controls, parameters and
//! bones, with ordered event lists (ADR-0260).

use std::collections::BTreeMap;

use concordia_assets::AssetRef;
use concordia_core::math::{Quat, Vec3};
use concordia_reflect::Reflect;
use concordia_scene::SceneError;
use concordia_scene::builtin::Transform;
use serde::{Deserialize, Serialize};

use crate::validate::{RigDiagnostic, read_checked, validate};

/// The only format version this crate reads and writes.
pub const FORMAT_VERSION: u32 = 1;

/// A procedural rig: controls, parameters and named units, run by three ordered event lists.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct Rig {
    /// Format version (1).
    #[reflect(range(min = 1.0, max = 1.0))]
    pub version: u32,
    /// The skin whose skeleton the rig binds to (`asset:<id>#skin/<n>`).
    pub skeleton: AssetRef,
    /// Parameters by name, with their default values.
    #[serde(default)]
    pub params: BTreeMap<String, Value>,
    /// Controls by name.
    #[serde(default)]
    pub controls: BTreeMap<String, Control>,
    /// Units by name; `Input::Out` names another unit's output.
    #[serde(default)]
    pub units: BTreeMap<String, Unit>,
    /// Mutating units run once when the rig binds to a skeleton, in order.
    #[serde(default)]
    pub setup: Vec<String>,
    /// Mutating units run every evaluation (controls → bones), in order.
    #[serde(default)]
    pub forward: Vec<String>,
    /// Mutating units that turn a pose back into control values (bones → controls), in order.
    #[serde(default)]
    pub backward: Vec<String>,
    /// How left and right names pair up, for mirroring (none: the rig isn't mirrored).
    #[serde(default)]
    pub symmetry: Option<Symmetry>,
}

/// A control: a named value an animator or gameplay sets, drawn as a shape.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct Control {
    /// The kind of value it holds.
    pub value: ControlValue,
    /// The space its value is in.
    #[serde(default)]
    pub space: Space,
    /// Its value before anything sets it (none: identity or zero).
    #[serde(default)]
    pub initial: Option<Value>,
    /// The lowest and highest values (`F32` and `Vec3` controls only; none: unlimited).
    #[serde(default)]
    pub limits: Option<Limits>,
    /// How the viewport draws it (none: not drawn).
    #[serde(default)]
    pub shape: Option<Shape>,
    /// Whether clips may key it.
    #[serde(default = "yes")]
    pub animatable: bool,
}

fn yes() -> bool {
    true
}

/// The kind of value a control, parameter or unit pin holds.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Reflect,
)]
pub enum ControlValue {
    /// Translation, rotation and scale.
    Transform,
    /// A vector (a position, direction or scale).
    Vec3,
    /// A rotation (unit quaternion).
    Rotation,
    /// A number.
    F32,
    /// A flag.
    Bool,
}

/// A literal value: a parameter's default, a control's initial value or a unit input.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "RigValue")]
pub enum Value {
    /// Translation, rotation and scale.
    Transform(Transform),
    /// A vector.
    Vec3(Vec3),
    /// A rotation (unit quaternion, `x, y, z, w`).
    Rotation(Quat),
    /// A number.
    F32(f32),
    /// A flag.
    Bool(bool),
}

impl Value {
    /// The kind of this value.
    pub fn kind(&self) -> ControlValue {
        match self {
            Self::Transform(_) => ControlValue::Transform,
            Self::Vec3(_) => ControlValue::Vec3,
            Self::Rotation(_) => ControlValue::Rotation,
            Self::F32(_) => ControlValue::F32,
            Self::Bool(_) => ControlValue::Bool,
        }
    }
}

/// The lowest and highest values of a control.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    /// The lowest value (per component for `Vec3`).
    pub min: Value,
    /// The highest value (per component for `Vec3`).
    pub max: Value,
}

/// The space a control's value is in.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum Space {
    /// World space.
    World,
    /// The skeleton's root (component space).
    #[default]
    Root,
    /// Relative to a bone, by name.
    Bone(String),
    /// Relative to another control, by name.
    Control(String),
}

/// How the viewport draws a control.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct Shape {
    /// The outline drawn.
    pub kind: ShapeKind,
    /// Its size in metres.
    #[reflect(range(min = 0.001, max = 100.0))]
    pub size: f32,
    /// Its linear RGB colour (each 0..=1).
    pub color: [f32; 3],
}

/// The outline of a control shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum ShapeKind {
    /// A circle around the control's axis.
    Circle,
    /// A wire box.
    Box,
    /// A wire sphere.
    Sphere,
    /// A diamond.
    Diamond,
    /// An arrow along the control's axis.
    Arrow,
}

/// How left and right names pair up for mirroring.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct Symmetry {
    /// The side marker of left-side names (`_l`): at the end of a name or before `_` or `-`.
    pub left: String,
    /// The side marker of right-side names (`_r`): at the end of a name or before `_` or `-`.
    pub right: String,
    /// The axis mirrored across, in the skeleton's root space.
    pub axis: MirrorAxis,
}

/// The axis a mirror flips.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum MirrorAxis {
    /// Flip x.
    X,
    /// Flip y.
    Y,
    /// Flip z.
    Z,
}

/// Where a unit input takes its value from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum Input {
    /// A literal.
    Lit(Value),
    /// A parameter, by name.
    Param(String),
    /// A control's value, by name.
    Control(String),
    /// A bone's transform in component space, by name.
    Bone(String),
    /// A unit's output: `(unit, output)`; the only edge between units.
    Out(String, String),
}

/// A signed local axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum Axis {
    /// +X.
    PosX,
    /// −X.
    NegX,
    /// +Y.
    PosY,
    /// −Y.
    NegY,
    /// +Z.
    PosZ,
    /// −Z.
    NegZ,
}

/// The space a bone transform is read or written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum PoseSpace {
    /// Relative to the bone's parent.
    Local,
    /// Relative to the skeleton's root.
    Component,
    /// World space.
    World,
}

/// The order Euler angles apply in (the first letter first).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum EulerOrder {
    /// X, then Y, then Z.
    Xyz,
    /// X, then Z, then Y.
    Xzy,
    /// Y, then X, then Z.
    Yxz,
    /// Y, then Z, then X.
    Yzx,
    /// Z, then X, then Y.
    Zxy,
    /// Z, then Y, then X.
    Zyx,
}

/// One rig unit; its descriptor (`unit::builtin`) gives each field's type, its outputs, and
/// whether it is pure (pulled on use) or mutating (listed in events).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub enum Unit {
    /// Reads a bone's transform.
    GetBone {
        /// The bone.
        bone: String,
        /// The space it is read in.
        space: PoseSpace,
    },
    /// Writes a bone's transform, blended by weight.
    SetBone {
        /// The bone.
        bone: String,
        /// The space `value` is in.
        space: PoseSpace,
        /// The transform written.
        value: Input,
        /// 0: unchanged, 1: `value`.
        weight: Input,
        /// Whether children move with it (otherwise they keep their component transforms).
        propagate: bool,
    },
    /// Reads a control's value.
    GetControl {
        /// The control.
        control: String,
    },
    /// Writes a control's value.
    SetControl {
        /// The control.
        control: String,
        /// The value written, of the control's kind.
        value: Input,
    },
    /// Sets a control from a bone's transform, in the control's space.
    SetControlFromBone {
        /// The control (`Transform`, `Vec3` or `Rotation`).
        control: String,
        /// The bone.
        bone: String,
    },
    /// Reads a parameter.
    GetParam {
        /// The parameter.
        param: String,
    },
    /// `a + b`.
    Add {
        /// The first operand.
        a: Input,
        /// The second operand.
        b: Input,
    },
    /// `a − b`.
    Sub {
        /// The first operand.
        a: Input,
        /// The second operand.
        b: Input,
    },
    /// `a × b`: product, component-wise product, rotation or transform composition.
    Mul {
        /// The first operand.
        a: Input,
        /// The second operand.
        b: Input,
    },
    /// `a` toward `b` by `t` (slerp for rotations).
    Lerp {
        /// The value at `t = 0`.
        a: Input,
        /// The value at `t = 1`.
        b: Input,
        /// The blend factor.
        t: Input,
    },
    /// `value` limited to `min..=max` (per component).
    Clamp {
        /// The value.
        value: Input,
        /// The lowest result.
        min: Input,
        /// The highest result.
        max: Input,
    },
    /// `value` mapped linearly from one range to another.
    Remap {
        /// The value.
        value: Input,
        /// The source range's start.
        from_min: Input,
        /// The source range's end.
        from_max: Input,
        /// The target range's start.
        to_min: Input,
        /// The target range's end.
        to_max: Input,
        /// Whether the result stays inside the target range.
        clamp: bool,
    },
    /// A unit-length vector (zero stays zero).
    Normalize {
        /// The vector.
        value: Input,
    },
    /// `a × b` (cross product).
    Cross {
        /// The first vector.
        a: Input,
        /// The second vector.
        b: Input,
    },
    /// `a · b` (dot product).
    Dot {
        /// The first vector.
        a: Input,
        /// The second vector.
        b: Input,
    },
    /// A rotation from Euler angles.
    QuatFromEuler {
        /// The angles in degrees.
        degrees: Input,
        /// The order they apply in.
        order: EulerOrder,
    },
    /// A rotation about an axis.
    QuatFromAxisAngle {
        /// The axis (normalized; zero gives identity).
        axis: Input,
        /// The angle in degrees.
        degrees: Input,
    },
    /// Two transforms blended: lerp translation and scale, slerp rotation.
    BlendTransforms {
        /// The transform at weight 0.
        a: Input,
        /// The transform at weight 1.
        b: Input,
        /// The blend weight.
        weight: Input,
    },
    /// `parent × child`: `child` expressed in `parent`'s space.
    Compose {
        /// The outer transform.
        parent: Input,
        /// The inner transform.
        child: Input,
    },
    /// The inverse of a transform.
    Inverse {
        /// The transform.
        value: Input,
    },
    /// A vector with its component along a plane's normal removed.
    ProjectOnPlane {
        /// The vector.
        value: Input,
        /// The plane's normal.
        normal: Input,
    },
    /// Analytic two-bone IK in the plane the pole sets.
    TwoBoneIk {
        /// The chain's first bone (thigh, upper arm).
        root: String,
        /// The middle joint (knee, elbow).
        mid: String,
        /// The end bone (foot, hand).
        tip: String,
        /// Where the tip goes (a position, or a transform that also orients the tip).
        target: Input,
        /// A position the middle joint bends toward.
        pole: Input,
        /// The most the chain may stretch, as a factor of its length (1: none).
        max_stretch: Input,
        /// 0: the input pose, 1: solved.
        weight: Input,
    },
    /// FABRIK IK over a chain (Aristidou and Lasenby, 2011).
    FabrikIk {
        /// The bones from root to tip.
        chain: Vec<String>,
        /// Where the tip goes.
        target: Input,
        /// Metres from the target at which it stops.
        #[reflect(range(min = 0.000001, max = 1.0))]
        tolerance: f32,
        /// The most iterations per evaluation (default 16; what's left shows in the reach error).
        #[reflect(range(min = 1.0, max = 1000.0))]
        #[serde(default = "default_max_iterations")]
        max_iterations: u32,
        /// 0: the input pose, 1: solved.
        weight: Input,
    },
    /// CCD IK over a chain (Wang and Chen, 1991).
    CcdIk {
        /// The bones from root to tip.
        chain: Vec<String>,
        /// Where the tip goes.
        target: Input,
        /// Metres from the target at which it stops.
        #[reflect(range(min = 0.000001, max = 1.0))]
        tolerance: f32,
        /// The most iterations per evaluation (default 16; what's left shows in the reach error).
        #[reflect(range(min = 1.0, max = 1000.0))]
        #[serde(default = "default_max_iterations")]
        max_iterations: u32,
        /// The most degrees one joint turns per step (0: no damping).
        #[reflect(range(min = 0.0, max = 180.0))]
        damping_deg: f32,
        /// 0: the input pose, 1: solved.
        weight: Input,
    },
    /// Turns a bone so its axis points at a target, with a secondary up axis for the roll.
    Aim {
        /// The bone.
        bone: String,
        /// The position aimed at.
        target: Input,
        /// The bone's axis that points at the target.
        aim_axis: Axis,
        /// The bone's axis that points toward `up_target` (or world up).
        up_axis: Axis,
        /// A position the up axis turns toward (none: world +Y).
        up_target: Option<Input>,
        /// 0: the input pose, 1: aimed.
        weight: Input,
    },
    /// An aim spread along a chain by weights, clamped to a cone.
    LookAt {
        /// The bones from root to tip (spine, neck, head).
        chain: Vec<String>,
        /// Each bone's share of the rotation (one per bone, each 0..=1).
        weights: Vec<f32>,
        /// The position looked at.
        target: Input,
        /// The tip bone's axis that points at the target.
        aim_axis: Axis,
        /// The tip bone's axis kept toward world up.
        up_axis: Axis,
        /// The widest angle from the rest direction, in degrees.
        limit_deg: Input,
    },
    /// Moves and turns a bone with a parent transform.
    ParentConstraint {
        /// The bone.
        bone: String,
        /// The transform it follows.
        parent: Input,
        /// 0: the input pose, 1: constrained.
        weight: Input,
        /// Whether the bone keeps its offset from the parent at bind.
        maintain_offset: bool,
    },
    /// Moves a bone to a position.
    PositionConstraint {
        /// The bone.
        bone: String,
        /// The position (or a transform's translation).
        target: Input,
        /// 0: the input pose, 1: constrained.
        weight: Input,
        /// Whether the bone keeps its offset from the target at bind.
        maintain_offset: bool,
    },
    /// Turns a bone to a rotation.
    RotationConstraint {
        /// The bone.
        bone: String,
        /// The rotation (or a transform's rotation).
        target: Input,
        /// 0: the input pose, 1: constrained.
        weight: Input,
        /// Whether the bone keeps its offset from the target at bind.
        maintain_offset: bool,
    },
    /// Scales a bone.
    ScaleConstraint {
        /// The bone.
        bone: String,
        /// The scale (or a transform's scale).
        target: Input,
        /// 0: the input pose, 1: constrained.
        weight: Input,
        /// Whether the bone keeps its scale ratio to the target at bind.
        maintain_offset: bool,
    },
    /// Limits a bone's local rotation by swing-twist decomposition (Dobrowolski, 2015).
    LimitRotation {
        /// The bone.
        bone: String,
        /// The widest swing from rest, in degrees.
        swing_deg: Input,
        /// The widest twist about the bone's axis, in degrees.
        twist_deg: Input,
    },
    /// Spreads a rotation along a chain by weights.
    DistributeRotation {
        /// The bones from root to tip.
        chain: Vec<String>,
        /// The whole rotation.
        rotation: Input,
        /// Each bone's share (one per bone, each 0..=1).
        weights: Vec<f32>,
    },
    /// Casts a ray into the world: hit flag, position and normal (no hit without a world).
    GroundProbe {
        /// Where the ray starts, in component space like every wire (cast through the world).
        from: Input,
        /// Its direction (normalized; zero never hits).
        direction: Input,
        /// The farthest hit in component metres.
        max_distance: Input,
    },
    /// A unit a project registers (12.7), with its arguments by name.
    Custom {
        /// Its name, `<module>/<name>`.
        unit: String,
        /// Its inputs by name.
        #[serde(default)]
        args: BTreeMap<String, Input>,
    },
}

impl Unit {
    /// Whether it is a constraint that keeps its offset from the driver at bind.
    pub fn maintains_offset(&self) -> bool {
        matches!(
            self,
            Self::ParentConstraint {
                maintain_offset: true,
                ..
            } | Self::PositionConstraint {
                maintain_offset: true,
                ..
            } | Self::RotationConstraint {
                maintain_offset: true,
                ..
            } | Self::ScaleConstraint {
                maintain_offset: true,
                ..
            }
        )
    }

    /// The unit's type name: the variant, or a custom unit's `<module>/<name>`.
    pub fn type_name(&self) -> &str {
        match self {
            Self::Custom { unit, .. } => unit,
            other => other.variant_name(),
        }
    }

    /// The variant name (`Custom` for custom units).
    pub fn variant_name(&self) -> &'static str {
        macro_rules! names {
            ($($v:ident),* $(,)?) => {
                match self { $(Self::$v { .. } => stringify!($v),)* }
            };
        }
        names!(
            GetBone,
            SetBone,
            GetControl,
            SetControl,
            SetControlFromBone,
            GetParam,
            Add,
            Sub,
            Mul,
            Lerp,
            Clamp,
            Remap,
            Normalize,
            Cross,
            Dot,
            QuatFromEuler,
            QuatFromAxisAngle,
            BlendTransforms,
            Compose,
            Inverse,
            ProjectOnPlane,
            TwoBoneIk,
            FabrikIk,
            CcdIk,
            Aim,
            LookAt,
            ParentConstraint,
            PositionConstraint,
            RotationConstraint,
            ScaleConstraint,
            LimitRotation,
            DistributeRotation,
            GroundProbe,
            Custom,
        )
    }
}

/// The iterative IK units' default cap: FABRIK reached its tolerance within 16 iterations for
/// 99% of 12.3b's 40,000 random reachable targets.
pub const DEFAULT_MAX_ITERATIONS: u32 = 16;

fn default_max_iterations() -> u32 {
    DEFAULT_MAX_ITERATIONS
}

/// Reads `.rig.ron` text into a structurally valid rig (no skeleton: bones are not checked), or
/// every problem found.
pub fn read_rig(text: &str) -> Result<Rig, Vec<RigDiagnostic>> {
    read_checked(text, validate)
}

/// Reads `.rig.ron` text into the rig model with no checks beyond its shape (syntax, fields,
/// types and ranges).
pub fn read_rig_shape(text: &str) -> Result<Rig, Vec<RigDiagnostic>> {
    read_checked(text, |_| Vec::new())
}

/// Writes `rig` as canonical `.rig.ron` text (ADR-0009): sorted fields and keys, ordered events.
pub fn write_rig(rig: &Rig) -> Result<String, SceneError> {
    concordia_scene::write_document(rig)
}
