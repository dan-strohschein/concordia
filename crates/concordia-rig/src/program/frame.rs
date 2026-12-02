//! `RigFrame`: one rig instance's working state (12.2): the pose, controls, parameters and
//! registers, with values checked where they enter and storage sized once.

use std::sync::Arc;

use concordia_anim::{Pose, blend_transform, matrix_transform, transform_matrix};
use concordia_core::math::{Mat4, Quat, Vec3};
use concordia_scene::builtin::Transform;

use crate::format::{ControlValue, PoseSpace, Value};
use crate::program::RigError;
use crate::program::binding::{Binding, SpaceRef};
use crate::program::pose_cache::PoseCache;
use crate::program::stats::{RigStats, SolverStats};
use crate::program::values::{Reject, admit, apply, inverse, transform_is_finite, value_matrix};

/// A control's slot in a program (`RigProgram::control`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ControlSlot(pub(crate) u32);

/// A parameter's slot in a program (`RigProgram::param`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ParamSlot(pub(crate) u32);

/// A unit output's register.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Register(pub(crate) u32);

/// Where a unit input reads from, resolved at compile; read it with [`RigFrame::value`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Operand(pub(crate) Source);

/// The resolved source of an input.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Source {
    /// An optional input left out.
    Absent,
    /// A literal.
    Lit(Value),
    /// A parameter's slot.
    Param(usize),
    /// A control's slot (read in component space).
    Control(usize),
    /// A bone's index (its component transform).
    Bone(usize),
    /// Another unit's output.
    Reg(usize),
}

impl Operand {
    /// Whether the input was given (optional inputs may be left out).
    pub fn is_present(&self) -> bool {
        !matches!(self.0, Source::Absent)
    }
}

/// One rig instance's working state: the pose being solved, controls, parameters, registers
/// and the last evaluation's stats. Make one with `RigProgram::frame`.
#[derive(Debug, Clone)]
pub struct RigFrame {
    binding: Arc<Binding>,
    pose: Pose,
    cache: PoseCache,
    world: Mat4,
    world_inv: Mat4,
    controls: Vec<Value>,
    params: Vec<Value>,
    registers: Vec<Value>,
    stats: RigStats,
    current: u32,
}

impl RigFrame {
    /// A frame at the rest pose, with initial controls, default parameters and `registers`.
    pub(crate) fn new(binding: Arc<Binding>, registers: Vec<Value>, solvers: usize) -> Self {
        let pose = binding.skeleton.rest_pose();
        let cache = PoseCache::new(pose.bones.len());
        let controls = binding.controls.iter().map(|c| c.initial).collect();
        let params = binding.params.iter().map(|p| p.default).collect();
        Self {
            binding,
            pose,
            cache,
            world: Mat4::IDENTITY,
            world_inv: Mat4::IDENTITY,
            controls,
            params,
            registers,
            stats: RigStats {
                solvers: Vec::with_capacity(solvers),
                ..RigStats::default()
            },
            current: 0,
        }
    }

    /// Whether this frame was made for `binding`.
    pub(crate) fn belongs_to(&self, binding: &Arc<Binding>) -> bool {
        Arc::ptr_eq(&self.binding, binding)
    }

    /// The pose: the input until evaluated, then the solved pose (local transforms).
    pub fn pose(&self) -> &Pose {
        &self.pose
    }

    /// Sets the input pose (local transforms, one per bone, all finite), reusing storage.
    pub fn set_pose(&mut self, pose: &Pose) -> Result<(), RigError> {
        let expected = self.pose.bones.len();
        if pose.bones.len() != expected {
            return Err(RigError::PoseSize {
                expected,
                got: pose.bones.len(),
            });
        }
        if let Some((j, t)) = pose
            .bones
            .iter()
            .enumerate()
            .find(|(_, t)| !transform_is_finite(t))
        {
            let name = &self.binding.skeleton.joints()[j].name;
            return Err(RigError::NonFinite {
                what: format!("bone {name:?} of the input pose"),
                value: format!("{t:?}"),
            });
        }
        self.pose.bones.copy_from_slice(&pose.bones);
        self.cache.invalidate_all();
        Ok(())
    }

    /// Sets where component space sits in the world (finite, invertible).
    pub fn set_world(&mut self, world: Transform) -> Result<(), RigError> {
        if !transform_is_finite(&world) {
            return Err(RigError::SingularWorld);
        }
        let m = transform_matrix(&world);
        let inv = inverse(m).ok_or(RigError::SingularWorld)?;
        self.world = m;
        self.world_inv = inv;
        Ok(())
    }

