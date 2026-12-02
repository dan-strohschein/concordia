//! Building the solver units (12.4b) from their `Unit` variants: bones and chains resolved and
//! checked against the skeleton, settings turned into solver arguments.

use std::num::NonZeroU32;
use std::sync::Arc;

use concordia_core::math::Vec3;

use crate::format::{Axis, Unit};
use crate::program::{Binding, RigError};
use crate::solve::ik::{JointLimit, MAX_CHAIN_JOINTS};
use crate::solve::orient::ConstraintKind;
use crate::unit::constraint_units::Constraint;
use crate::unit::ik_units::{ChainIk, ChainSolver, TwoBoneIk};
use crate::unit::orient_units::{Aim, DistributeRotation, LimitRotation, LookAt};
use crate::unit::solver_support::axis_vector;
use crate::unit::world_units::GroundProbe;
use crate::unit::{RigUnit, UnitDescriptor};

/// An IK, orientation, constraint or ground-probe unit, or `None` for other units.
pub(crate) fn build_solver(
    name: &str,
    unit: &Unit,
    desc: &'static UnitDescriptor,
    binding: &Binding,
) -> Result<Option<Arc<dyn RigUnit>>, RigError> {
    let at = Site { name, binding };
    let built: Arc<dyn RigUnit> = match unit {
        Unit::TwoBoneIk { root, mid, tip, .. } => Arc::new(TwoBoneIk {
            desc,
            bones: at.chain3([root, mid, tip])?,
        }),
        Unit::FabrikIk {
            chain,
            tolerance,
            max_iterations,
            ..
        } => Arc::new(ChainIk {
            desc,
            solver: ChainSolver::Fabrik,
            chain: at.chain(chain)?,
            tolerance: *tolerance,
            max_iterations: at.iterations(*max_iterations)?,
            limits: Vec::new(),
        }),
        Unit::CcdIk {
            chain,
            tolerance,
            max_iterations,
            damping_deg,
            ..
        } => {
            let chain = at.chain(chain)?;
            Arc::new(ChainIk {
                desc,
                solver: ChainSolver::Ccd,
                limits: damping(*damping_deg, chain.len()),
                chain,
                tolerance: *tolerance,
                max_iterations: at.iterations(*max_iterations)?,
            })
        }
        Unit::Aim {
            bone,
            aim_axis,
            up_axis,
            ..
        } => {
            let (aim_axis, up_axis) = at.axes(*aim_axis, *up_axis)?;
            Arc::new(Aim {
                desc,
                bone: binding.bone(bone)?,
                aim_axis,
                up_axis,
            })
        }
        Unit::LookAt {
            chain,
            weights,
            aim_axis,
            up_axis,
            ..
        } => {
            let (aim_axis, up_axis) = at.axes(*aim_axis, *up_axis)?;
            Arc::new(LookAt {
                desc,
                chain: at.chain(chain)?,
                weights: at.weights(weights)?,
                aim_axis,
                up_axis,
            })
        }
        Unit::ParentConstraint {
            bone,
            maintain_offset,
            ..
        } => at.constraint(desc, ConstraintKind::Parent, bone, *maintain_offset)?,
        Unit::PositionConstraint {
            bone,
            maintain_offset,
            ..
        } => at.constraint(desc, ConstraintKind::Position, bone, *maintain_offset)?,
        Unit::RotationConstraint {
            bone,
            maintain_offset,
            ..
        } => at.constraint(desc, ConstraintKind::Rotation, bone, *maintain_offset)?,
        Unit::ScaleConstraint {
            bone,
            maintain_offset,
            ..
        } => at.constraint(desc, ConstraintKind::Scale, bone, *maintain_offset)?,
        Unit::LimitRotation { bone, .. } => {
            let bone = binding.bone(bone)?;
            Arc::new(LimitRotation {
                desc,
                bone,
                rest: binding.skeleton.joints()[bone].rest.rotation,
                twist_axis: bone_axis(binding, bone),
            })
        }
        Unit::DistributeRotation { chain, weights, .. } => Arc::new(DistributeRotation {
            desc,
            chain: at.chain(chain)?,
            weights: at.weights(weights)?,
        }),
        Unit::GroundProbe { .. } => Arc::new(GroundProbe { desc }),
        _ => return Ok(None),
    };
    Ok(Some(built))
}

