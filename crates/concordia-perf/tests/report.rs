//! Reports summarize each pass over the measured frames (M4 phase 4.1a).

mod common;

use concordia_perf::report::{CpuTimes, FrameSample, Status, Stream};
use concordia_perf::{PerfReport, Summary};

#[test]
fn summary_takes_median_and_nearest_rank_p95() {
    let samples: Vec<f64> = (1..=100).rev().map(f64::from).collect();
    let s = Summary::of(&samples).expect("a summary");
    assert_eq!(
        (s.median_ms, s.p95_ms, s.min_ms, s.max_ms),
        (50.5, 95.0, 1.0, 100.0)
    );
    let odd = Summary::of(&[3.0, 1.0, 2.0]).unwrap();
    assert_eq!((odd.median_ms, odd.p95_ms), (2.0, 3.0));
    assert_eq!(Summary::of(&[]), None);
    assert_eq!(Summary::of(&[1.0, f64::NAN]), None);
}

#[test]
fn report_summarizes_every_pass_and_the_frame() {
    let sample = |frame: f64, forward: f64| FrameSample {
        gpu_ms: frame,
        passes: vec![("forward".into(), forward), ("tonemap".into(), 0.1)],
        ..FrameSample::default()
    };
    let samples = [sample(4.0, 2.0), sample(5.0, 3.0), sample(6.0, 4.0)];
    let readback: Vec<(String, f64)> = [0.3, 0.1, 0.2]
        .map(|ms| ("readback".to_owned(), ms))
        .to_vec();
    let r =
        PerfReport::from_samples("m1-gate", common::reference_host(), &samples, &readback).unwrap();
    assert_eq!(r.frames, 3);
    assert_eq!(r.frame.median_ms, 5.0);
    assert_eq!(r.passes["forward"].median_ms, 3.0);
    assert_eq!(r.passes["tonemap"].p95_ms, 0.1);
    assert_eq!(
        r.transfer["readback"].median_ms, 0.2,
        "transfers are summarized apart"
    );
    assert!(!r.passes.contains_key("readback"));
    assert_eq!(r.status, Status::no_budget);
    assert!(PerfReport::from_samples("m1-gate", common::reference_host(), &[], &[]).is_err());
}

/// Frames 20 ms apart, each with this work.
fn frames(gpu_ms: f64, simulate_ms: f64, extract_ms: f64, render_ms: f64) -> Vec<FrameSample> {
    let cpu = CpuTimes {
        simulate_ms,
        extract_ms,
        render_ms,
    };
    let frame = |i| FrameSample {
        gpu_ms,
        cpu,
        finished_ms: 20.0 * f64::from(i),
        ..FrameSample::default()
    };
    (0..4).map(frame).collect()
}

fn of(samples: &[FrameSample]) -> PerfReport {
    PerfReport::from_samples("m1-gate", common::reference_host(), samples, &[]).unwrap()
}

#[test]
fn report_names_the_limiting_stream() {
    let drawn = of(&frames(9.0, 3.0, 4.0, 8.0));
    assert_eq!(drawn.limited_by, Some(Stream::gpu));
    assert_eq!(drawn.cpu["render"].median_ms, 8.0);
    assert_eq!(drawn.interval.unwrap().median_ms, 20.0);
    let simulated = of(&frames(9.0, 6.0, 4.0, 8.0));
    assert_eq!(
        simulated.limited_by,
        Some(Stream::game),
        "the tick and the hand-over share a thread"
    );
    assert_eq!(
        of(&frames(1.0, 1.0, 1.0, 8.0)).limited_by,
        Some(Stream::render)
    );
}

#[test]
fn runs_report_their_spread_and_flag_unstable_ones() {
    let runs = |times: [f64; 3]| {
        let each = times.map(|gpu| of(&frames(gpu, 0.0, 1.0, 1.0)));
        let mut report = PerfReport::of_runs(each.into()).unwrap();
        report.record(&concordia_perf::Verdict::NoBudget);
        report
    };
    let steady = runs([10.0, 10.4, 10.2]);
    assert_eq!((steady.runs, steady.frame.median_ms), (3, 10.2));
    assert!((steady.spread - 0.4 / 10.2).abs() < 1e-9);
    assert!(!steady.notes.iter().any(|n| n.contains("unsteady")));
    let shaky = runs([10.0, 14.0, 10.2]);
    assert_eq!(shaky.frame.median_ms, 10.2);
    assert!(
        shaky.notes.iter().any(|n| n.contains("unsteady")),
        "{:?}",
        shaky.notes
    );
    assert!(PerfReport::of_runs(Vec::new()).is_err());
}
