//! Input errors the IK solvers report instead of panicking.

/// Why an IK solver refused its inputs.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error)]
pub enum IkError {
    /// A position, rotation or scalar input was NaN or infinite.
    #[error("{what} is not finite")]
    NonFinite {
        /// The input, e.g. "target" or "chain joint 3 position".
        what: &'static str,
        /// The chain joint, when the input belongs to one.
        joint: Option<usize>,
    },
    /// A rotation was not a unit quaternion.
    #[error("{what} rotation has length {length}, expected 1 (joint {joint:?})")]
    NotNormalized {
        /// The input, e.g. "root" or "chain joint".
        what: &'static str,
        /// The chain joint, when the input belongs to one.
        joint: Option<usize>,
        /// The quaternion's length.
        length: f32,
    },
    /// A chain needs at least two joints (one bone).
    #[error("a chain needs at least 2 joints, got {joints}")]
    ChainTooShort {
        /// Joints given.
        joints: usize,
    },
    /// A chain longer than the solvers' fixed scratch space.
    #[error("a chain has at most {max} joints, got {joints}")]
    ChainTooLong {
        /// Joints given.
        joints: usize,
        /// `MAX_CHAIN_JOINTS`.
        max: usize,
    },
    /// The limits slice is neither empty nor one per joint.
    #[error("expected 0 or {joints} joint limits, got {limits}")]
    LimitCount {
        /// Joints in the chain.
        joints: usize,
        /// Limits given.
        limits: usize,
    },
    /// A joint limit angle outside its range.
    #[error("joint {joint} {field} is {value} rad; expected a finite angle in {min}..={max}")]
    InvalidLimit {
        /// The joint whose limit is wrong.
        joint: usize,
        /// "max_bend" or "damping".
        field: &'static str,
        /// The value given.
        value: f32,
        /// Smallest accepted value.
        min: f32,
        /// Largest accepted value.
        max: f32,
    },
    /// The tolerance must be finite and positive.
    #[error("tolerance is {tolerance}; expected a finite distance > 0")]
    InvalidTolerance {
        /// The value given.
        tolerance: f32,
    },
    /// `max_stretch` must be finite and at least 1 (1 means no stretch).
    #[error("max_stretch is {max_stretch}; expected a finite factor >= 1")]
    InvalidMaxStretch {
        /// The value given.
        max_stretch: f32,
    },
}
