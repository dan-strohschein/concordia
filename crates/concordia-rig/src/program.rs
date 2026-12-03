//! The rig compiler (bind, resolve, schedule, slots) and the evaluator (12.2, ADR-0260).
//!
//! `compile` validates a rig against a skeleton, resolves every name to a slot and orders each
//! event once; `RigProgram::evaluate` then runs an event over a `RigFrame` with no allocation
//! and no map lookups. Spatial values on unit wires are in component space (the skeleton's
//! model space); controls store theirs in their own space.

use std::sync::Arc;

use concordia_anim::{Pose, Skeleton};

use crate::format::{Rig, Unit, Value};
use crate::unit::UnitCatalog;
use crate::validate::{BoneSet, validate_with};

pub(crate) mod binding;
mod build;
mod controls;
mod error;
mod frame;
mod pose_cache;
mod schedule;
mod stats;
pub(crate) mod values;

pub use controls::Controls;
pub use error::RigError;
pub use frame::{ControlSlot, Operand, ParamSlot, Register, RigFrame};
pub use stats::{RigStats, SolverGoal, SolverReport, SolverStats};

pub(crate) use binding::Binding;
pub(crate) use frame::Source;

use build::{Built, CompiledUnit};

/// Which of a rig's event lists to run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RigEvent {
    /// Once when the rig binds: its control values become the initial values (12.5).
    Setup,
    /// Every evaluation: controls → bones.
    Forward,
    /// Bones → controls (12.5).
    Backward,
}

impl RigEvent {
    /// Every event, in a fixed order.
    pub const ALL: [RigEvent; 3] = [Self::Setup, Self::Forward, Self::Backward];

    fn index(self) -> usize {
        self as usize
    }
}

/// A rig bound to one skeleton: slots resolved, each event's instructions ordered.
pub struct RigProgram {
    binding: Arc<Binding>,
    units: Vec<CompiledUnit>,
    operands: Vec<Operand>,
    outputs: Vec<Register>,
    registers: Vec<Value>,
    events: [Vec<usize>; 3],
    binds_offsets: bool,
}

impl std::fmt::Debug for RigProgram {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RigProgram")
            .field(
                "units",
                &self.units.iter().map(|u| &u.name).collect::<Vec<_>>(),
            )
            .field("events", &self.events)
            .finish_non_exhaustive()
    }
}

/// Binds `rig` to `skeleton`: validates it (bones included), resolves names to slots, builds
/// every unit (custom ones through `units`) and orders each event.
pub fn compile(
    rig: &Rig,
    skeleton: &Skeleton,
    units: &dyn UnitCatalog,
) -> Result<RigProgram, RigError> {
    let bones = BoneSet::new(skeleton.joints().iter().map(|j| j.name.as_str()));
    let problems = validate_with(rig, Some(&bones), units);
    if !problems.is_empty() {
        return Err(RigError::Invalid(problems));
    }
    let binding = Arc::new(Binding::new(rig, skeleton)?);
    let Built {
        units: compiled,
        operands,
        outputs,
        registers,
        events,
    } = build::build(rig, &binding, units)?;
    let mut program = RigProgram {
        binding,
        units: compiled,
        operands,
        outputs,
        registers,
        events,
        binds_offsets: rig.units.values().any(Unit::maintains_offset),
    };
    program.run_setup();
    Ok(program)
}

impl RigProgram {
    /// Runs the setup event over the rest pose and keeps the control values it leaves as every
    /// frame's initial values (12.5). Without a setup event, the file's values stay.
    fn run_setup(&mut self) {
        if self.events[RigEvent::Setup.index()].is_empty() {
            return;
        }
        let mut frame = RigFrame::new(
            Arc::clone(&self.binding),
            self.registers.clone(),
            self.units.len(),
        );
        // The frame is this program's own, so the evaluation can't fail.
        let _ = self.evaluate(RigEvent::Setup, &mut frame);
        let values = frame.control_values().to_vec();
        drop(frame);
        let binding = Arc::make_mut(&mut self.binding);
        for (spec, value) in binding.controls.iter_mut().zip(values) {
            spec.initial = value;
        }
    }

