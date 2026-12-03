//! What one evaluation did (12.2): units run, IK iterations and each solver unit's report.

use concordia_core::math::Vec3;

/// What a reaching solver aimed for (12.13a, the rig debug view), in component space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SolverGoal {
    /// The chain's first bone.
    pub root: u32,
    /// The chain's last bone (an aim's only bone is both).
    pub tip: u32,
    /// Where the tip was sent (or aimed).
    pub target: Vec3,
    /// The point the middle joint bends toward, if any.
    pub pole: Option<Vec3>,
}

/// What a solver unit reports about one run (12.4b): never NaN, always recorded.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SolverReport {
    /// Iterations it ran (0 for closed-form units).
    pub iterations: u32,
    /// What it left unreached: metres from the IK tip to its target, radians from an aim or
    /// look-at axis to its target, 0 for limits, distribution and constraints.
    pub reach_error: f32,
    /// Whether it reached its tolerance.
    pub converged: bool,
    /// Whether a fallback ran or the solver refused its inputs (nothing was then written).
    pub degenerate: bool,
    /// Whether a limit clamped the result (a cone, a swing or a twist).
    pub clamped: bool,
    /// What it reached for (IK, aim and look-at units; none for the others).
    pub goal: Option<SolverGoal>,
}

/// One solver unit's result in an evaluation (filled by the 12.4b units).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SolverStats {
    /// The unit's index (`RigProgram::unit_name`).
    pub unit: u32,
    /// Iterations it ran (0 for closed-form units).
    pub iterations: u32,
    /// What it left unreached ([`SolverReport::reach_error`]).
    pub reach_error: f32,
    /// Whether it reached its tolerance.
    pub converged: bool,
    /// Whether a fallback ran or the solver refused its inputs.
    pub degenerate: bool,
    /// Whether a limit clamped the result.
    pub clamped: bool,
    /// What it reached for ([`SolverReport::goal`]).
    pub goal: Option<SolverGoal>,
}

/// What one `RigProgram::evaluate` call did; storage is reused, so reading it allocates nothing.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RigStats {
    /// Units run (each pure unit counts once).
    pub units_run: u32,
    /// IK iterations, summed over solvers.
    pub ik_iterations: u32,
    /// Each solver unit's result, in the order they ran.
    pub solvers: Vec<SolverStats>,
    /// Writes refused because the value wasn't finite or its space couldn't be inverted.
    pub rejected_writes: u32,
}

impl RigStats {
    /// The report of the unit with index `unit` (`RigProgram::unit_name`), if it ran.
    pub fn solver(&self, unit: u32) -> Option<&SolverStats> {
        self.solvers.iter().find(|s| s.unit == unit)
    }

    /// Clears the counts, keeping the solver list's storage.
    pub(crate) fn clear(&mut self) {
        self.units_run = 0;
        self.ik_iterations = 0;
        self.solvers.clear();
        self.rejected_writes = 0;
    }

    /// Records unit `unit`'s report if there is room (there always is for a compiled program);
    /// a non-finite reach error is recorded as `f32::MAX`.
    pub(crate) fn record(&mut self, unit: u32, report: SolverReport) {
        self.ik_iterations = self.ik_iterations.saturating_add(report.iterations);
        let reach_error = if report.reach_error.is_finite() {
            report.reach_error
        } else {
            f32::MAX
        };
        if self.solvers.len() < self.solvers.capacity() {
            self.solvers.push(SolverStats {
                unit,
                iterations: report.iterations,
                reach_error,
                converged: report.converged,
                degenerate: report.degenerate,
                clamped: report.clamped,
                goal: report.goal,
            });
        }
    }
}
