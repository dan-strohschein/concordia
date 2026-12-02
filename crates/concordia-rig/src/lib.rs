//! Procedural rigs without a GPU (M12, ADR-0016): the `.rig.ron` format, rig units, IK solvers, the compiler and evaluator, baking and the pose library.

pub mod bake;
pub mod engine;
pub mod format;
pub mod pose_library;
pub mod program;
pub mod solve;
pub mod unit;
pub mod validate;