    /// A new frame for this program: the rest pose, initial controls, default parameters.
    ///
    /// Constraints that maintain their offset capture it here, at bind: a forward pass runs
    /// over a copy of the new frame, and only the offsets it captured are kept.
    pub fn frame(&self) -> RigFrame {
        let fresh = || {
            RigFrame::new(
                Arc::clone(&self.binding),
                self.registers.clone(),
                self.units.len(),
            )
        };
        if !self.binds_offsets {
            return fresh();
        }
        let mut bound = fresh();
        // The frame is this program's own, so the pass can't fail.
        let _ = self.evaluate(RigEvent::Forward, &mut bound);
        fresh().with_offsets_of(bound)
    }

    /// Runs `event` over `frame`: each instruction once, in order. Allocates nothing.
    pub fn evaluate(&self, event: RigEvent, frame: &mut RigFrame) -> Result<(), RigError> {
        if !frame.belongs_to(&self.binding) {
            return Err(RigError::ForeignFrame);
        }
        frame.begin();
        for &u in &self.events[event.index()] {
            let unit = &self.units[u];
            frame.enter(u as u32);
            unit.imp.evaluate(
                &self.operands[unit.inputs.clone()],
                &self.outputs[unit.outputs.clone()],
                frame,
            );
        }
        Ok(())
    }

    /// The controls' values after setup (their initial values), each in its own space.
    pub fn controls(&self) -> Controls {
        let values = self.binding.controls.iter().map(|c| c.initial).collect();
        Controls::new(Arc::clone(&self.binding), values)
    }

    /// The control values the backward event computes from `pose` (local transforms, one per
    /// bone), starting from the setup values, with the world at the origin.
    pub fn backward(&self, pose: &Pose) -> Result<Controls, RigError> {
        let mut frame = self.frame();
        frame.set_pose(pose)?;
        self.evaluate(RigEvent::Backward, &mut frame)?;
        let values = frame.control_values().to_vec();
        Ok(Controls::new(Arc::clone(&self.binding), values))
    }

    /// The pose the forward event solves from the rest pose with `controls`, with the world at
    /// the origin.
    pub fn forward(&self, controls: &Controls) -> Result<Pose, RigError> {
        if !controls.belongs_to(&self.binding) {
            return Err(RigError::ForeignControls);
        }
        let mut frame = self.frame();
        frame.set_control_values(controls.values());
        self.evaluate(RigEvent::Forward, &mut frame)?;
        Ok(frame.pose().clone())
    }

    /// The units `event` runs, in order (pure units where they are first needed).
    pub fn order(&self, event: RigEvent) -> impl Iterator<Item = &str> {
        self.events[event.index()]
            .iter()
            .map(|&u| self.units[u].name.as_str())
    }

    /// The slot of control `name`.
    pub fn control(&self, name: &str) -> Option<ControlSlot> {
        self.binding.control(name).map(|c| ControlSlot(c as u32))
    }

    /// The slot of parameter `name`.
    pub fn param(&self, name: &str) -> Option<ParamSlot> {
        self.binding.param(name).map(|p| ParamSlot(p as u32))
    }

    /// The name of unit `index` (as `SolverStats::unit` gives it).
    pub fn unit_name(&self, index: u32) -> Option<&str> {
        self.units.get(index as usize).map(|u| u.name.as_str())
    }

    /// What the program bound (controls, parameters, the skeleton).
    pub(crate) fn binding(&self) -> &Binding {
        &self.binding
    }

    /// The skeleton the program is bound to.
    pub fn skeleton(&self) -> &Skeleton {
        &self.binding.skeleton
    }
}
