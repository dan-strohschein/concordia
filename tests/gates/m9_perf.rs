//! M9 gate item 5 (P4): GI's cost on the atrium at each tier, reported, never failed. The high
//! tier's Photon passes are held against the plan's 4.0 ms target and every tier against its
//! budget file (`tests/perf/budgets/m9-atrium-<tier>.budget.ron`, written with M7 7.0b's
//! measurement); the report lists every budget not met (M9 9.10; the misses are M7 7.0d's).

use concordia_perf::{PerfReport, RunOptions, Verdict, machine::SystemProbe};

/// The tiers measured, cheapest first (`epic` runs as `high` until hit shading exists).
const TIERS: [&str; 4] = ["low", "medium", "high", "epic"];

/// The plan's target for the high tier's Photon passes (ms, GPU, median).
const PHOTON_TARGET_MS: f64 = 4.0;

/// Tiers whose Photon passes are held to [`PHOTON_TARGET_MS`].
const TARGET_TIERS: [&str; 2] = ["high", "epic"];

/// The GI passes' median GPU times (ms, `gi.*`), by name, and their sum.
fn gi_passes(report: &PerfReport) -> (Vec<(String, f64)>, f64) {
    let passes: Vec<(String, f64)> = report
        .passes
        .iter()
        .filter(|(name, _)| name.starts_with("gi."))
        .map(|(name, s)| (name.clone(), s.median_ms))
        .collect();
    let sum = passes.iter().map(|(_, ms)| ms).sum();
    (passes, sum)
}

/// Every budget `tier`'s run doesn't meet: the 4.0 ms target (high tiers), a missing budget file
/// (`budgeted`: the scene has one), and each budget broken (also off the reference machine, where
/// nothing passes and a missing file isn't the verdict).
fn unmet(tier: &str, report: &PerfReport, verdict: &Verdict, budgeted: bool) -> Vec<String> {
    let mut out = Vec::new();
    if !budgeted {
        out.push(format!(
            "{tier}: no budget file ({}.budget.ron; M7 7.0b)",
            report.scene
        ));
    }
    let (_, photon_ms) = gi_passes(report);
    if TARGET_TIERS.contains(&tier) && (photon_ms.is_nan() || photon_ms > PHOTON_TARGET_MS) {
        out.push(format!(
            "{tier}: Photon passes {photon_ms:.2} ms > target {PHOTON_TARGET_MS:.1} ms"
        ));
    }
    let violations = match verdict {
        Verdict::Pass => &[][..],
        Verdict::Fail(v) | Verdict::NotReference { violations: v, .. } => v.as_slice(),
        Verdict::NoBudget => &[][..],
    };
    out.extend(violations.iter().map(|v| format!("{tier}: {v}")));
    out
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

/// Measures the atrium at every tier (`concordia perf run`'s runner on
/// `tests/perf/scenes/m9-atrium-<tier>.perf.ron`), prints each GI pass and the budgets not met,
/// and writes the reports to `target/perf/m9/`. Fails only when a run can't be made.
#[test]
fn m9_gi_tiers_against_target_and_budgets() {
    let backend = concordia_rhi_select::choose_from_env(Default::default()).expect("a backend");
    if concordia_rhi_select::probe(backend).is_err() {
        assert!(!concordia_testkit::device_required(backend), "no GPU");
        return;
    }
    let root = concordia_tests::repo_root();
    let out = root.join("target/perf/m9");
    let mut all = Vec::new();
    for tier in TIERS {
        let scene = root.join(format!("tests/perf/scenes/m9-atrium-{tier}.perf.ron"));
        let run = concordia_perf::run(&scene, &RunOptions::default(), &SystemProbe)
            .unwrap_or_else(|e| panic!("{tier}: {e}"));
        let written = run.write(&out).unwrap();
        let (passes, sum) = gi_passes(&run.report);
        assert!(!passes.is_empty(), "{tier}: GI's passes are timed");
        println!(
            "m9 perf ({}) {tier}: frame median {:.2} ms, GI passes {sum:.2} ms ({})",
            place(&run.verdict),
            run.report.frame.median_ms,
            written.display()
        );
        for (name, ms) in &passes {
            println!("m9 perf {tier} {name}: median {ms:.3} ms");
        }
        let budget = root.join(format!("tests/perf/budgets/m9-atrium-{tier}.budget.ron"));
        all.extend(unmet(tier, &run.report, &run.verdict, budget.is_file()));
    }
    println!("m9 perf: {} budgets not met", all.len());
    for line in &all {
        println!("m9 perf unmet: {line}");
    }
}

mod report {
    use super::*;
    use concordia_perf::report::Status;
    use concordia_perf::{HostInfo, Stat, Summary, Violation};

    fn summary(ms: f64) -> Summary {
        Summary::of(&[ms]).unwrap()
    }

    fn report(gi: &[(&str, f64)]) -> PerfReport {
        PerfReport {
            scene: "m9-atrium-high".into(),
            host: HostInfo {
                device_name: "a GPU".into(),
                gpu_cores: None,
                memory_gb: None,
                os: "an OS".into(),
                os_version: "1".into(),
                families: Vec::new(),
            },
            frames: 1,
            frame: summary(20.0),
            passes: gi
                .iter()
                .map(|(n, ms)| ((*n).to_owned(), summary(*ms)))
                .chain([("forward".to_owned(), summary(9.0))])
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

    fn violation(pass: &str) -> Violation {
        Violation {
            pass: pass.into(),
            stat: Stat::Median,
            measured_ms: Some(3.0),
            budget_ms: 2.0,
        }
    }

    /// The high tiers' Photon passes are held to 4.0 ms (only `gi.*` passes count); a missing
    /// budget file and every broken budget are listed, also off the reference machine.
    #[test]
    fn report_lists_every_unmet_budget() {
        let over = report(&[("gi.gather", 3.0), ("gi.reflect", 2.0)]);
        let under = report(&[("gi.gather", 1.0), ("gi.reflect", 2.0)]);
        let target = |l: &[String]| l.iter().any(|s| s.contains("target 4.0"));
        assert!(target(&unmet("high", &over, &Verdict::Pass, true)));
        assert!(target(&unmet("epic", &over, &Verdict::Pass, true)));
        assert!(!target(&unmet("high", &under, &Verdict::Pass, true)));
        assert!(unmet("medium", &over, &Verdict::Pass, true).is_empty());
        let none = unmet("low", &under, &Verdict::NoBudget, false);
        assert!(none[0].contains("no budget file"), "{none:?}");
        let elsewhere_none = Verdict::NotReference {
            reason: "another GPU".into(),
            violations: Vec::new(),
        };
        let none = unmet("low", &under, &elsewhere_none, false);
        assert!(none[0].contains("no budget file"), "{none:?}");
        let fail = Verdict::Fail(vec![violation("gi.gather"), violation("frame")]);
        assert_eq!(unmet("low", &under, &fail, true).len(), 2);
        let elsewhere = Verdict::NotReference {
            reason: "another GPU".into(),
            violations: vec![violation("gi.gather")],
        };
        let lines = unmet("high", &over, &elsewhere, true);
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines[1].contains("gi.gather"), "{lines:?}");
    }
}