/// The unit being built, for its errors.
struct Site<'a> {
    name: &'a str,
    binding: &'a Binding,
}

impl Site<'_> {
    fn bad(&self, why: impl Into<String>) -> RigError {
        RigError::BadUnit {
            unit: self.name.to_owned(),
            why: why.into(),
        }
    }

    /// A chain's bones, each below the one before, within the solvers' scratch space.
    fn chain(&self, names: &[String]) -> Result<Vec<usize>, RigError> {
        if names.len() > MAX_CHAIN_JOINTS {
            return Err(self.bad(format!(
                "its chain has {} bones; the solvers take at most {MAX_CHAIN_JOINTS}",
                names.len()
            )));
        }
        let bones = names
            .iter()
            .map(|n| self.binding.bone(n))
            .collect::<Result<Vec<_>, _>>()?;
        for (pair, names) in bones.windows(2).zip(names.windows(2)) {
            if !self.is_below(pair[1], pair[0]) {
                return Err(self.bad(format!(
                    "{:?} is not below {:?}; list a chain from root to tip, each bone below the one before",
                    names[1], names[0]
                )));
            }
        }
        Ok(bones)
    }

    /// The root, mid and tip of a two-bone chain.
    fn chain3(&self, names: [&String; 3]) -> Result<[usize; 3], RigError> {
        let chain = self.chain(&names.map(String::clone))?;
        Ok([chain[0], chain[1], chain[2]])
    }

    /// Whether bone `j` is below bone `ancestor`.
    fn is_below(&self, j: usize, ancestor: usize) -> bool {
        let joints = self.binding.skeleton.joints();
        let mut at = joints[j].parent;
        for _ in 0..joints.len() {
            match at {
                Some(p) if p == ancestor => return true,
                Some(p) => at = joints[p].parent,
                None => return false,
            }
        }
        false
    }

    fn iterations(&self, cap: u32) -> Result<NonZeroU32, RigError> {
        NonZeroU32::new(cap).ok_or_else(|| self.bad("max_iterations must be at least 1"))
    }

    /// Weights with a positive sum (validation already checked each and their count).
    fn weights(&self, weights: &[f32]) -> Result<Vec<f32>, RigError> {
        let sum: f32 = weights.iter().sum();
        if sum > 0.0 && sum.is_finite() {
            Ok(weights.to_vec())
        } else {
            Err(self.bad("its weights sum to zero; give at least one bone a share above 0"))
        }
    }

    /// The aim and up axes as vectors, which must not be parallel.
    fn axes(&self, aim: Axis, up: Axis) -> Result<(Vec3, Vec3), RigError> {
        let (a, u) = (axis_vector(aim), axis_vector(up));
        if a.cross(u) == Vec3::ZERO {
            return Err(self.bad(format!(
                "aim_axis {aim:?} and up_axis {up:?} are parallel; pick an up axis across the aim"
            )));
        }
        Ok((a, u))
    }

    fn constraint(
        &self,
        desc: &'static UnitDescriptor,
        kind: ConstraintKind,
        bone: &str,
        maintain_offset: bool,
    ) -> Result<Arc<dyn RigUnit>, RigError> {
        Ok(Arc::new(Constraint {
            desc,
            kind,
            bone: self.binding.bone(bone)?,
            maintain_offset,
        }))
    }
}

/// CCD's per-joint damping (none at 0°).
fn damping(degrees: f32, joints: usize) -> Vec<JointLimit> {
    if degrees > 0.0 {
        let limit = JointLimit {
            damping: Some(degrees.to_radians().clamp(1e-6, std::f32::consts::PI)),
            ..JointLimit::FREE
        };
        vec![limit; joints]
    } else {
        Vec::new()
    }
}

/// A bone's own axis: toward its first child's origin at rest, in the bone's frame (+Y for a
/// leaf or a child at its origin, the glTF bone convention).
fn bone_axis(binding: &Binding, bone: usize) -> Vec3 {
    let joints = binding.skeleton.joints();
    binding.hierarchy.children[bone]
        .first()
        .and_then(|&c| {
            joints[c]
                .offset
                .transform_point3(joints[c].rest.translation)
                .try_normalize()
        })
        .unwrap_or(Vec3::Y)
}
