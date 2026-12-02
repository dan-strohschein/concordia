//! M10 gate item 5 (perf, reported, never failed; S9): each gate scene's shadow GPU passes
//! (`vsm.*`, `shadow*`) and frame time at 1920 × 1080-class views (`tests/perf/scenes/m10-*.perf.ron`,
//! `concordia perf run`'s runner), against the outline's targets (spell arena: 3.0 ms median).
//! Budgets are M7's (7.0b measures, 7.0d fixes); CPU shadow preparation is in the frame time
//! until `render.stats` reports it.

use concordia_perf::{PerfReport, RunOptions, Verdict, machine::SystemProbe};

/// The gate's perf scenes.
const SCENES: [&str; 4] = [
    "m10-lantern-hall",
    "m10-spell-arena",
    "m10-glass-hall",
    "m10-rubble",
];

/// The outline's target for the spell arena's shadow passes (ms, GPU, median; reported only).
const ARENA_TARGET_MS: f64 = 3.0;

/// Whether pass `name` is shadow work.
fn is_shadow_pass(name: &str) -> bool {
    name.starts_with("vsm.") || name.starts_with("shadow")
}

/// The shadow passes' median GPU times (ms) by name, and their sum.
fn shadow_passes(report: &PerfReport) -> (Vec<(String, f64)>, f64) {
    let passes: Vec<(String, f64)> = report
        .passes
        .iter()
        .filter(|(name, _)| is_shadow_pass(name))
        .map(|(name, s)| (name.clone(), s.median_ms))
        .collect();
    let sum = passes.iter().map(|(_, ms)| ms).sum();
    (passes, sum)
}

/// Where this run stands: the reference machine or not, release or debug.
fn place(verdict: &Verdict) -> String {
    let mut place = match verdict {
        Verdict::NotReference { reason, .. } => format!("not the reference machine: {reason}"),
        _ => "the reference machine".to_owned(),
    };
    if cfg!(debug_assertions) {
        place.push_str("; a debug build");
    }
    place
}

/// Measures each gate scene and prints its shadow passes, the frame and the arena's target;
/// writes the reports to `target/perf/m10/`. Fails only when a run can't be made.
#[test]
fn m10_shadow_cost_is_reported() {
    let backend = concordia_rhi_select::choose_from_env(Default::default()).expect("a backend");
    if concordia_rhi_select::probe(backend).is_err() {
        assert!(!concordia_testkit::device_required(backend), "no GPU");
        return;
    }
    let root = concordia_tests::repo_root();
    let out = root.join("target/perf/m10");
    for scene in SCENES {
        let file = root.join(format!("tests/perf/scenes/{scene}.perf.ron"));
        let run = concordia_perf::run(&file, &RunOptions::default(), &SystemProbe)
            .unwrap_or_else(|e| panic!("{scene}: {e}"));
        let written = run.write(&out).unwrap();
        let (passes, sum) = shadow_passes(&run.report);
        println!(
            "m10 perf ({}) {scene}: frame median {:.2} ms, shadow passes {sum:.2} ms ({})",
            place(&run.verdict),
            run.report.frame.median_ms,
            written.display()
        );
        for (name, ms) in &passes {
            println!("m10 perf {scene} {name}: median {ms:.3} ms");
        }
        if scene == "m10-spell-arena" {
            let verdict = match sum <= ARENA_TARGET_MS {
                true => "meets",
                false => "misses (M7)",
            };
            println!("m10 perf {scene}: {verdict} the {ARENA_TARGET_MS:.1} ms target");
        }
    }
}

/// Only shadow passes count.
#[test]
fn shadow_passes_are_the_vsm_and_shadow_passes() {
    assert!(is_shadow_pass("vsm.allocate") && is_shadow_pass("shadow.cascade0"));
    assert!(!is_shadow_pass("forward") && !is_shadow_pass("gi.gather"));
}