    /// A control's value, in its own space.
    pub fn control(&self, slot: ControlSlot) -> Option<Value> {
        self.controls.get(slot.0 as usize).copied()
    }

    /// Sets a control's value, in its own space: of the control's kind, finite, rotations of
    /// non-zero length (normalized); clamped to its limits.
    pub fn set_control(&mut self, slot: ControlSlot, value: Value) -> Result<(), RigError> {
        let c = slot.0 as usize;
        let spec = self.binding.controls.get(c).ok_or(RigError::BadSlot {
            what: "control",
            index: slot.0,
            len: self.binding.controls.len(),
        })?;
        let what = || format!("control {:?}", spec.name);
        let stored = admit(spec.kind, spec.limits.as_ref(), value)
            .map_err(|r| refused(r, what(), spec.kind, &value))?;
        self.controls[c] = stored;
        Ok(())
    }

    /// A parameter's value.
    pub fn param(&self, slot: ParamSlot) -> Option<Value> {
        self.params.get(slot.0 as usize).copied()
    }

    /// Sets a parameter: of its default's kind, finite, rotations of non-zero length.
    pub fn set_param(&mut self, slot: ParamSlot, value: Value) -> Result<(), RigError> {
        let p = slot.0 as usize;
        let spec = self.binding.params.get(p).ok_or(RigError::BadSlot {
            what: "parameter",
            index: slot.0,
            len: self.binding.params.len(),
        })?;
        let kind = spec.default.kind();
        let stored = admit(kind, None, value)
            .map_err(|r| refused(r, format!("parameter {:?}", spec.name), kind, &value))?;
        self.params[p] = stored;
        Ok(())
    }

    /// What the last evaluation did.
    pub fn stats(&self) -> &RigStats {
        &self.stats
    }

    /// An input's value (`None`: an optional input left out).
    pub fn value(&mut self, input: Operand) -> Option<Value> {
        Some(match input.0 {
            Source::Absent => return None,
            Source::Lit(v) => v,
            Source::Param(p) => self.params[p],
            Source::Control(c) => self.control_component(c),
            Source::Bone(j) => Value::Transform(self.bone(j, PoseSpace::Component)),
            Source::Reg(r) => self.registers[r],
        })
    }

    /// A number input (0 if it isn't one).
    pub fn f32(&mut self, input: Operand) -> f32 {
        match self.value(input) {
            Some(Value::F32(x)) => x,
            _ => 0.0,
        }
    }

    /// A vector input (zero if it isn't one).
    pub fn vec3(&mut self, input: Operand) -> Vec3 {
        match self.value(input) {
            Some(Value::Vec3(v)) => v,
            _ => Vec3::ZERO,
        }
    }

    /// A rotation input (identity if it isn't one).
    pub fn rotation(&mut self, input: Operand) -> Quat {
        match self.value(input) {
            Some(Value::Rotation(q)) => q,
            _ => Quat::IDENTITY,
        }
    }

    /// A transform input (identity if it isn't one).
    pub fn transform(&mut self, input: Operand) -> Transform {
        match self.value(input) {
            Some(Value::Transform(t)) => t,
            _ => Transform::default(),
        }
    }

    /// A position input: a vector, or a transform's translation (zero otherwise).
    pub fn position(&mut self, input: Operand) -> Vec3 {
        match self.value(input) {
            Some(Value::Vec3(v)) => v,
            Some(Value::Transform(t)) => t.translation,
            _ => Vec3::ZERO,
        }
    }

    /// Writes a unit output.
    pub fn set_output(&mut self, output: Register, value: Value) {
        if let Some(r) = self.registers.get_mut(output.0 as usize) {
            *r = value;
        }
    }

    /// Records the running solver's result in the stats.
    pub fn record_solver(&mut self, iterations: u32, reach_error: f32, converged: bool) {
        self.stats.record(SolverStats {
            unit: self.current,
            iterations,
            reach_error,
            converged,
        });
    }

    /// Starts an evaluation: clears the stats.
    pub(crate) fn begin(&mut self) {
        self.stats.clear();
    }

    /// Marks unit `unit` as running.
    pub(crate) fn enter(&mut self, unit: u32) {
        self.current = unit;
        self.stats.units_run = self.stats.units_run.saturating_add(1);
    }

    /// A parameter's value by index.
    pub(crate) fn param_value(&self, p: usize) -> Value {
        self.params[p]
    }

    /// Bone `j`'s transform in `space`.
    pub(crate) fn bone(&mut self, j: usize, space: PoseSpace) -> Transform {
        match space {
            PoseSpace::Local => self.pose.bones[j],
            PoseSpace::Component => matrix_transform(self.model(j)),
            PoseSpace::World => matrix_transform(self.world * self.model(j)),
        }
    }

