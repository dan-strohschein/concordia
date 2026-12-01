//! The CPU reference: a test oracle for the GPU simulation, never a runtime path (ADR-0240).
//!
//! `random` is the particle RNG every module draws from; `modules` holds one Rust mirror per
//! built-in module, in `f32`, run through the module's descriptor; `simulate` runs whole effects
//! with them, with the GPU passes' spawn, update and compaction rules (11.6).

pub mod modules;
pub mod random;
pub mod simulate;

pub use simulate::{
    Counters, EmitterParticles, Particle, ParticleSet, ReferenceRun, ReferenceSim, simulate,
};
