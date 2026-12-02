//! `GroundProbe` (12.4b, R11): a ray cast through the frame's `RigWorld`.

use concordia_core::math::Vec3;

use crate::format::Value;
use crate::program::{Operand, Register, RigFrame};
use crate::unit::rig_unit::pin;
use crate::unit::{RigUnit, UnitDescriptor};

/// `GroundProbe`: hit flag, position and normal, in component space (a miss gives zeros).
pub(crate) struct GroundProbe {
    pub(crate) desc: &'static UnitDescriptor,
}

impl RigUnit for GroundProbe {
    fn descriptor(&self) -> &UnitDescriptor {
        self.desc
    }

    fn evaluate(&self, inputs: &[Operand], outputs: &[Register], frame: &mut RigFrame) {
        let from = frame.vec3(pin(inputs, 0));
        let direction = frame.vec3(pin(inputs, 1));
        let max_distance = frame.f32(pin(inputs, 2));
        let hit = frame.raycast(from, direction, max_distance);
        let (position, normal) = hit.map_or((Vec3::ZERO, Vec3::ZERO), |h| (h.position, h.normal));
        let values = [
            Value::Bool(hit.is_some()),
            Value::Vec3(position),
            Value::Vec3(normal),
        ];
        for (&out, value) in outputs.iter().zip(values) {
            frame.set_output(out, value);
        }
    }
}
