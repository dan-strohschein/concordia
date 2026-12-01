//! `concordia vfx validate` (M11 11.11): diagnostics as `file:line:col: message`, exit 0 when
//! the effect is valid, 1 when it has problems, 2 when it can't be checked.

mod common;

use common::{run, stderr, stdout};

const PUFF: &str = include_str!("../../concordia-sparx/tests/fixtures/puff.vfx.ron");

fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("concordia.toml"), "[assets]\n\n[vfx]\n").unwrap();
    std::fs::create_dir_all(dir.path().join("assets/vfx")).unwrap();
    dir
}

#[test]
fn cli_validate_exit_code_and_format() {
    let dir = project();
    std::fs::write(dir.path().join("assets/vfx/puff.vfx.ron"), PUFF).unwrap();
    let ok = run(&["vfx", "validate", "assets/vfx/puff.vfx.ron"], dir.path());
    assert_eq!(ok.status.code(), Some(0), "{}{}", stdout(&ok), stderr(&ok));
    assert!(stdout(&ok).contains("ok"), "{}", stdout(&ok));

    // A misspelt argument on line 13 of the fixture: reported at that line, exit 1.
    let bad = PUFF.replace("\"coefficient\"", "\"coeficient\"");
    let line = bad.lines().position(|l| l.contains("coeficient")).unwrap() + 1;
    std::fs::write(dir.path().join("assets/vfx/bad.vfx.ron"), &bad).unwrap();
    let out = run(&["vfx", "validate", "assets/vfx/bad.vfx.ron"], dir.path());
    assert_eq!(
        out.status.code(),
        Some(1),
        "{}{}",
        stdout(&out),
        stderr(&out)
    );
    let first = stdout(&out).lines().next().unwrap_or_default().to_owned();
    let prefix = format!("assets/vfx/bad.vfx.ron:{line}:");
    assert!(
        first.starts_with(&prefix),
        "{first:?} should start {prefix:?}"
    );
    assert!(first.contains("coeficient"), "{first}");
    assert!(first.contains("coefficient"), "the suggestion: {first}");

    // `--json` prints the method's result.
    let json = run(
        &["vfx", "validate", "--json", "assets/vfx/bad.vfx.ron"],
        dir.path(),
    );
    assert_eq!(json.status.code(), Some(1));
    let value: serde_json::Value = serde_json::from_str(&stdout(&json)).unwrap();
    assert_eq!(value["ok"], false);

    // A missing file can't be checked: exit 2.
    let missing = run(&["vfx", "validate", "assets/vfx/none.vfx.ron"], dir.path());
    assert_eq!(missing.status.code(), Some(2), "{}", stderr(&missing));
    assert!(
        stderr(&missing).contains("none.vfx.ron"),
        "{}",
        stderr(&missing)
    );
}

#[test]
fn cli_validate_without_the_vfx_module_says_how_to_add_it() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("concordia.toml"), "[assets]\n").unwrap();
    std::fs::write(dir.path().join("puff.vfx.ron"), PUFF).unwrap();
    let out = run(&["vfx", "validate", "puff.vfx.ron"], dir.path());
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr(&out).contains("[vfx]"), "{}", stderr(&out));
}
