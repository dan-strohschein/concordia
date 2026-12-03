//! A pose library checked against its rig's controls.

use super::{ControlPose, PoseLibrary};
use crate::format::{Rig, Value};
use crate::program::values::is_finite;
use crate::validate::{
    RigDiagnostic, RigDiagnosticKind, check_name, check_value, ptr, unknown, wrong_kind,
};

/// Every problem in `library` against `rig`, sorted by path: pose names, unknown controls (with
/// the nearest name), values of the wrong kind, non-finite values and non-unit rotations.
pub fn validate_pose_library(library: &PoseLibrary, rig: &Rig) -> Vec<RigDiagnostic> {
    let mut out = Vec::new();
    for (name, pose) in &library.poses {
        let at = ptr("/poses", name);
        check_name(name, &at, &mut out);
        out.extend(validate_pose(pose, rig, &at));
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// Every problem in `pose` against `rig`'s controls, with paths under `at`.
pub fn validate_pose(pose: &ControlPose, rig: &Rig, at: &str) -> Vec<RigDiagnostic> {
    let mut out = Vec::new();
    for (name, value) in pose {
        check_entry(rig, name, value, &ptr(at, name), &mut out);
    }
    out
}

/// One control value: the control exists, and the value fits it.
fn check_entry(rig: &Rig, name: &str, value: &Value, at: &str, out: &mut Vec<RigDiagnostic>) {
    let Some(control) = rig.controls.get(name) else {
        out.push(unknown(
            "control",
            name,
            rig.controls.keys().map(String::as_str),
            at,
        ));
        return;
    };
    if value.kind() != control.value {
        out.push(wrong_kind(name, control.value, value.kind(), at));
        return;
    }
    if !is_finite(value) {
        out.push(
            RigDiagnostic::new(
                RigDiagnosticKind::Range,
                at,
                format!("control `{name}`'s value is not finite"),
            )
            .suggesting(Some("write finite numbers".into())),
        );
        return;
    }
    check_value(value, at, out);
}
