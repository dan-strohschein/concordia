//! Unit descriptors (12.1) and the `RigUnit` trait (12.2): each unit's fields, outputs, purity
//! and invertibility as data, which validation reads and every unit's `descriptor()` returns.
//!
//! A unit's docs come from the reflected `Unit` variant, so the format and the catalogue agree.

use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock};

use concordia_reflect::{Reflect, Shape, VariantShape};
use serde::{Deserialize, Serialize};

use crate::format::{ControlValue, Unit};

mod catalogue;
mod constraint_units;
mod core_units;
mod ik_units;
mod math_units;
mod orient_units;
mod registry;
mod rig_unit;
mod solver_build;
mod solver_support;
mod world_units;

pub use catalogue::catalogue;
pub(crate) use math_units::{euler, lerp};
pub use registry::{CustomUnit, UnitRegistry, UnitRegistryError};
pub use rig_unit::RigUnit;
pub(crate) use rig_unit::instantiate;

/// Whether a unit has side effects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Purity {
    /// No side effects: pulled by the units that use its outputs, never listed in an event.
    Pure,
    /// Writes bones or controls: listed in event lists, in order.
    Mutating,
}

/// A set of value kinds a pin accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TypeBound {
    /// `F32` or `Vec3`.
    Numeric,
    /// `F32`, `Vec3`, `Rotation` or `Transform`.
    Multipliable,
    /// `F32`, `Vec3`, `Rotation` or `Transform` (slerp for rotations).
    Blendable,
    /// `Vec3` or `Transform` (its translation).
    Positional,
    /// `Rotation` or `Transform` (its rotation).
    Orientational,
    /// `Vec3` or `Transform` (its scale).
    Scalable,
    /// `Transform`, `Vec3` or `Rotation`.
    Spatial,
    /// Any kind.
    Any,
}

impl TypeBound {
    /// The kinds it accepts, in a fixed order.
    pub fn kinds(self) -> &'static [ControlValue] {
        use ControlValue::*;
        match self {
            Self::Numeric => &[F32, Vec3],
            Self::Multipliable | Self::Blendable => &[F32, Vec3, Rotation, Transform],
            Self::Positional | Self::Scalable => &[Vec3, Transform],
            Self::Orientational => &[Rotation, Transform],
            Self::Spatial => &[Transform, Vec3, Rotation],
            Self::Any => &[Transform, Vec3, Rotation, F32, Bool],
        }
    }

    /// Whether it accepts `kind`.
    pub fn accepts(self, kind: ControlValue) -> bool {
        self.kinds().contains(&kind)
    }

    /// The kinds it accepts, as text (`F32 or Vec3`).
    pub fn describe(self) -> String {
        let names: Vec<String> = self.kinds().iter().map(|k| format!("{k:?}")).collect();
        names.join(" or ")
    }
}

/// The type of a value pin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PinType {
    /// Exactly this kind.
    Is(ControlValue),
    /// Any kind in the bound, independent of the unit's other pins.
    OneOf(TypeBound),
    /// The unit's type variable: every `Var` pin of one unit has the same kind, in the bound.
    Var(TypeBound),
}

impl PinType {
    /// Whether `kind` fits, with the unit's variable bound to `var` (if known).
    pub fn accepts(self, kind: ControlValue, var: Option<ControlValue>) -> bool {
        match self {
            Self::Is(want) => kind == want,
            Self::OneOf(b) => b.accepts(kind),
            Self::Var(b) => b.accepts(kind) && var.is_none_or(|v| v == kind),
        }
    }

    /// The type as text, with the variable's binding when known.
    pub fn describe(self, var: Option<ControlValue>) -> String {
        match (self, var) {
            (Self::Is(kind), _) | (Self::Var(_), Some(kind)) => format!("{kind:?}"),
            (Self::OneOf(b) | Self::Var(b), _) => b.describe(),
        }
    }
}

/// An inclusive range for a literal number.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PinRange {
    /// The lowest value.
    pub min: f32,
    /// The highest value.
    pub max: f32,
}

/// What a unit field holds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum FieldType {
    /// A value input (`Input`), with an optional range for literals.
    Pin {
        /// Its type.
        ty: PinType,
        /// The range a literal `F32` must lie in.
        range: Option<PinRange>,
        /// Whether it may be absent.
        optional: bool,
    },
    /// A bone name.
    Bone,
    /// Bone names from root to tip.
    Chain {
        /// The fewest bones.
        min_len: u32,
    },
    /// One weight per bone of the unit's chain, each 0..=1.
    Weights,
    /// A control name whose kind must fit (a `Var` binds the unit's variable).
    Control(PinType),
    /// A parameter name whose kind must fit (a `Var` binds the unit's variable).
    Param(PinType),
    /// A fixed setting (an axis, a space, a flag or a number), checked by the schema.
    Setting,
}

