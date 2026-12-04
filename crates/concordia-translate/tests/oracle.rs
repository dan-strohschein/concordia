//! The Godot runner baseline (M5 5.7; M2 2.2): the runner's output, captured from Godot 4.7.2 on
//! the mini project, becomes per-suite assertion counts and verdicts.

mod common;

use concordia_translate::oracle::{Baseline, SuiteBaseline, parse_runner_output};

#[test]
fn oracle_baseline_parser_reads_runner_output() {
    let text = common::mini_file("tests/runner_output.txt");
    let baseline = parse_runner_output(&text).unwrap();
    assert_eq!(
        baseline.godot.as_deref(),
        Some("4.7.2.stable.official.ed1daf0bf")
    );
    let suite = |n: &str| baseline.suites.get(n).cloned().unwrap();
    assert_eq!(
        suite("Weapon"),
        SuiteBaseline {
            assertions: 5,
            failures: 0,
            passed: true,
            messages: vec![],
        }
    );
    assert_eq!(
        suite("Score"),
        SuiteBaseline {
            assertions: 3,
            failures: 1,
            passed: false,
            messages: vec!["[Score] adds points: x — expected 3, got 2".into()],
        }
    );
    assert!(!suite("Empty").passed, "zero assertions fail");
    let text_out = baseline.to_ron().unwrap();
    assert_eq!(
        Baseline::from_ron(&text_out).unwrap(),
        baseline,
        "round trip"
    );
}

#[test]
fn runner_output_without_suites_or_with_bad_lines_is_an_error() {
    let err = parse_runner_output("Godot Engine v4.7.2\n")
        .unwrap_err()
        .to_string();
    assert!(err.contains("no SUITE lines"), "{err}");
    let err = parse_runner_output("SUITE A PASS assertions=x failures=0\n")
        .unwrap_err()
        .to_string();
    assert!(err.contains("line 1"), "{err}");
    let err = parse_runner_output(
        "SUITE A PASS assertions=1 failures=0\nSUITE A PASS assertions=1 failures=0\n",
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("twice"), "{err}");
}
