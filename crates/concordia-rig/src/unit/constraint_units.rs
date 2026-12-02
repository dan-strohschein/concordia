//! The constraint units (12.4b): parent, position, rotation and scale over
//! `solve::orient::{constraint_offset, constrain}`, blended by weight.

use concordia_scene::builtin::Transform;

use crate::format::{PoseSpace, Value};
use crate::program::{Operand, Register, RigFrame};
use crate::solve::orient::{ConstraintKind, constrain, constraint_offset};
use crate::unit::rig_unit::pin;
use crate::unit::solver_support::{done, refused};
use crate::unit::{RigUnit, UnitDescriptor};

/// A constraint on one bone; with `maintain_offset` it keeps its bind offset from the driver
/// (captured by `RigProgram::frame`, or on its first run).
pub(crate) struct Constraint {
    pub(crate) desc: &'static UnitDescriptor,
    pub(crate) kind: ConstraintKind,
    pub(crate) bone: usize,
    pub(crate) maintain_offset: bool,
}

impl RigUnit for Constraint {
    fn descriptor(&self) -> &UnitDescriptor {
        self.desc
    }

    fn evaluate(&self, inputs: &[Operand], _outputs: &[Register], frame: &mut RigFrame) {
        let driver = driver(self.kind, frame.value(pin(inputs, 0)));
        let weight = frame.f32(pin(inputs, 1)).clamp(0.0, 1.0);
        let driven = frame.bone(self.bone, PoseSpace::Component);
        let offset = match self.offset(frame, &driven, &driver) {
            Ok(offset) => offset,
            Err(()) => return frame.record_solver(refused(0.0)),
        };
        let report = match constrain(self.kind, &driven, &driver, offset.as_ref(), weight) {
            Ok(constrained) => {
                if weight > 0.0 {
                    frame.set_bone(self.bone, PoseSpace::Component, constrained, 1.0, true);
                }
                done(false, false)
            }
            Err(_) => refused(0.0),
        };
        frame.record_solver(report);
    }
}

impl Constraint {
    /// The offset to keep: none, the one captured, or one captured now.
    fn offset(
        &self,
        frame: &mut RigFrame,
        driven: &Transform,
        driver: &Transform,
    ) -> Result<Option<Transform>, ()> {
        if !self.maintain_offset {
            return Ok(None);
        }
        if let Some(offset) = frame.unit_offset() {
            return Ok(Some(offset));
        }
        let offset = constraint_offset(self.kind, driven, driver).map_err(|_| ())?;
        frame.set_unit_offset(offset);
        Ok(Some(offset))
    }
}

/// The driver as a transform: a vector is a position (a scale for scale constraints), a
/// rotation a turn, a transform itself.
fn driver(kind: ConstraintKind, value: Option<Value>) -> Transform {
    match value {
        Some(Value::Transform(t)) => t,
        Some(Value::Vec3(v)) if kind == ConstraintKind::Scale => Transform {
            scale: v,
            ..Transform::default()
        },
        Some(Value::Vec3(v)) => Transform {
            translation: v,
            ..Transform::default()
        },
        Some(Value::Rotation(q)) => Transform {
            rotation: q,
            ..Transform::default()
        },
        _ => Transform::default(),
    }
}