/// One field of a unit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InputDesc {
    /// Its name in the unit.
    pub name: String,
    /// What it holds.
    pub ty: FieldType,
    /// One line for agents.
    pub doc: String,
}

/// One output of a unit, read by other units as `Out(unit, name)`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutputDesc {
    /// Its name.
    pub name: String,
    /// Its type (`Var`: the unit's variable).
    pub ty: PinType,
    /// One line for agents.
    pub doc: String,
}

/// What a unit takes and gives: everything validation and the compiler know about it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UnitDescriptor {
    /// The unit's name (a `Unit` variant, or `<module>/<name>` for custom units).
    pub name: String,
    /// One line for agents.
    pub doc: String,
    /// Pure (pulled) or mutating (listed in events).
    pub purity: Purity,
    /// Whether the backward event can recover its inputs from the pose it writes (12.5).
    pub invertible: bool,
    /// Its fields, in declaration order.
    pub inputs: Vec<InputDesc>,
    /// Its outputs.
    pub outputs: Vec<OutputDesc>,
}

impl UnitDescriptor {
    /// Whether it has no side effects.
    pub fn is_pure(&self) -> bool {
        self.purity == Purity::Pure
    }

    /// The field named `name`.
    pub fn input(&self, name: &str) -> Option<&InputDesc> {
        self.inputs.iter().find(|i| i.name == name)
    }

    /// The output named `name`.
    pub fn output(&self, name: &str) -> Option<&OutputDesc> {
        self.outputs.iter().find(|o| o.name == name)
    }
}

/// Resolves custom units' descriptors (12.7 registers them); built-ins resolve without it.
pub trait UnitCatalog {
    /// The descriptor of custom unit `name` (`<module>/<name>`), if registered.
    fn custom(&self, name: &str) -> Option<UnitDescriptor>;

    /// The implementation of custom unit `name`, which the compiler runs (none: it can be
    /// validated but not compiled).
    fn custom_unit(&self, _name: &str) -> Option<Arc<dyn RigUnit>> {
        None
    }
}

/// A catalogue with no custom units.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BuiltinUnits;

impl UnitCatalog for BuiltinUnits {
    fn custom(&self, _name: &str) -> Option<UnitDescriptor> {
        None
    }
}

/// The descriptor of built-in unit `name` (a `Unit` variant other than `Custom`).
pub fn builtin(name: &str) -> Option<&'static UnitDescriptor> {
    BUILTINS.get(name)
}

/// Every built-in descriptor, by name.
pub fn builtins() -> impl Iterator<Item = &'static UnitDescriptor> {
    BUILTINS.values()
}

static BUILTINS: LazyLock<BTreeMap<String, UnitDescriptor>> = LazyLock::new(|| {
    table()
        .into_iter()
        .map(|d| (d.name.clone(), documented(d)))
        .collect()
});

/// Fills a descriptor's docs from the reflected `Unit` variant of the same name.
fn documented(mut d: UnitDescriptor) -> UnitDescriptor {
    let Shape::Enum { variants } = &Unit::type_info().shape else {
        return d;
    };
    let Some(variant) = variants.iter().find(|v| v.name == d.name) else {
        return d;
    };
    d.doc = variant.docs.to_owned();
    if let VariantShape::Struct(fields) = &variant.shape {
        for input in &mut d.inputs {
            if let Some(f) = fields.iter().find(|f| f.name == input.name) {
                input.doc = f.docs.to_owned();
            }
        }
    }
    d
}

// The data table. Docs are filled from reflection; outputs carry their own.

use ControlValue::{Bool, F32, Rotation, Transform, Vec3};
use FieldType::{Bone, Setting, Weights};
use TypeBound::{Blendable, Multipliable, Numeric, Orientational, Positional, Scalable, Spatial};

const UNIT: PinRange = PinRange { min: 0.0, max: 1.0 };
const HALF_TURN: PinRange = PinRange {
    min: 0.0,
    max: 180.0,
};

fn pin(ty: PinType) -> FieldType {
    FieldType::Pin {
        ty,
        range: None,
        optional: false,
    }
}

fn is(kind: ControlValue) -> FieldType {
    pin(PinType::Is(kind))
}

