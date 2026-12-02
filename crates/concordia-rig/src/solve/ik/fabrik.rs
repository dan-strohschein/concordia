//! FABRIK: forward and backward reaching passes (Aristidou and Lasenby 2011).

use std::num::NonZeroU32;

use concordia_core::math::{Quat, Vec3};

use super::chain::{EPSILON, MAX_CHAIN_JOINTS, direction_or, limit_at, validate_chain};
use super::{ChainJoint, ChainResult, IkError, JointLimit};
use crate::solve::cone::clamp_to_cone;

/// Solves `chain` toward `target` in place with FABRIK, keeping the root fixed; stops at `tolerance` or `max_iterations`.
///
/// Rotations change by the shortest arc per bone, and positions follow from them. A target beyond the chain's
/// length straightens it toward the target in one pass (one iteration).
pub fn fabrik(
    chain: &mut [ChainJoint],
    target: Vec3,
    tolerance: f32,
    max_iterations: NonZeroU32,
    limits: &[JointLimit],
) -> Result<ChainResult, IkError> {
    validate_chain(chain, target, tolerance, limits)?;
    let start_error = tip(chain).distance(target);
    if start_error <= tolerance {
        return Ok(ChainResult {
            iterations: 0,
            reach_error: start_error,
            converged: true,
            degenerate: false,
        });
    }
    let mut work = Work::new(chain);
    let iterations = if chain[0].position.distance(target) >= work.total_length() {
        work.reach_toward(target, limits);
        1
    } else {
        work.iterate(target, tolerance, max_iterations.get(), limits)
    };
    work.write_rotations(chain);
    let reach_error = tip(chain).distance(target);
    Ok(ChainResult {
        iterations,
        reach_error,
        converged: reach_error <= tolerance,
        degenerate: work.degenerate,
    })
}

fn tip(chain: &[ChainJoint]) -> Vec3 {
    chain[chain.len() - 1].position
}

/// Stack scratch space: the input bones and the working joint positions.
struct Work {
    joints: usize,
    positions: [Vec3; MAX_CHAIN_JOINTS],
    bones: [Vec3; MAX_CHAIN_JOINTS],
    lengths: [f32; MAX_CHAIN_JOINTS],
    root_reference: Vec3,
    degenerate: bool,
}

impl Work {
    fn new(chain: &[ChainJoint]) -> Self {
        let mut work = Self {
            joints: chain.len(),
            positions: [Vec3::ZERO; MAX_CHAIN_JOINTS],
            bones: [Vec3::ZERO; MAX_CHAIN_JOINTS],
            lengths: [0.0; MAX_CHAIN_JOINTS],
            root_reference: Vec3::Y,
            degenerate: false,
        };
        for (i, joint) in chain.iter().enumerate() {
            work.positions[i] = joint.position;
        }
        for i in 0..chain.len() - 1 {
            work.bones[i] = chain[i + 1].position - chain[i].position;
            work.lengths[i] = work.bones[i].length();
            work.degenerate |= work.lengths[i] < EPSILON;
        }
        work.root_reference = work.input_direction(0, Vec3::Y);
        work
    }

    fn total_length(&self) -> f32 {
        self.lengths[..self.joints - 1].iter().sum()
    }

    /// Bone `i`'s input direction, or `fallback` for a zero-length bone.
    fn input_direction(&self, i: usize, fallback: Vec3) -> Vec3 {
        direction_or(self.bones[i], fallback)
    }

    /// Alternates forward and backward passes until within `tolerance` or `max` iterations; returns the count.
    fn iterate(&mut self, target: Vec3, tolerance: f32, max: u32, limits: &[JointLimit]) -> u32 {
        let root = self.positions[0];
        let mut iterations = 0;
        while iterations < max && self.positions[self.joints - 1].distance(target) > tolerance {
            self.forward(target);
            self.positions[0] = root;
            self.backward(limits, |p| p);
            iterations += 1;
        }
        iterations
    }

    /// Tip to root: pin the tip on the target and pull each joint along.
    fn forward(&mut self, target: Vec3) {
        self.positions[self.joints - 1] = target;
        for i in (0..self.joints - 1).rev() {
            let back = -self.input_direction(i, Vec3::Y);
            let dir = direction_or(self.positions[i] - self.positions[i + 1], back);
            self.positions[i] = self.positions[i + 1] + dir * self.lengths[i];
        }
    }

    /// Root to tip: re-place each joint at its bone length, aiming at `aim(next position)`, within its cone limit.
    fn backward(&mut self, limits: &[JointLimit], aim: impl Fn(Vec3) -> Vec3) {
        let mut reference = self.root_reference;
        for i in 0..self.joints - 1 {
            let wanted = aim(self.positions[i + 1]) - self.positions[i];
            let dir = direction_or(wanted, self.input_direction(i, reference));
            let dir = clamp_to_cone(dir, reference, limit_at(limits, i).max_bend, None).0;
            self.positions[i + 1] = self.positions[i] + dir * self.lengths[i];
            if self.lengths[i] >= EPSILON {
                reference = dir;
            }
        }
    }

    /// One backward pass that aims every bone at an out-of-reach target, straightening the chain toward it.
    fn reach_toward(&mut self, target: Vec3, limits: &[JointLimit]) {
        self.backward(limits, |_| target);
    }

    /// Turns the solved positions into rotations (shortest arc per bone) and writes positions that follow from them.
    fn write_rotations(&self, chain: &mut [ChainJoint]) {
        let mut delta = Quat::IDENTITY;
        for i in 0..self.joints - 1 {
            if self.lengths[i] >= EPSILON {
                let new_dir = direction_or(self.positions[i + 1] - self.positions[i], Vec3::Y);
                delta = Quat::from_rotation_arc(self.bones[i] / self.lengths[i], new_dir);
            }
            chain[i].rotation = (delta * chain[i].rotation).normalize();
            chain[i + 1].position = chain[i].position + delta * self.bones[i];
        }
        let tip = self.joints - 1;
        chain[tip].rotation = (delta * chain[tip].rotation).normalize();
    }
}
