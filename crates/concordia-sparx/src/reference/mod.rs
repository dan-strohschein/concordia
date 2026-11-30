//! The CPU reference: a test oracle for the GPU simulation, never a runtime path (ADR-0240).
//!
//! `random` is the particle RNG every module draws from; `modules` holds one Rust mirror per
//! built-in module, in `f32`, run through the module's descriptor.

pub mod modules;
pub mod random;