fn ranged(kind: ControlValue, range: PinRange) -> FieldType {
    FieldType::Pin {
        ty: PinType::Is(kind),
        range: Some(range),
        optional: false,
    }
}

fn var(bound: TypeBound) -> FieldType {
    pin(PinType::Var(bound))
}

fn one_of(bound: TypeBound) -> FieldType {
    pin(PinType::OneOf(bound))
}

fn chain(min_len: u32) -> FieldType {
    FieldType::Chain { min_len }
}

fn weight() -> FieldType {
    ranged(F32, UNIT)
}

fn unit(
    name: &str,
    purity: Purity,
    invertible: bool,
    inputs: &[(&str, FieldType)],
    outputs: &[(&str, PinType, &str)],
) -> UnitDescriptor {
    UnitDescriptor {
        name: name.to_owned(),
        doc: String::new(),
        purity,
        invertible,
        inputs: inputs
            .iter()
            .map(|(n, ty)| InputDesc {
                name: (*n).to_owned(),
                ty: *ty,
                doc: String::new(),
            })
            .collect(),
        outputs: outputs
            .iter()
            .map(|(n, ty, doc)| OutputDesc {
                name: (*n).to_owned(),
                ty: *ty,
                doc: (*doc).to_owned(),
            })
            .collect(),
    }
}

fn pure(
    name: &str,
    inputs: &[(&str, FieldType)],
    outputs: &[(&str, PinType, &str)],
) -> UnitDescriptor {
    unit(name, Purity::Pure, false, inputs, outputs)
}

fn mutating(name: &str, invertible: bool, inputs: &[(&str, FieldType)]) -> UnitDescriptor {
    unit(name, Purity::Mutating, invertible, inputs, &[])
}

fn result(ty: PinType) -> [(&'static str, PinType, &'static str); 1] {
    [("result", ty, "The result.")]
}

