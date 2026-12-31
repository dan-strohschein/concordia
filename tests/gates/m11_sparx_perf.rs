//! M11 gate item 8 (V10): scale, reported and never failed. The plan's numbers (1920 × 1080, on
//! the reference machine) are targets in the report, not assertions; budgets are written from
//! measurement on both reference machines (M7 7.0b), so there are no `m11-*` budget files yet.
//! Off the reference machine the report says `NotReference`.
//!
//! - `m11-million-motes` and `m11-brazier-hall` (`tests/perf/scenes/`) through `concordia perf
//!   run`'s runner, playing the scene (`play`): the frame and every `sparx.*` pass;
//! - the million motes' update through `SparxSim` directly (wall clock per step, an upper bound),
//!   and its spawn-and-kill churn.

use std::collections::BTreeMap;
use std::time::Instant;

use concordia_perf::{PerfReport, RunOptions, Verdict, machine::SystemProbe};
use concordia_render::sparx::FrameInput;
use concordia_tests::sparx::{self, SparxRig};

/// The plan's targets (ms, GPU, on the reference machine), reported beside the measurements.
const TARGETS: [(&str, &str, f64); 4] = [
    ("m11-million-motes", "update of 1M particles", 1.5),
    (
        "m11-million-motes",
        "churn of 200k particles a second (added)",
        0.2,
    ),
    ("m11-brazier-hall", "simulate plus draw (GPU)", 1.5),
    ("m11-brazier-hall", "simulate plus draw (CPU)", 0.3),
];

/// The replayed draw time over the in-place one that M7 7.0b2's replay must stay within. Measured
/// on the RTX 3090 (three runs, debug): 1.012–1.024 for the million motes, 1.092–1.117 for the
/// brazier hall (the replay's own render pass start, depth load and clears); about twice the
/// worst deviation above, and 10 % below.
const REPLAY_RATIO: std::ops::RangeInclusive<f64> = 0.90..=1.25;

/// The perf scenes measured.
const SCENES: [&str; 2] = ["m11-million-motes", "m11-brazier-hall"];

/// Sparx's timed passes in `report` (median ms), by name.
fn sparx_passes(report: &PerfReport) -> Vec<(String, f64)> {
    report
        .passes
        .iter()
        .filter(|(name, _)| name.starts_with("sparx."))
        .map(|(name, s)| (name.clone(), s.median_ms))
        .collect()
}

/// What `scene`'s run leaves unmet: no Sparx pass timed (the scene didn't play), no budget file
/// (M7 7.0b), and
/// every budget broken.
fn unmet(scene: &str, report: &PerfReport, verdict: &Verdict, budgeted: bool) -> Vec<String> {
    let mut out = Vec::new();
    if sparx_passes(report).is_empty() {
        out.push(format!(
            "{scene}: no sparx.* pass timed (the scene must play: `play: Some((warmup_ticks: …))`)"
        ));
    }
    if !budgeted {
        out.push(format!(
            "{scene}: no budget file ({scene}.budget.ron; written from measurement on both \
             reference machines, M7 7.0b)"
        ));
    }
    let violations = match verdict {
        Verdict::Fail(v) | Verdict::NotReference { violations: v, .. } => v.as_slice(),
        Verdict::Pass | Verdict::NoBudget => &[][..],
    };
    out.extend(violations.iter().map(|v| format!("{scene}: {v}")));
    out
}

/// Where this run stands: the reference machine or not, release or debug.
fn place(verdict: &Verdict) -> String {
    let mut place = match verdict {
        Verdict::NotReference { reason, .. } => format!("NotReference: {reason}"),
        _ => "the reference machine".to_owned(),
    };
    if cfg!(debug_assertions) {
        place.push_str("; a debug build");
    }
    place
}

fn targets() {
    for (scene, what, ms) in TARGETS {
        println!("m11 perf target: {scene}: {what} ≤ {ms} ms (reported, never asserted; V10)");
    }
}

/// Runs both perf scenes, prints the frame, every Sparx pass and what is unmet, and writes the
/// reports to `target/perf/m11/`. Fails only when a run can't be made.
#[test]
fn m11_perf_scenes_are_reported() {
    let backend = concordia_rhi_select::choose_from_env(Default::default()).expect("a backend");
    if concordia_rhi_select::probe(backend).is_err() {
        assert!(!concordia_testkit::device_required(backend), "no GPU");
        return;
    }
    sparx::restore(&sparx::project()).expect("the sample restores");
    let root = concordia_tests::repo_root();
    let out = root.join("target/perf/m11");
    targets();
    let mut all = Vec::new();
    for scene in SCENES {
        let file = root.join(format!("tests/perf/scenes/{scene}.perf.ron"));
        let run = concordia_perf::run(&file, &RunOptions::default(), &SystemProbe)
            .unwrap_or_else(|e| panic!("{scene}: {e}"));
        let written = run.write(&out).unwrap();
        println!(
            "m11 perf ({}) {scene}: frame median {:.2} ms ({})",
            place(&run.verdict),
            run.report.frame.median_ms,
            written.display()
        );
        for (name, ms) in sparx_passes(&run.report) {
            println!("m11 perf {scene} {name}: median {ms:.3} ms");
        }
        let budget = root.join(format!("tests/perf/budgets/{scene}.budget.ron"));
        all.extend(unmet(scene, &run.report, &run.verdict, budget.is_file()));
    }
    println!("m11 perf: {} items unmet", all.len());
    for line in &all {
        println!("m11 perf unmet: {line}");
    }
}

