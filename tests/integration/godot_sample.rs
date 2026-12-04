//! M5 5.3: the Godot sample (`examples/godot-sample`), its fixtures lock and its oracle captures.
//! The two Godot tests run only when the prebuilt 4.7 binary is present (`GODOT_BIN` or
//! `target/toolchain/godot/4.7/godot`); when it is, they fail on any error.

use std::path::Path;

use concordia_tests::fixtures_lock::{FixturesLock, SetSpec};
use concordia_tests::godot_oracle::{self, SceneBounds, Trace, godot_bin};
use concordia_tests::godot_sample::{self, LOCK_SETS, ORACLE};
use concordia_tests::{copy_project, repo_root};
use serde_json::Value;

#[test]
fn godot_sample_files_are_generated_and_licensed() {
    let problems = godot_oracle::audit(&godot_sample::root()).expect("the sample's manifest");
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn godot_sample_audit_flags_unlisted_and_binary_files() {
    let dir = tempfile::tempdir().unwrap();
    copy_project(&godot_sample::root(), dir.path()).unwrap();
    std::fs::write(dir.path().join("stray.bin"), [0xff, 0xfe, 0x00]).unwrap();
    std::fs::write(dir.path().join("stray.gd.uid"), "uid://x\n").unwrap();
    let problems = godot_oracle::audit(dir.path()).unwrap();
    assert!(
        problems
            .iter()
            .any(|p| p.starts_with("stray.bin is not in")),
        "{problems:?}"
    );
    assert!(
        problems
            .iter()
            .any(|p| p.starts_with("stray.gd.uid is a Godot sidecar")),
        "{problems:?}"
    );
}

#[test]
fn godot_fixtures_lock_matches_generator_sources() {
    let root = repo_root();
    let lock = FixturesLock::read(&root).expect("the fixtures lock");
    let drift: Vec<String> = LOCK_SETS
        .iter()
        .flat_map(|s| lock.drift(&root, s))
        .collect();
    assert!(drift.is_empty(), "{}", drift.join("\n"));
    for spec in &LOCK_SETS {
        let set = &lock.sets[spec.name];
        assert!(set.editor.starts_with("Godot 4.7.2"), "{}", set.editor);
    }
}

#[test]
fn godot_fixtures_lock_reports_drift_with_the_regenerate_command() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("gen/out")).unwrap();
    std::fs::write(root.join("gen/make.py"), "print(1)\n").unwrap();
    std::fs::write(root.join("gen/out/a.txt"), "a\n").unwrap();
    let spec = SetSpec {
        name: "demo",
        regenerate: "just godot-sample",
        inputs: &["gen/make.py"],
        outputs: &["gen/out"],
    };
    let mut lock = FixturesLock::default();
    lock.refresh(root, &spec, "Godot 4.7.2", "2026-12-03")
        .unwrap();
    lock.write(root).unwrap();
    let lock = FixturesLock::read(root).unwrap();
    assert!(lock.drift(root, &spec).is_empty());
    std::fs::write(root.join("gen/make.py"), "print(2)\n").unwrap();
    std::fs::write(root.join("gen/out/b.txt"), "b\n").unwrap();
    let drift = lock.drift(root, &spec);
    assert_eq!(drift.len(), 2, "{drift:?}");
    assert!(
        drift.iter().all(|d| d.contains("run `just godot-sample`")),
        "{drift:?}"
    );
    let mut again = lock.clone();
    again
        .refresh(root, &spec, "Godot 4.7.2", "2026-12-04")
        .unwrap();
    assert_eq!(again.sets["demo"].date, "2026-12-04");
    let mut same = again.clone();
    same.refresh(root, &spec, "Godot 4.7.2", "2026-12-05")
        .unwrap();
    assert_eq!(
        same.sets["demo"].date, "2026-12-04",
        "unchanged sets keep their date"
    );
}

