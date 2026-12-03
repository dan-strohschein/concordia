//! `concordia rig validate` (M12 12.9): diagnostics as `file:path: message`, exit 0 when the
//! rig is valid, 1 when it has problems, 2 when it can't be checked.

mod common;

use common::{run, stderr, stdout};

const LEG: &str = include_str!("../../concordia-rig/tests/fixtures/leg_ik.rig.ron");

fn project(manifest: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("concordia.toml"), manifest).unwrap();
    std::fs::create_dir_all(dir.path().join("assets/anim/rigs")).unwrap();
    dir
}

#[test]
fn cli_validate_exit_code_and_format() {
    let dir = project("[assets]\n\n[anim]\n\n[rig]\n");
    std::fs::write(dir.path().join("assets/anim/rigs/leg.rig.ron"), LEG).unwrap();
    let ok = run(
        &["rig", "validate", "assets/anim/rigs/leg.rig.ron"],
        dir.path(),
    );
    assert_eq!(ok.status.code(), Some(0), "{}{}", stdout(&ok), stderr(&ok));
    assert!(stdout(&ok).starts_with("ok  "), "{}", stdout(&ok));

    // A misspelt control in an input: `file:pointer: message (fix)`, exit 1.
    let bad = LEG.replace(
        "target: Control(\"foot_l_ik\")",
        "target: Control(\"foot_l_ikk\")",
    );
    assert_ne!(bad, LEG, "the fixture names the control");
    std::fs::write(dir.path().join("assets/anim/rigs/bad.rig.ron"), &bad).unwrap();
    let out = run(
        &["rig", "validate", "assets/anim/rigs/bad.rig.ron"],
        dir.path(),
    );
    assert_eq!(
        out.status.code(),
        Some(1),
        "{}{}",
        stdout(&out),
        stderr(&out)
    );
    let first = stdout(&out).lines().next().unwrap_or_default().to_owned();
    assert!(
        first.starts_with("assets/anim/rigs/bad.rig.ron:/units/"),
        "{first:?}"
    );
    assert!(first.contains(": no control named `foot_l_ikk`"), "{first}");
    assert!(first.contains("(did you mean"), "the suggestion: {first}");

    // `--json` prints the method's result.
    let json = run(
        &["rig", "validate", "--json", "assets/anim/rigs/bad.rig.ron"],
        dir.path(),
    );
    assert_eq!(json.status.code(), Some(1));
    let value: serde_json::Value = serde_json::from_str(&stdout(&json)).unwrap();
    assert_eq!(value["ok"], false);
    assert_eq!(value["diagnostics"][0]["kind"], "UnknownName");

    // A missing file can't be checked: exit 2.
    let missing = run(
        &["rig", "validate", "assets/anim/rigs/none.rig.ron"],
        dir.path(),
    );
    assert_eq!(missing.status.code(), Some(2), "{}", stderr(&missing));
    assert!(
        stderr(&missing).contains("none.rig.ron"),
        "{}",
        stderr(&missing)
    );

    // Without [rig] there is nothing to check with: exit 2, saying how to add it.
    let plain = project("[assets]\n");
    std::fs::write(plain.path().join("leg.rig.ron"), LEG).unwrap();
    let out = run(&["rig", "validate", "leg.rig.ron"], plain.path());
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr(&out).contains("[rig]"), "{}", stderr(&out));
}