/// M7 7.0b2: the replay pass's time (`sparx.draw_replay`, forced on with `draw_replay`) against
/// the draws timed in place (`sparx.draw`) in the same frames, for both scenes. Where the device
/// can't time draws in place there is nothing to compare, and the run says so.
#[test]
fn m11_perf_replayed_draw_agrees_with_the_native_spans() {
    let backend = concordia_rhi_select::choose_from_env(Default::default()).expect("a backend");
    if concordia_rhi_select::probe(backend).is_err() {
        assert!(!concordia_testkit::device_required(backend), "no GPU");
        return;
    }
    sparx::restore(&sparx::project()).expect("the sample restores");
    let root = concordia_tests::repo_root();
    let options = RunOptions {
        draw_replay: true,
        ..RunOptions::default()
    };
    for scene in SCENES {
        let file = root.join(format!("tests/perf/scenes/{scene}.perf.ron"));
        let run = concordia_perf::run(&file, &options, &SystemProbe)
            .unwrap_or_else(|e| panic!("{scene}: {e}"));
        let median = |name: &str| run.report.passes.get(name).map(|s| s.median_ms);
        let replayed = median("sparx.draw_replay")
            .unwrap_or_else(|| panic!("{scene}: no sparx.draw_replay pass timed"));
        let Some(native) = median("sparx.draw") else {
            println!(
                "m11 replay {scene}: {replayed:.3} ms replayed; draws not timed in place here"
            );
            continue;
        };
        let ratio = replayed / native;
        println!(
            "m11 replay {scene} ({}): replayed {replayed:.3} ms, in place {native:.3} ms, ratio {ratio:.3}",
            place(&run.verdict)
        );
        assert!(
            REPLAY_RATIO.contains(&ratio),
            "{scene}: the replayed draw time is {ratio:.3}× the in-place one, outside {REPLAY_RATIO:?}"
        );
    }
}

/// The million motes' update through `SparxSim` alone: wall clock per step over 4-step frames
/// (submit and wait included, so an upper bound), once full and while churning. Reported only.
#[test]
fn m11_perf_million_motes_update_is_reported() {
    let Some(mut rig) = SparxRig::new() else {
        return;
    };
    let effect = sparx::effect("million_motes");
    let def = rig.define("million_motes", &effect, "motes");
    let params = BTreeMap::new();
    let frame = |rig: &mut SparxRig, first: u64| {
        let steps = sparx::steps(first, 4, 1.0 / 60.0);
        let started = Instant::now();
        rig.run(&FrameInput {
            steps: &steps,
            instances: &[sparx::instance(1, def, "motes", 1, &params)],
            view_proj: None,
            interfaces: None,
        });
        started.elapsed().as_secs_f64() * 1000.0 / 4.0
    };
    frame(&mut rig, 1);
    let full: Vec<f64> = (0..10).map(|i| frame(&mut rig, 5 + i * 4)).collect();
    let alive = rig.read(def).map_or(0, |s| s.counters[0]);
    let mut first = 45;
    while first < 60 * 8 {
        frame(&mut rig, first);
        first += 4;
    }
    let churn: Vec<f64> = (0..10).map(|i| frame(&mut rig, first + i * 4)).collect();
    let median = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    let debug = match cfg!(debug_assertions) {
        true => " (a debug build)",
        false => "",
    };
    println!(
        "m11 perf million motes{debug}: {alive} alive; {:.3} ms a step full, {:.3} ms a step \
         churning (wall clock, upper bounds; target 1.5 ms and +0.2 ms GPU on the reference)",
        median(full),
        median(churn)
    );
}

mod report {
    use super::*;
    use concordia_perf::report::Status;
    use concordia_perf::{HostInfo, Stat, Summary, Violation};

    fn summary(ms: f64) -> Summary {
        Summary::of(&[ms]).unwrap()
    }

    fn report(passes: &[(&str, f64)]) -> PerfReport {
        PerfReport {
            scene: "m11-million-motes".into(),
            host: HostInfo {
                device_name: "a GPU".into(),
                gpu_cores: None,
                memory_gb: None,
                os: "an OS".into(),
                os_version: "1".into(),
                families: Vec::new(),
            },
            frames: 1,
            frame: summary(10.0),
            passes: passes
                .iter()
                .map(|(n, ms)| ((*n).to_owned(), summary(*ms)))
                .collect(),
            transfer: Default::default(),
            cpu: Default::default(),
            interval: None,
            limited_by: None,
            runs: 1,
            spread: 0.0,
            status: Status::no_budget,
            notes: Vec::new(),
        }
    }

    /// Missing Sparx passes and a missing budget file are listed, and every broken budget, also
    /// off the reference machine; nothing is asserted against the targets.
    #[test]
    fn m11_perf_report_lists_what_is_unmet() {
        let none = report(&[("forward", 3.0)]);
        let lines = unmet("m11-million-motes", &none, &Verdict::NoBudget, false);
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines[0].contains("warmup_ticks"), "{lines:?}");
        assert!(lines[1].contains("M7 7.0b"), "{lines:?}");
        let timed = report(&[("sparx.simulate", 0.4), ("forward", 3.0)]);
        assert!(unmet("m11-million-motes", &timed, &Verdict::Pass, true).is_empty());
        assert_eq!(
            sparx_passes(&timed),
            vec![("sparx.simulate".to_owned(), 0.4)]
        );
        let elsewhere = Verdict::NotReference {
            reason: "another GPU".into(),
            violations: vec![Violation {
                pass: "sparx.simulate".into(),
                stat: Stat::Median,
                measured_ms: Some(3.0),
                budget_ms: 2.0,
            }],
        };
        let lines = unmet("m11-million-motes", &timed, &elsewhere, true);
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(place(&elsewhere).starts_with("NotReference"));
    }
}