fn table() -> Vec<UnitDescriptor> {
    let t = PinType::Is;
    let v = PinType::Var;
    vec![
        // Core.
        pure(
            "GetBone",
            &[("bone", Bone), ("space", Setting)],
            &[(
                "transform",
                t(Transform),
                "The bone's transform in `space`.",
            )],
        ),
        mutating(
            "SetBone",
            true,
            &[
                ("bone", Bone),
                ("space", Setting),
                ("value", is(Transform)),
                ("weight", weight()),
                ("propagate", Setting),
            ],
        ),
        pure(
            "GetControl",
            &[("control", FieldType::Control(v(TypeBound::Any)))],
            &[("value", v(TypeBound::Any), "The control's value.")],
        ),
        mutating(
            "SetControl",
            false,
            &[
                ("control", FieldType::Control(v(TypeBound::Any))),
                ("value", var(TypeBound::Any)),
            ],
        ),
        mutating(
            "SetControlFromBone",
            false,
            &[
                ("control", FieldType::Control(PinType::OneOf(Spatial))),
                ("bone", Bone),
            ],
        ),
        pure(
            "GetParam",
            &[("param", FieldType::Param(v(TypeBound::Any)))],
            &[("value", v(TypeBound::Any), "The parameter's value.")],
        ),
        // Math.
        pure(
            "Add",
            &[("a", var(Numeric)), ("b", var(Numeric))],
            &result(v(Numeric)),
        ),
        pure(
            "Sub",
            &[("a", var(Numeric)), ("b", var(Numeric))],
            &result(v(Numeric)),
        ),
        pure(
            "Mul",
            &[("a", var(Multipliable)), ("b", var(Multipliable))],
            &result(v(Multipliable)),
        ),
        pure(
            "Lerp",
            &[("a", var(Blendable)), ("b", var(Blendable)), ("t", is(F32))],
            &result(v(Blendable)),
        ),
        pure(
            "Clamp",
            &[
                ("value", var(Numeric)),
                ("min", var(Numeric)),
                ("max", var(Numeric)),
            ],
            &result(v(Numeric)),
        ),
        pure(
            "Remap",
            &[
                ("value", is(F32)),
                ("from_min", is(F32)),
                ("from_max", is(F32)),
                ("to_min", is(F32)),
                ("to_max", is(F32)),
                ("clamp", Setting),
            ],
            &result(t(F32)),
        ),
        pure("Normalize", &[("value", is(Vec3))], &result(t(Vec3))),
        pure(
            "Cross",
            &[("a", is(Vec3)), ("b", is(Vec3))],
            &result(t(Vec3)),
        ),
        pure("Dot", &[("a", is(Vec3)), ("b", is(Vec3))], &result(t(F32))),
        pure(
            "QuatFromEuler",
            &[("degrees", is(Vec3)), ("order", Setting)],
            &result(t(Rotation)),
        ),
        pure(
            "QuatFromAxisAngle",
            &[("axis", is(Vec3)), ("degrees", is(F32))],
            &result(t(Rotation)),
        ),
        pure(
            "BlendTransforms",
            &[
                ("a", is(Transform)),
                ("b", is(Transform)),
                ("weight", weight()),
            ],
            &result(t(Transform)),
        ),
        pure(
            "Compose",
            &[("parent", is(Transform)), ("child", is(Transform))],
            &result(t(Transform)),
        ),
        pure(
            "Inverse",
            &[("value", is(Transform))],
            &result(t(Transform)),
        ),
        pure(
            "ProjectOnPlane",
            &[("value", is(Vec3)), ("normal", is(Vec3))],
            &result(t(Vec3)),
        ),
        // IK.
        mutating(
            "TwoBoneIk",
            true,
            &[
                ("root", Bone),
                ("mid", Bone),
                ("tip", Bone),
                ("target", one_of(Positional)),
                ("pole", is(Vec3)),
                (
                    "max_stretch",
                    ranged(
                        F32,
                        PinRange {
                            min: 1.0,
                            max: 10.0,
                        },
                    ),
                ),
                ("weight", weight()),
            ],
        ),
        mutating(
            "FabrikIk",
            false,
            &[
                ("chain", chain(2)),
                ("target", one_of(Positional)),
                ("tolerance", Setting),
                ("max_iterations", Setting),
                ("weight", weight()),
            ],
        ),
        mutating(
            "CcdIk",
            false,
            &[
                ("chain", chain(2)),
                ("target", one_of(Positional)),
                ("tolerance", Setting),
                ("max_iterations", Setting),
                ("damping_deg", Setting),
                ("weight", weight()),
            ],
        ),
        // Orientation.
        mutating(
            "Aim",
            true,
            &[
                ("bone", Bone),
                ("target", one_of(Positional)),
                ("aim_axis", Setting),
                ("up_axis", Setting),
                (
                    "up_target",
                    FieldType::Pin {
                        ty: PinType::OneOf(Positional),
                        range: None,
                        optional: true,
                    },
                ),
                ("weight", weight()),
            ],
        ),
        mutating(
            "LookAt",
            false,
            &[
                ("chain", chain(1)),
                ("weights", Weights),
                ("target", one_of(Positional)),
                ("aim_axis", Setting),
                ("up_axis", Setting),
                ("limit_deg", ranged(F32, HALF_TURN)),
            ],
        ),
        // Constraints.
        mutating(
            "ParentConstraint",
            true,
            &[
                ("bone", Bone),
                ("parent", is(Transform)),
                ("weight", weight()),
                ("maintain_offset", Setting),
            ],
        ),
        mutating(
            "PositionConstraint",
            true,
            &[
                ("bone", Bone),
                ("target", one_of(Positional)),
                ("weight", weight()),
                ("maintain_offset", Setting),
            ],
        ),
        mutating(
            "RotationConstraint",
            true,
            &[
                ("bone", Bone),
                ("target", one_of(Orientational)),
                ("weight", weight()),
                ("maintain_offset", Setting),
            ],
        ),
        mutating(
            "ScaleConstraint",
            true,
            &[
                ("bone", Bone),
                ("target", one_of(Scalable)),
                ("weight", weight()),
                ("maintain_offset", Setting),
            ],
        ),
        mutating(
            "LimitRotation",
            false,
            &[
                ("bone", Bone),
                ("swing_deg", ranged(F32, HALF_TURN)),
                ("twist_deg", ranged(F32, HALF_TURN)),
            ],
        ),
        mutating(
            "DistributeRotation",
            false,
            &[
                ("chain", chain(1)),
                ("rotation", is(Rotation)),
                ("weights", Weights),
            ],
        ),
        // The world.
        pure(
            "GroundProbe",
            &[
                ("from", is(Vec3)),
                ("direction", is(Vec3)),
                (
                    "max_distance",
                    ranged(
                        F32,
                        PinRange {
                            min: 0.0,
                            max: 10_000.0,
                        },
                    ),
                ),
            ],
            &[
                ("hit", t(Bool), "Whether the ray hit anything."),
                ("position", t(Vec3), "Where it hit (zero on a miss)."),
                (
                    "normal",
                    t(Vec3),
                    "The surface normal there (zero on a miss).",
                ),
            ],
        ),
    ]
}
