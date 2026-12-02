//! What one evaluation did (12.2): units run, IK iterations and each solver's reach error.

/// One solver's result in an evaluation (filled by the IK units, 12.4b).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SolverStats {
    /// The unit's index (`RigProgram::unit_name`).
    pub unit: u32,
    /// Iterations it ran.
    pub iterations: u32,
    /// The tip's distance from its target afterwards, in metres.
    pub reach_error: f32,
    /// Whether it reached its tolerance.
    pub converged: bool,
}

/// What one `RigProgram::evaluate` call did; storage is reused, so reading it allocates nothing.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RigStats {
    /// Units run (each pure unit counts once).
    pub units_run: u32,
    /// IK iterations, summed over solvers.
    pub ik_iterations: u32,
    /// Each solver's result, in the order they ran.
    pub solvers: Vec<SolverStats>,
    /// Writes refused because the value wasn't finite or its space couldn't be inverted.
    pub rejected_writes: u32,
}

impl RigStats {
    /// Clears the counts, keeping the solver list's storage.
    pub(crate) fn clear(&mut self) {
        self.units_run = 0;
        self.ik_iterations = 0;
        self.solvers.clear();
        self.rejected_writes = 0;
    }

    /// Records a solver's result if there is room (there always is for a compiled program).
    pub(crate) fn record(&mut self, solver: SolverStats) {
        self.ik_iterations = self.ik_iterations.saturating_add(solver.iterations);
        if self.solvers.len() < self.solvers.capacity() {
            self.solvers.push(solver);
        }
    }
}