    /// Moves bone `j` `weight` of the way to `value` (in `space`); with `propagate` off its
    /// children keep their component transforms. Weight 0 writes nothing.
    pub(crate) fn set_bone(
        &mut self,
        j: usize,
        space: PoseSpace,
        value: Transform,
        weight: f32,
        propagate: bool,
    ) {
        let w = if weight > 0.0 { weight.min(1.0) } else { 0.0 };
        if w == 0.0 {
            return;
        }
        if !transform_is_finite(&value) {
            self.stats.rejected_writes += 1;
            return;
        }
        let target = blend(&self.bone(j, space), &value, w);
        let component = match space {
            PoseSpace::Local => None,
            PoseSpace::Component => Some(transform_matrix(&target)),
            PoseSpace::World => Some(self.world_inv * transform_matrix(&target)),
        };
        let local = match component {
            None => Some(target),
            Some(m) => self.local_for(j, m),
        };
        match local.filter(transform_is_finite) {
            Some(local) => self.write_local(j, local, propagate),
            None => self.stats.rejected_writes += 1,
        }
    }

    /// The local transform that puts bone `j` at component matrix `m` (`None`: its parent frame
    /// is singular).
    fn local_for(&mut self, j: usize, m: Mat4) -> Option<Transform> {
        let frame = self.cache.parent_frame(&self.binding, &self.pose.bones, j);
        Some(matrix_transform(inverse(frame)? * m))
    }

    /// Writes bone `j`'s local transform; without `propagate`, its children are re-parented so
    /// their component matrices stay where they were.
    fn write_local(&mut self, j: usize, local: Transform, propagate: bool) {
        let binding = Arc::clone(&self.binding);
        let children = &binding.hierarchy.children[j];
        if !propagate {
            self.cache.saved.clear();
            for &c in children {
                let m = self.model(c);
                self.cache.saved.push(m);
            }
        }
        self.pose.bones[j] = local;
        self.cache.invalidate(&binding, j);
        if propagate {
            return;
        }
        for (i, &c) in children.iter().enumerate() {
            let kept = self.cache.saved[i];
            match self.local_for(c, kept).filter(transform_is_finite) {
                Some(t) => self.pose.bones[c] = t,
                None => self.stats.rejected_writes += 1,
            }
        }
    }

    fn model(&mut self, j: usize) -> Mat4 {
        self.cache.model(&self.binding, &self.pose.bones, j)
    }

    /// Control `c`'s value in component space.
    pub(crate) fn control_component(&mut self, c: usize) -> Value {
        let value = self.controls[c];
        match self.space_matrix(self.binding.controls[c].space) {
            Some(m) => apply(m, value),
            None => value,
        }
    }

    /// Stores `value` (in component space) into control `c`, in the control's own space;
    /// a value that is refused or can't be expressed there counts as a rejected write.
    pub(crate) fn store_control(&mut self, c: usize, value: Value) {
        let space = self.binding.controls[c].space;
        let local = match self.space_matrix(space) {
            None => Some(value),
            Some(m) => inverse(m).map(|inv| apply(inv, value)),
        };
        let spec = &self.binding.controls[c];
        match local.map(|v| admit(spec.kind, spec.limits.as_ref(), v)) {
            Some(Ok(v)) => self.controls[c] = v,
            _ => self.stats.rejected_writes += 1,
        }
    }

    /// The component matrix of `space` (`None`: the root, the identity).
    fn space_matrix(&mut self, space: SpaceRef) -> Option<Mat4> {
        match space {
            SpaceRef::Root => None,
            SpaceRef::World => Some(self.world_inv),
            SpaceRef::Bone(j) => Some(self.model(j)),
            SpaceRef::Control(c) => Some(value_matrix(&self.control_component(c))),
        }
    }
}

/// `w` of the way from `a` to `b`, exactly `b` at full weight.
fn blend(a: &Transform, b: &Transform, w: f32) -> Transform {
    if w >= 1.0 {
        *b
    } else {
        blend_transform(a, b, w)
    }
}

fn refused(reason: Reject, what: String, kind: ControlValue, value: &Value) -> RigError {
    match reason {
        Reject::Kind(found) => RigError::WrongKind {
            what,
            expected: kind,
            found,
        },
        Reject::NonFinite => RigError::NonFinite {
            what,
            value: format!("{value:?}"),
        },
        Reject::ZeroRotation => RigError::ZeroRotation { what },
    }
}
