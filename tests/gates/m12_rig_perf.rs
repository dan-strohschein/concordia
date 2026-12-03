//! M12 gate item 8 (R9): rig evaluation scale, judged with `known_gap::judge` in release in a
//! solo window; a miss is a known gap with its margin (the fix goes to M7 7.0i), and off the
//! reference machine the verdict is `NotReference`. No `tests/perf/budgets/m12-*` files: the
//! budget format is GPU-only.
//!
//! The plan's provisional bars (12.0b fixes them from measurement):
//! - the mannequin rig: ≥ 2,000 instances per ms on all cores, ≥ 300 per ms on one thread;
//! - a 12-joint FABRIK solve at 10 iterations: ≤ 2 µs;
//! - the crowd scene's rig work: ≤ 1.0 ms CPU per tick.
//!
//! Written at 12.0a as a shell: it asserts what the item still lacks (the rig module's evaluate,
//! the benches' baseline, the crowd's rigs and the known-gaps file), so it fails naming them.

use concordia_tests::rig_gate::{RigGate, missing_files, missing_repo_files, require};

/// Item 8: every bar measured and judged (pass, known gap or `NotReference`).
#[test]
fn m12_rig_perf_scale_is_judged() {
    let gate = RigGate::open();
    let mut files = missing_repo_files(&[
        "crates/concordia-rig/benches/BASELINE.md",
        "tests/perf/m12_rig_gaps.ron",
    ]);
    files.extend(missing_files(&["assets/anim/rigs/mannequin.rig.ron"]));
    require(
        "8 (scale; 12.0b measures, 12.6b runs the crowd)",
        &gate.missing_methods(&["rig.evaluate"]),
        &files,
    );
}
