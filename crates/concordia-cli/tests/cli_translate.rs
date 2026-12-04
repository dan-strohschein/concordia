//! `concordia translate <verb>` (M5 5.7): every `translate.*` method from the command line, on a
//! project that imported our own mini Godot project, with every `*_API_KEY` variable removed.

mod common;

use std::path::Path;
use std::process::Output;

use common::{concordia, stderr, stdout};
use serde_json::Value;

fn mini() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../concordia-translate/tests/fixtures/mini")
}

/// `concordia <args>` in `dir` with no API key in its environment.
fn keyless(args: &[&str], dir: &Path) -> Output {
    let mut cmd = concordia();
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().ends_with("_API_KEY") {
            cmd.env_remove(&key);
        }
    }
    cmd.args(args)
        .current_dir(dir)
        .output()
        .expect("concordia runs")
}

fn translate(dir: &Path, verb: &str, params: &str) -> (Output, Value) {
    let out = keyless(
        &[
            "translate",
            verb,
            params,
            "--project",
            dir.to_str().unwrap(),
        ],
        dir,
    );
    let json = serde_json::from_str(&stdout(&out)).unwrap_or(Value::Null);
    (out, json)
}

#[test]
fn translate_tools_work_with_no_api_keys() {
    let project = tempfile::tempdir().unwrap();
    let dir = project.path();
    std::fs::write(dir.join("concordia.toml"), "[assets]\n").unwrap();
    let source = mini();
    let src = source.to_str().unwrap();
    let import = keyless(
        &[
            "import",
            "godot",
            src,
            "--dest",
            "imported/mini",
            "--project",
            dir.to_str().unwrap(),
        ],
        dir,
    );
    assert!(import.status.success(), "{}", stderr(&import));
    std::fs::create_dir_all(dir.join("port/oracle")).unwrap();
    std::fs::copy(
        source.join("tests/runner_output.txt"),
        dir.join("port/oracle/runner.txt"),
    )
    .unwrap();

    let ok = |verb: &str, params: String| {
        let (out, json) = translate(dir, verb, &params);
        assert!(out.status.success(), "{verb} {params}: {}", stderr(&out));
        json
    };
    let list = ok("list", format!(r#"{{"source": {src:?}}}"#));
    let ids: Vec<&str> = list["units"]
        .as_array()
        .unwrap()
        .iter()
        .map(|u| u["id"].as_str().unwrap())
        .collect();
    assert!(ids.contains(&"scripts/hero.gd"), "{list:#}");
    let inspect = ok(
        "inspect",
        format!(r#"{{"source": {src:?}, "script": "scripts/hero.gd"}}"#),
    );
    assert_eq!(inspect["structure"]["classes"][0]["name"], "Hero");
    let map = ok(
        "map",
        r#"{"godot": "CharacterBody3D.move_and_slide"}"#.into(),
    );
    assert_eq!(map["entries"][0]["status"], "Mapped", "{map:#}");
    let scaffold = ok(
        "scaffold",
        format!(
            r#"{{"source": {src:?}, "script": "scripts/weapon.gd", "suites": [{{"path": "tests/test_weapon.gd", "name": "Weapon"}}]}}"#
        ),
    );
    assert_eq!(
        scaffold["files"].as_array().unwrap().len(),
        2,
        "{scaffold:#}"
    );
    let oracle = ok(
        "oracle",
        r#"{"baseline": {"output": "port/oracle/runner.txt"}}"#.into(),
    );
    assert_eq!(oracle["suites"], 3, "{oracle:#}");
    let mark = ok(
        "mark",
        r#"{"unit": "scripts/hero.gd", "status": "Scaffolded", "oracle_suites": ["Weapon"]}"#
            .into(),
    );
    assert_eq!(mark["status"], "Scaffolded");
    let unit = std::fs::read_to_string(dir.join("port/units/scripts/hero.gd.unit.ron")).unwrap();
    assert!(unit.contains("tool:cli"), "the CLI is the actor: {unit}");
    // No harness results yet: verify answers (not ok, exit 1) instead of failing to run.
    let (out, verify) = translate(dir, "verify", r#"{"unit": "scripts/hero.gd"}"#);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert_eq!(verify["ok"], false, "{verify:#}");
    let (bad, _) = translate(dir, "map", "[1]");
    assert_eq!(bad.status.code(), Some(1));
    assert!(stderr(&bad).contains("JSON object"), "{}", stderr(&bad));
}
