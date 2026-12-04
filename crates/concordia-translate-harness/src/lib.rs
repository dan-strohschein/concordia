//! The oracle harness for translated test suites (M5 5.7, ADR-0123): the Godot runner's
//! assertions and message format (`[Suite] label: message — expected X, got Y`), the
//! zero-assertion rule, the error-log rule (`allow_error`), results for parity checks, and
//! [`GodotRng`], Godot's `RandomNumberGenerator`.

mod rng;
mod suite;

pub use rng::GodotRng;
pub use suite::{HarnessError, LabelResult, RESULTS_ENV, Suite, oracle, run, write_result};
