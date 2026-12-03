//! The IK units (12.4b): two-bone, FABRIK and CCD over `solve::ik`, writing rotations only
//! (two-bone stretch also moves the mid and tip bones).

use std::num::NonZeroU32;

use concordia_core::math::Vec3;

use crate::format::Value;
use crate::program::{Operand, Register, RigFrame, SolverReport};
use crate::solve::ik::{ChainJoint, JointLimit, MAX_CHAIN_JOINTS, ccd, fabrik, two_bone};
use crate::unit::rig_unit::pin;
use crate::unit::solver_support::{TWO_BONE_TOLERANCE, goal, joint, refused};
use crate::unit::{RigUnit, UnitDescriptor};

/// `TwoBoneIk`: analytic IK of a root, mid and tip bone.
pub(crate) struct TwoBoneIk {
    pub(crate) desc: &'static UnitDescriptor,
    pub(crate) bones: [usize; 3],
}

/// Which iterative solver a chain unit runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChainSolver {
    /// Aristidou and Lasenby's FABRIK.
    Fabrik,
    /// Cyclic coordinate descent.
    Ccd,
}

/// `FabrikIk` and `CcdIk`: iterative IK over a chain.
pub(crate) struct ChainIk {
    pub(crate) desc: &'static UnitDescriptor,
    pub(crate) solver: ChainSolver,
    pub(crate) chain: Vec<usize>,
    pub(crate) tolerance: f32,
    pub(crate) max_iterations: NonZeroU32,
    pub(crate) limits: Vec<JointLimit>,
}

impl RigUnit for TwoBoneIk {
    fn descriptor(&self) -> &UnitDescriptor {
        self.desc
    }

    fn evaluate(&self, inputs: &[Operand], _outputs: &[Register], frame: &mut RigFrame) {
        let (target, tip_rotation) = match frame.value(pin(inputs, 0)) {
            Some(Value::Transform(t)) => (t.translation, Some(t.rotation)),
            Some(Value::Vec3(v)) => (v, None),
            _ => (Vec3::ZERO, None),
        };
        let pole = frame.vec3(pin(inputs, 1));
        let max_stretch = frame.f32(pin(inputs, 2));
        let weight = frame.f32(pin(inputs, 3));
        let [root, mid, tip] = self.bones.map(|j| joint(frame, j));
        let report = match two_bone(root, mid, tip, target, pole, max_stretch) {
            Ok(r) => {
                let solved = [
                    ChainJoint {
                        rotation: r.root_rotation,
                        ..root
                    },
                    ChainJoint {
                        position: r.mid_position,
                        rotation: r.mid_rotation,
                    },
                    ChainJoint {
                        position: r.tip_position,
                        rotation: tip_rotation.unwrap_or(r.tip_rotation),
                    },
                ];
                frame.write_chain(&self.bones, &solved, weight, r.stretch != 1.0);
                SolverReport {
                    iterations: 0,
                    reach_error: r.reach_error,
                    converged: r.reach_error <= TWO_BONE_TOLERANCE,
                    degenerate: r.degenerate,
                    clamped: false,
                    goal: None,
                }
            }
            Err(_) => refused(tip.position.distance(target)),
        };
        let goal = goal(self.bones[0], self.bones[2], target, Some(pole));
        frame.record_solver(SolverReport { goal, ..report });
    }
}

impl RigUnit for ChainIk {
    fn descriptor(&self) -> &UnitDescriptor {
        self.desc
    }

    fn evaluate(&self, inputs: &[Operand], _outputs: &[Register], frame: &mut RigFrame) {
        let target = frame.position(pin(inputs, 0));
        let weight = frame.f32(pin(inputs, 1));
        let n = self.chain.len();
        let mut joints = [ChainJoint {
            position: Vec3::ZERO,
            rotation: Default::default(),
        }; MAX_CHAIN_JOINTS];
        for (slot, &j) in joints.iter_mut().zip(&self.chain) {
            *slot = joint(frame, j);
        }
        let tip = joints[n - 1].position;
        let solved = &mut joints[..n];
        let result = match self.solver {
            ChainSolver::Fabrik => fabrik(
                solved,
                target,
                self.tolerance,
                self.max_iterations,
                &self.limits,
            ),
            ChainSolver::Ccd => ccd(
                solved,
                target,
                self.tolerance,
                self.max_iterations,
                &self.limits,
            ),
        };
        let report = match result {
            Ok(r) => {
                frame.write_chain(&self.chain, solved, weight, false);
                SolverReport {
                    iterations: r.iterations,
                    reach_error: r.reach_error,
                    converged: r.converged,
                    degenerate: r.degenerate,
                    clamped: false,
                    goal: None,
                }
            }
            Err(_) => refused(tip.distance(target)),
        };
        let goal = goal(self.chain[0], self.chain[n - 1], target, None);
        frame.record_solver(SolverReport { goal, ..report });
    }
}
