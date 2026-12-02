//! A project's custom unit for the 12.7 tests: `crane/couple`, a joint coupling that turns a
//! driven joint by `ratio` times the driver's angle about `axis`.

use std::num::NonZeroU32;
use std::sync::Arc;

use concordia_core::math::{Quat, Vec3};
use concordia_rig::format::{ControlValue, Value};
use concordia_rig::program::{Operand, Register, RigFrame};
use concordia_rig::unit::{
    CustomUnit, FieldType, InputDesc, OutputDesc, PinRange, PinType, Purity, RigUnit,
    UnitDescriptor,
};

/// The unit's registered name.
pub const COUPLE: &str = "crane/couple";

/// The joint coupling.
pub struct Couple {
    desc: UnitDescriptor,
}

impl RigUnit for Couple {
    fn descriptor(&self) -> &UnitDescriptor {
        &self.desc
    }

    fn evaluate(&self, inputs: &[Operand], outputs: &[Register], frame: &mut RigFrame) {
        let angle = frame.f32(inputs[0]) * frame.f32(inputs[1]);
        let axis = frame.vec3(inputs[2]).normalize_or_zero();
        let turn = match axis == Vec3::ZERO {
            true => Quat::IDENTITY,
            false => Quat::from_axis_angle(axis, angle.to_radians()),
        };
        frame.set_output(outputs[0], Value::Rotation(turn));
    }
}

fn pin(name: &str, kind: ControlValue, range: Option<PinRange>, doc: &str) -> InputDesc {
    InputDesc {
        name: name.into(),
        ty: FieldType::Pin {
            ty: PinType::Is(kind),
            range,
            optional: false,
        },
        doc: doc.into(),
    }
}

/// The coupling's descriptor.
pub fn couple_descriptor() -> UnitDescriptor {
    UnitDescriptor {
        name: COUPLE.into(),
        doc: "Turns a driven joint by `ratio` times the driver's angle about `axis`.".into(),
        purity: Purity::Pure,
        invertible: false,
        inputs: vec![
            pin(
                "angle",
                ControlValue::F32,
                None,
                "The driver's angle in degrees.",
            ),
            pin(
                "ratio",
                ControlValue::F32,
                Some(PinRange {
                    min: -10.0,
                    max: 10.0,
                }),
                "Driven turns per driver turn.",
            ),
            pin(
                "axis",
                ControlValue::Vec3,
                None,
                "The axis both joints turn about.",
            ),
        ],
        outputs: vec![OutputDesc {
            name: "rotation".into(),
            ty: PinType::Is(ControlValue::Rotation),
            doc: "The driven joint's rotation.".into(),
        }],
    }
}

/// A unit with `desc`.
pub fn with_descriptor(desc: UnitDescriptor) -> Arc<dyn RigUnit> {
    Arc::new(Couple { desc })
}

/// The coupling at `version`, ready to register.
pub fn couple(version: u32) -> CustomUnit {
    let version = NonZeroU32::new(version).expect("a non-zero version");
    CustomUnit::new(with_descriptor(couple_descriptor()), version).expect("a valid unit")
}
