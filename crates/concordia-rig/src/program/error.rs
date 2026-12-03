//! Errors from compiling a rig and from the evaluator's boundary (12.2).

use crate::format::ControlValue;
use crate::validate::RigDiagnostic;

/// Why a rig didn't compile, or why a value was refused at the evaluator's boundary.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum RigError {
    /// The rig doesn't validate against the skeleton and units: every problem found.
    #[error("the rig has {} problem(s); the first: {}", .0.len(), first(.0))]
    Invalid(Vec<RigDiagnostic>),
    /// A unit type that has no evaluator in this build.
    #[error("unit {unit:?} is a {kind}, which has no evaluator yet: {fix}")]
    NoEvaluator {
        /// The unit's name in the rig.
        unit: String,
        /// Its type.
        kind: String,
        /// What to do instead.
        fix: String,
    },
    /// A unit whose bones or settings can't work on this skeleton (a chain that isn't parent to
    /// child, a chain too long for the solvers, parallel aim and up axes).
    #[error("unit {unit:?} can't run on this skeleton: {why}")]
    BadUnit {
        /// The unit's name in the rig.
        unit: String,
        /// What is wrong, and how to fix it.
        why: String,
    },
    /// A name the validated rig should have resolved (an internal mismatch).
    #[error("{what} {name:?} did not resolve after validation")]
    Unresolved {
        /// What kind of name.
        what: &'static str,
        /// The name.
        name: String,
    },
    /// A value with NaN or an infinity.
    #[error("{what} must be finite, got {value}")]
    NonFinite {
        /// What was being set.
        what: String,
        /// The value refused.
        value: String,
    },
    /// A value of the wrong kind.
    #[error("{what} holds {expected:?}, not {found:?}")]
    WrongKind {
        /// What was being set.
        what: String,
        /// The kind it holds.
        expected: ControlValue,
        /// The kind given.
        found: ControlValue,
    },
    /// A rotation of zero length.
    #[error("{what} needs a rotation of non-zero length")]
    ZeroRotation {
        /// What was being set.
        what: String,
    },
    /// A pose with the wrong number of bones.
    #[error("the skeleton has {expected} bones, but the pose has {got}")]
    PoseSize {
        /// The skeleton's bone count.
        expected: usize,
        /// The pose's.
        got: usize,
    },
    /// A world transform that can't be inverted.
    #[error("the world transform must be finite and invertible (non-zero scale)")]
    SingularWorld,
    /// A slot index from another program.
    #[error("{what} slot {index} is not in this program (it has {len})")]
    BadSlot {
        /// Control or parameter.
        what: &'static str,
        /// The index given.
        index: u32,
        /// How many there are.
        len: usize,
    },
    /// A control name the rig doesn't have.
    #[error("the rig has no control {name:?}")]
    UnknownControl {
        /// The name given.
        name: String,
    },
    /// Controls made by another program.
    #[error(
        "these controls belong to another rig program; make them with RigProgram::controls or backward"
    )]
    ForeignControls,
    /// A frame made by another program.
    #[error("this frame belongs to another rig program; make one with RigProgram::frame")]
    ForeignFrame,
}

fn first(problems: &[RigDiagnostic]) -> String {
    problems.first().map_or_else(String::new, |d| {
        format!("{:?} at {:?}: {}", d.kind, d.path, d.message)
    })
}
