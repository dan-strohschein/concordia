//! The orientation units (12.4b): aim, look-at, rotation limits and distribution over
//! `solve::orient`, writing rotations only.

use concordia_core::math::{Quat, Vec3};
use concordia_scene::builtin::Transform;

use crate::format::PoseSpace;
use crate::program::{Operand, Register, RigFrame, SolverReport};
use crate::solve::ik::{ChainJoint, MAX_CHAIN_JOINTS};
use crate::solve::orient::{aim, distribute_rotation, limit_rotation, look_at};
use crate::unit::rig_unit::pin;
use crate::unit::solver_support::{AIM_TOLERANCE, aim_error, done, goal, joint, refused};
use crate::unit::{RigUnit, UnitDescriptor};

/// `Aim`: one bone's axis turned at a target, rolled by an up target.
pub(crate) struct Aim {
    pub(crate) desc: &'static UnitDescriptor,
    pub(crate) bone: usize,
    pub(crate) aim_axis: Vec3,
    pub(crate) up_axis: Vec3,
}

/// `LookAt`: an aim spread along a chain by weights, inside a cone.
pub(crate) struct LookAt {
    pub(crate) desc: &'static UnitDescriptor,
    pub(crate) chain: Vec<usize>,
    pub(crate) weights: Vec<f32>,
    pub(crate) aim_axis: Vec3,
    pub(crate) up_axis: Vec3,
}

/// `LimitRotation`: a bone's rotation from rest, clamped in swing and in twist about its axis.
pub(crate) struct LimitRotation {
    pub(crate) desc: &'static UnitDescriptor,
    pub(crate) bone: usize,
    pub(crate) rest: Quat,
    pub(crate) twist_axis: Vec3,
}

/// `DistributeRotation`: a component-space turn spread along a chain by weights.
pub(crate) struct DistributeRotation {
    pub(crate) desc: &'static UnitDescriptor,
    pub(crate) chain: Vec<usize>,
    pub(crate) weights: Vec<f32>,
}

impl RigUnit for Aim {
    fn descriptor(&self) -> &UnitDescriptor {
        self.desc
    }

    fn evaluate(&self, inputs: &[Operand], _outputs: &[Register], frame: &mut RigFrame) {
        let now = joint(frame, self.bone);
        let target = frame.position(pin(inputs, 0));
        let up = pin(inputs, 1);
        let up_target = if up.is_present() {
            frame.position(up)
        } else {
            now.position + frame.world_up()
        };
        let weight = frame.f32(pin(inputs, 2));
        let solved = aim(
            now.rotation,
            now.position,
            target,
            self.aim_axis,
            self.up_axis,
            up_target,
        );
        let report = match solved {
            Ok(a) => {
                let turned = ChainJoint {
                    rotation: a.rotation,
                    ..now
                };
                frame.write_chain(&[self.bone], &[turned], weight, false);
                aimed(
                    frame,
                    self.bone,
                    self.aim_axis,
                    target,
                    a.degenerate.is_some(),
                    false,
                )
            }
            Err(_) => refused(aim_error(frame, self.bone, self.aim_axis, target)),
        };
        let goal = goal(self.bone, self.bone, target, None);
        frame.record_solver(SolverReport { goal, ..report });
    }
}

impl RigUnit for LookAt {
    fn descriptor(&self) -> &UnitDescriptor {
        self.desc
    }

    fn evaluate(&self, inputs: &[Operand], _outputs: &[Register], frame: &mut RigFrame) {
        let target = frame.position(pin(inputs, 0));
        let limit_deg = frame.f32(pin(inputs, 1));
        let n = self.chain.len();
        let mut joints = [ChainJoint {
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
        }; MAX_CHAIN_JOINTS];
        let mut rotations = [Quat::IDENTITY; MAX_CHAIN_JOINTS];
        for ((slot, rotation), &j) in joints.iter_mut().zip(&mut rotations).zip(&self.chain) {
            *slot = joint(frame, j);
            *rotation = slot.rotation;
        }
        let end = self.chain[n - 1];
        let looked = look_at(
            &mut rotations[..n],
            joints[n - 1].position,
            &self.weights,
            target,
            self.aim_axis,
            self.up_axis,
            limit_deg,
        );
        let report = match looked {
            Ok(r) => {
                for (slot, rotation) in joints.iter_mut().zip(&rotations[..n]) {
                    slot.rotation = *rotation;
                }
                frame.write_chain(&self.chain, &joints[..n], 1.0, false);
                let degenerate = r.degenerate.is_some();
                aimed(frame, end, self.aim_axis, target, degenerate, r.clamped)
            }
            Err(_) => refused(aim_error(frame, end, self.aim_axis, target)),
        };
        let goal = goal(self.chain[0], end, target, None);
        frame.record_solver(SolverReport { goal, ..report });
    }
}

/// The report of an aim at `target` by bone `j`'s `axis`, measured after the write.
fn aimed(
    frame: &mut RigFrame,
    j: usize,
    axis: Vec3,
    target: Vec3,
    degenerate: bool,
    clamped: bool,
) -> SolverReport {
    let reach_error = aim_error(frame, j, axis, target);
    SolverReport {
        iterations: 0,
        reach_error,
        converged: reach_error <= AIM_TOLERANCE,
        degenerate,
        clamped,
        goal: None,
    }
}

impl RigUnit for LimitRotation {
    fn descriptor(&self) -> &UnitDescriptor {
        self.desc
    }

    fn evaluate(&self, inputs: &[Operand], _outputs: &[Register], frame: &mut RigFrame) {
        let swing_deg = frame.f32(pin(inputs, 0));
        let twist_deg = frame.f32(pin(inputs, 1));
        let local = frame.bone(self.bone, PoseSpace::Local);
        let from_rest = self.rest.conjugate() * local.rotation;
        let report = match limit_rotation(from_rest, self.twist_axis, swing_deg, twist_deg) {
            Ok(l) if l.clamped => {
                let limited = Transform {
                    rotation: (self.rest * l.rotation).normalize(),
                    ..local
                };
                frame.set_bone(self.bone, PoseSpace::Local, limited, 1.0, true);
                done(false, true)
            }
            Ok(_) => done(false, false),
            Err(_) => refused(0.0),
        };
        frame.record_solver(report);
    }
}

impl RigUnit for DistributeRotation {
    fn descriptor(&self) -> &UnitDescriptor {
        self.desc
    }

    fn evaluate(&self, inputs: &[Operand], _outputs: &[Register], frame: &mut RigFrame) {
        let rotation = frame.rotation(pin(inputs, 0));
        let n = self.chain.len();
        let mut shares = [Quat::IDENTITY; MAX_CHAIN_JOINTS];
        let report = match distribute_rotation(rotation, &self.weights, &mut shares[..n]) {
            Ok(()) => {
                let mut joints = [ChainJoint {
                    position: Vec3::ZERO,
                    rotation: Quat::IDENTITY,
                }; MAX_CHAIN_JOINTS];
                let mut turned = Quat::IDENTITY;
                for ((slot, share), &j) in joints.iter_mut().zip(&shares).zip(&self.chain) {
                    turned = (turned * *share).normalize();
                    let now = joint(frame, j);
                    *slot = ChainJoint {
                        rotation: (turned * now.rotation).normalize(),
                        ..now
                    };
                }
                frame.write_chain(&self.chain, &joints[..n], 1.0, false);
                done(false, false)
            }
            Err(_) => refused(0.0),
        };
        frame.record_solver(report);
    }
}
