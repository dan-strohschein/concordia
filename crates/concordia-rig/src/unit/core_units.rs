//! Core units (12.2): read and write bones, controls and parameters.

use crate::format::{ControlValue, PoseSpace, Value};
use crate::program::{Operand, Register, RigFrame};
use crate::unit::rig_unit::{give, pin};
use crate::unit::{RigUnit, UnitDescriptor};

/// `GetBone`: a bone's transform in a space.
pub(crate) struct GetBone {
    pub(crate) desc: &'static UnitDescriptor,
    pub(crate) bone: usize,
    pub(crate) space: PoseSpace,
}

/// `SetBone`: a bone moved toward a transform by weight.
pub(crate) struct SetBone {
    pub(crate) desc: &'static UnitDescriptor,
    pub(crate) bone: usize,
    pub(crate) space: PoseSpace,
    pub(crate) propagate: bool,
}

/// `GetControl`: a control's value (component space for spatial kinds).
pub(crate) struct GetControl {
    pub(crate) desc: &'static UnitDescriptor,
    pub(crate) control: usize,
}

/// `SetControl`: a control's value from a component-space input.
pub(crate) struct SetControl {
    pub(crate) desc: &'static UnitDescriptor,
    pub(crate) control: usize,
}

/// `SetControlFromBone`: a control from a bone's component transform.
pub(crate) struct SetControlFromBone {
    pub(crate) desc: &'static UnitDescriptor,
    pub(crate) control: usize,
    pub(crate) kind: ControlValue,
    pub(crate) bone: usize,
}

/// `GetParam`: a parameter's value.
pub(crate) struct GetParam {
    pub(crate) desc: &'static UnitDescriptor,
    pub(crate) param: usize,
}

impl RigUnit for GetBone {
    fn descriptor(&self) -> &UnitDescriptor {
        self.desc
    }

    fn evaluate(&self, _inputs: &[Operand], outputs: &[Register], frame: &mut RigFrame) {
        let t = frame.bone(self.bone, self.space);
        give(frame, outputs, Value::Transform(t));
    }
}

impl RigUnit for SetBone {
    fn descriptor(&self) -> &UnitDescriptor {
        self.desc
    }

    fn evaluate(&self, inputs: &[Operand], _outputs: &[Register], frame: &mut RigFrame) {
        let value = frame.transform(pin(inputs, 0));
        let weight = frame.f32(pin(inputs, 1));
        frame.set_bone(self.bone, self.space, value, weight, self.propagate);
    }
}

impl RigUnit for GetControl {
    fn descriptor(&self) -> &UnitDescriptor {
        self.desc
    }

    fn evaluate(&self, _inputs: &[Operand], outputs: &[Register], frame: &mut RigFrame) {
        let value = frame.control_component(self.control);
        give(frame, outputs, value);
    }
}

impl RigUnit for SetControl {
    fn descriptor(&self) -> &UnitDescriptor {
        self.desc
    }

    fn evaluate(&self, inputs: &[Operand], _outputs: &[Register], frame: &mut RigFrame) {
        if let Some(value) = frame.value(pin(inputs, 0)) {
            frame.store_control(self.control, value);
        }
    }
}

impl RigUnit for SetControlFromBone {
    fn descriptor(&self) -> &UnitDescriptor {
        self.desc
    }

    fn evaluate(&self, _inputs: &[Operand], _outputs: &[Register], frame: &mut RigFrame) {
        let t = frame.bone(self.bone, PoseSpace::Component);
        let value = match self.kind {
            ControlValue::Vec3 => Value::Vec3(t.translation),
            ControlValue::Rotation => Value::Rotation(t.rotation),
            _ => Value::Transform(t),
        };
        frame.store_control(self.control, value);
    }
}

impl RigUnit for GetParam {
    fn descriptor(&self) -> &UnitDescriptor {
        self.desc
    }

    fn evaluate(&self, _inputs: &[Operand], outputs: &[Register], frame: &mut RigFrame) {
        let value = frame.param_value(self.param);
        give(frame, outputs, value);
    }
}
