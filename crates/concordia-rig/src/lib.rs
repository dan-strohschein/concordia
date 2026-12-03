//! Procedural rigs without a GPU (M12, ADR-0016): the `.rig.ron` format, rig units, IK solvers, the compiler and evaluator, baking and the pose library.

pub mod bake;
pub mod engine;
pub mod format;
pub mod import;
pub mod patch;
pub mod pose_library;
pub mod program;
pub mod solve;
pub mod unit;
pub mod validate;
pub mod world;

pub use format::{Rig, read_rig, read_rig_shape, write_rig};
pub use import::{RigImporter, SKELETON_SUB, rig_skeleton};
pub use validate::{
    BoneSet, RigDiagnostic, RigDiagnosticKind, read_rig_with, validate, validate_with, warnings,
};