/// The committed capture `<kind>.json`.
fn committed(kind: &str) -> String {
    let path = repo_root().join(ORACLE).join(format!("{kind}.json"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

#[test]
fn godot_oracle_captures_parse_and_cover_every_node() {
    let bounds: SceneBounds = serde_json::from_str(&committed("scene_bounds")).unwrap();
    assert_eq!(bounds.kind, "scene_bounds");
    assert!(bounds.godot.starts_with("4.7.2"), "{}", bounds.godot);
    let sample = godot_sample::root();
    let mut visuals = 0;
    for file in godot_oracle::sample_files(&sample).unwrap() {
        if !file.ends_with(".tscn") {
            continue;
        }
        let scene = format!("res://{file}");
        let nodes = bounds
            .scenes
            .get(&scene)
            .unwrap_or_else(|| panic!("no capture of {scene}"));
        let text = std::fs::read_to_string(sample.join(&file)).unwrap();
        for path in godot_oracle::tscn_node_paths(&text).unwrap() {
            assert!(nodes.contains_key(&path), "{scene}: no capture of {path}");
        }
        for (path, node) in nodes {
            let finite = |v: &[f64]| v.iter().all(|x| x.is_finite());
            assert!(node.transform.is_none_or(|t| finite(&t)), "{scene} {path}");
            assert!(node.aabb.is_none_or(|a| finite(&a)), "{scene} {path}");
            visuals += usize::from(node.aabb.is_some());
        }
    }
    assert!(
        visuals >= 8,
        "only {visuals} VisualInstance3D bounds captured"
    );
    let probe: Value = serde_json::from_str(&committed("probe")).unwrap();
    assert_eq!(probe["kind"], "probe");
    assert_eq!(probe["script_outside_project"], true);
    check_trace(&serde_json::from_str(&committed("trace")).unwrap());
}

/// The trace samples every 10th frame and its events; the player collects the pickup (score 1)
/// and opens the door.
fn check_trace(trace: &Trace) {
    assert_eq!(
        (trace.kind.as_str(), trace.hz, trace.every),
        ("trace", 60, 10)
    );
    let frames: Vec<u32> = trace.samples.iter().map(|s| s.frame).collect();
    for frame in (trace.every..=trace.frames).step_by(trace.every as usize) {
        assert!(frames.contains(&frame), "frame {frame} not sampled");
    }
    let event = |name: &str| {
        trace
            .samples
            .iter()
            .find(|s| s.events.iter().any(|e| e == name))
            .unwrap_or_else(|| panic!("no {name} event"))
    };
    let picked = event("pickup_collected");
    assert_eq!((picked.score, picked.pickup_active), (1, false));
    event("door_opened");
    let states = |name: &str| {
        trace
            .samples
            .iter()
            .filter(|s| s.anim_state == name)
            .count()
    };
    assert!(
        states("walk") > 0 && states("idle") > 0,
        "the character walks, then idles"
    );
    let last = trace.samples.last().unwrap();
    assert_eq!((last.score, last.anim_state.as_str()), (1, "idle"));
    assert!(
        last.door_yaw.abs() > 1.0,
        "the door opened: {}",
        last.door_yaw
    );
}

/// A fresh copy of the sample (Godot imports into it) and the Godot binary, or `None` to skip.
fn sample_copy() -> Option<(std::path::PathBuf, tempfile::TempDir)> {
    let Some(godot) = godot_bin() else {
        eprintln!("skipped: no Godot 4.7 binary (GODOT_BIN or target/toolchain/godot/4.7/godot)");
        return None;
    };
    let dir = tempfile::tempdir().unwrap();
    copy_project(&godot_sample::root(), &dir.path().join("sample")).unwrap();
    Some((godot, dir))
}

fn run(godot: &Path, dir: &Path, kind: &str, out: &str) -> String {
    let out = dir.join(out);
    std::fs::create_dir_all(&out).unwrap();
    godot_oracle::capture(godot, &dir.join("sample"), &out, kind).unwrap();
    std::fs::read_to_string(out.join(format!("{kind}.json"))).unwrap()
}

#[test]
fn godot_probe_runs_headless_with_script() {
    let Some((godot, dir)) = sample_copy() else {
        return;
    };
    let probe: Value = serde_json::from_str(&run(&godot, dir.path(), "probe", "out")).unwrap();
    assert_eq!(probe["script_outside_project"], true, "{probe}");
    assert_eq!(probe["physics_ticks_per_second"], 60, "{probe}");
    assert_eq!(
        probe["autoloads"]["GameState"],
        "*res://scripts/game_state.gd"
    );
    assert!(probe["godot"].as_str().unwrap().starts_with("4.7.2"));
}

#[test]
fn godot_trace_is_deterministic() {
    let Some((godot, dir)) = sample_copy() else {
        return;
    };
    let first = run(&godot, dir.path(), "trace", "a");
    let second = run(&godot, dir.path(), "trace", "b");
    assert!(first == second, "two traces differ");
    check_trace(&serde_json::from_str(&first).unwrap());
}
