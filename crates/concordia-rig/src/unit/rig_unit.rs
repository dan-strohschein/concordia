//! The `RigUnit` trait (12.2, ADR-0260 item 3): built-in and custom units take one path through
//! the compiler, which knows only their descriptors.

use std::sync::Arc;

use crate::format::Unit;
use crate::program::binding::unresolved;
use crate::program::{Binding, Operand, Register, RigError, RigFrame, Source};
use crate::unit::core_units::{
    GetBone, GetControl, GetParam, SetBone, SetControl, SetControlFromBone,
};
use crate::unit::math_units::{
    Add, BlendTransforms, Clamp, Compose, Cross, Dot, Inverse, Lerp, Mul, Normalize,
    ProjectOnPlane, QuatFromAxisAngle, QuatFromEuler, Remap, Sub,
};
use crate::unit::solver_build::build_solver;
use crate::unit::{UnitCatalog, UnitDescriptor, builtin};

/// A rig unit: what it takes and gives, and how it runs.
///
/// The compiler resolves the descriptor's pin fields (`FieldType::Pin`) to `inputs`, in
/// descriptor order, and gives each output a register, in descriptor order. A unit must not
/// allocate in `evaluate`, and must write finite values (degenerate inputs need fallbacks).
pub trait RigUnit: Send + Sync {
    /// Its fields, outputs, purity and invertibility.
    fn descriptor(&self) -> &UnitDescriptor;

    /// Runs it once: reads `inputs` through `frame`, writes `outputs`, bones or controls.
    fn evaluate(&self, inputs: &[Operand], outputs: &[Register], frame: &mut RigFrame);
}

/// Input `k` of a unit (absent if the unit has fewer).
pub(crate) fn pin(inputs: &[Operand], k: usize) -> Operand {
    inputs.get(k).copied().unwrap_or(Operand(Source::Absent))
}

/// Writes a unit's first output, if it has one.
pub(crate) fn give(frame: &mut RigFrame, outputs: &[Register], value: crate::format::Value) {
    if let Some(&out) = outputs.first() {
        frame.set_output(out, value);
    }
}

/// Builds unit `name` of the rig, with its settings resolved against `binding`; custom units
/// come from `catalog`.
pub(crate) fn instantiate(
    name: &str,
    unit: &Unit,
    binding: &Binding,
    catalog: &dyn UnitCatalog,
) -> Result<Arc<dyn RigUnit>, RigError> {
    if let Unit::Custom { unit: kind, .. } = unit {
        return catalog.custom_unit(kind).ok_or_else(|| {
            no_evaluator(
                name,
                kind,
                "register its RigUnit with the catalogue that names it",
            )
        });
    }
    let desc = builtin(unit.variant_name())
        .ok_or_else(|| no_evaluator(name, unit.variant_name(), "it has no descriptor"))?;
    if let Some(core) = build_core(unit, desc, binding)? {
        return Ok(core);
    }
    if let Some(solver) = build_solver(name, unit, desc, binding)? {
        return Ok(solver);
    }
    build_math(unit, desc)
        .ok_or_else(|| no_evaluator(name, unit.variant_name(), "it has no RigUnit"))
}

/// A core unit (bones, controls, parameters), or `None` for other units.
fn build_core(
    unit: &Unit,
    desc: &'static UnitDescriptor,
    binding: &Binding,
) -> Result<Option<Arc<dyn RigUnit>>, RigError> {
    let control = |name: &str| {
        binding
            .control(name)
            .ok_or_else(|| unresolved("control", name))
    };
    let built: Arc<dyn RigUnit> = match unit {
        Unit::GetBone { bone, space } => Arc::new(GetBone {
            desc,
            bone: binding.bone(bone)?,
            space: *space,
        }),
        Unit::SetBone {
            bone,
            space,
            propagate,
            ..
        } => Arc::new(SetBone {
            desc,
            bone: binding.bone(bone)?,
            space: *space,
            propagate: *propagate,
        }),
        Unit::GetControl { control: c } => Arc::new(GetControl {
            desc,
            control: control(c)?,
        }),
        Unit::SetControl { control: c, .. } => Arc::new(SetControl {
            desc,
            control: control(c)?,
        }),
        Unit::SetControlFromBone { control: c, bone } => Arc::new(SetControlFromBone {
            desc,
            control: control(c)?,
            kind: binding.controls[control(c)?].kind,
            bone: binding.bone(bone)?,
        }),
        Unit::GetParam { param } => Arc::new(GetParam {
            desc,
            param: binding
                .param(param)
                .ok_or_else(|| unresolved("parameter", param))?,
        }),
        _ => return Ok(None),
    };
    Ok(Some(built))
}

/// A math unit, or `None` for other units.
fn build_math(unit: &Unit, desc: &'static UnitDescriptor) -> Option<Arc<dyn RigUnit>> {
    let built: Arc<dyn RigUnit> = match unit {
        Unit::Add { .. } => Arc::new(Add { desc }),
        Unit::Sub { .. } => Arc::new(Sub { desc }),
        Unit::Mul { .. } => Arc::new(Mul { desc }),
        Unit::Lerp { .. } => Arc::new(Lerp { desc }),
        Unit::Clamp { .. } => Arc::new(Clamp { desc }),
        Unit::Remap { clamp, .. } => Arc::new(Remap {
            desc,
            clamp: *clamp,
        }),
        Unit::Normalize { .. } => Arc::new(Normalize { desc }),
        Unit::Cross { .. } => Arc::new(Cross { desc }),
        Unit::Dot { .. } => Arc::new(Dot { desc }),
        Unit::QuatFromEuler { order, .. } => Arc::new(QuatFromEuler {
            desc,
            order: *order,
        }),
        Unit::QuatFromAxisAngle { .. } => Arc::new(QuatFromAxisAngle { desc }),
        Unit::BlendTransforms { .. } => Arc::new(BlendTransforms { desc }),
        Unit::Compose { .. } => Arc::new(Compose { desc }),
        Unit::Inverse { .. } => Arc::new(Inverse { desc }),
        Unit::ProjectOnPlane { .. } => Arc::new(ProjectOnPlane { desc }),
        _ => return None,
    };
    Some(built)
}

fn no_evaluator(unit: &str, kind: &str, fix: &str) -> RigError {
    RigError::NoEvaluator {
        unit: unit.to_owned(),
        kind: kind.to_owned(),
        fix: fix.to_owned(),
    }
}
