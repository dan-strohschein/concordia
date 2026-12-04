//! The oracle harness (M5 5.7; M2 2.2): Godot-runner messages, the zero-assertion rule and the
//! error-log rule.

use concordia_translate_harness::{Suite, run};

#[test]
fn oracle_harness_messages_match_godot_runner_format() {
    let result = run("Score", "adds points", |t| {
        t.equal(1, 1, "one point");
        t.equal(2, 3, "x");
    });
    assert!(!result.passed);
    assert_eq!((result.assertions, result.failures), (2, 1));
    // The mini project's runner printed exactly this line (tests/fixtures/mini/tests/runner_output.txt
    // in concordia-translate).
    assert_eq!(
        result.messages,
        ["[Score] adds points: x — expected 3, got 2"]
    );
    let all = run("S", "l", |t| {
        t.check(false, "c");
        t.not_equal(1, 1, "ne");
        t.is_true(false, "t");
        t.is_false(true, "f");
        t.not_null(None::<u8>, "n");
        t.greater(1, 2, "g");
        t.in_range(5.5, 0.0, 1.0, "r");
    });
    assert_eq!(
        all.messages,
        [
            "[S] l: c",
            "[S] l: ne — expected not 1, got 1",
            "[S] l: t — expected true, got false",
            "[S] l: f — expected false, got true",
            "[S] l: n — expected a value, got null",
            "[S] l: g — expected more than 2, got 1",
            "[S] l: r — expected 0..1, got 5.5",
        ]
    );
    assert_eq!((all.assertions, all.failures), (7, 7));
    let green = run("S", "l", |t| {
        t.check(true, "c");
        t.not_null(Some(1), "n");
        t.in_range(0.5, 0.0, 1.0, "r");
    });
    assert!(green.passed && green.messages.is_empty(), "{green:?}");
}

#[test]
fn oracle_suite_with_zero_assertions_fails() {
    let result = run("Empty", "does nothing", |_| {});
    assert!(!result.passed);
    assert_eq!(result.assertions, 0);
    assert_eq!(result.messages, ["[Empty] does nothing: no assertions"]);
}

#[test]
fn oracle_disallowed_error_log_fails_suite() {
    let result = run("Log", "errors", |t| {
        tracing::error!("weapon table missing");
        t.check(true, "ok");
    });
    assert!(!result.passed);
    assert_eq!(
        result.messages,
        ["[Log] errors: error logged: weapon table missing"]
    );
    assert_eq!(
        (result.assertions, result.failures),
        (1, 1),
        "a logged error counts as a failure"
    );

    let allowed = run("Log", "allowed", |t| {
        t.allow_error("table missing");
        tracing::error!(target: "game", "weapon table missing");
        tracing::warn!("warnings never fail a suite");
        t.check(true, "ok");
    });
    assert!(allowed.passed, "{allowed:?}");

    // Errors before allow_error was called still count, as in the runner's error counter.
    let early = run("Log", "early", |t| {
        tracing::error!("weapon table missing");
        t.allow_error("table missing");
        t.check(true, "ok");
    });
    assert!(!early.passed, "{early:?}");
}

#[test]
fn a_suite_can_be_built_and_finished_by_hand() {
    let mut t = Suite::new("Hand", "made");
    t.equal("gem", "gem", "item");
    let result = t.finish();
    assert!(result.passed);
    assert_eq!(
        (result.suite.as_str(), result.label.as_str()),
        ("Hand", "made")
    );
}

#[test]
fn results_are_written_where_the_env_says() {
    let dir = tempfile::tempdir().unwrap();
    let result = run("Weapon", "crits double the damage", |t| t.check(true, "c"));
    let path = concordia_translate_harness::write_result(dir.path(), &result).unwrap();
    assert_eq!(path, dir.path().join("Weapon/crits_double_the_damage.json"));
    let back: concordia_translate_harness::LabelResult =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(back, result);
    let err = concordia_translate_harness::write_result(
        dir.path(),
        &run("../escape", "l", |t| t.check(true, "c")),
    )
    .unwrap_err();
    assert!(err.to_string().contains("../escape"), "{err}");
}

/// `greater` is strict and `in_range` includes both ends, as in the GDScript runner.
#[test]
fn comparison_assertions_are_exact_at_their_boundaries() {
    let result = run("Edge", "bounds", |t| {
        t.in_range(0.0, 0.0, 1.0, "low end");
        t.in_range(1.0, 0.0, 1.0, "high end");
        t.greater(2, 2, "equal is not greater");
        t.greater(3, 2, "greater");
    });
    assert_eq!(result.assertions, 4);
    assert_eq!(
        result.messages,
        ["[Edge] bounds: equal is not greater — expected more than 2, got 2"]
    );
}
