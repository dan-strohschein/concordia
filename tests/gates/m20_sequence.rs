//! M20's gate, the Sequence editor half (plan "Milestone gate" item 1): on a copy of
//! `examples/m12-rig`, Create Editable Copy of the mannequin's imported walk, add a notify to the
//! copy and one in place on the original (its model's `.import.ron`), set a bone layer key and see
//! `anim.render` move the bone, then Undo restores the file and the picture.

use concordia_tests::rig_gate::{ACTOR, RigGate, scene};
use serde_json::{Value, json};

/// The mannequin's imported walk.
const WALK: &str = "asset:01a238a6-4bbe-7725-b1e1-8a4811bd72cb#clip/walk";
const SIDECAR: &str = "assets/characters/mannequin.glb.import.ron";
const COPY: &str = "assets/anim/clips/walk_gate.clip.ron";
const BONE: &str = "upper_arm_r";
const FRAME: f64 = 10.0;

fn read(gate: &RigGate, path: &str) -> String {
    std::fs::read_to_string(gate.root().join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// The copy rendered at [`FRAME`]: the projected joints, by name.
fn joints(gate: &mut RigGate) -> Vec<(String, f64, f64)> {
    let r = gate.ok(
        "anim.render",
        json!({"clip": COPY, "frame": FRAME, "width": 256, "height": 256, "frames": 1}),
    );
    r["joints"]
        .as_array()
        .expect("joints")
        .iter()
        .map(|j| {
            let n = |k: &str| j[k].as_f64().unwrap_or(f64::NAN);
            (
                j["name"].as_str().unwrap_or_default().to_owned(),
                n("x"),
                n("y"),
            )
        })
        .collect()
}

/// The largest distance a joint moved between two renders, in pixels.
fn moved(a: &[(String, f64, f64)], b: &[(String, f64, f64)]) -> f64 {
    assert_eq!(a.len(), b.len(), "the same skeleton");
    a.iter()
        .zip(b)
        .map(|((n, x0, y0), (m, x1, y1))| {
            assert_eq!(n, m);
            (x1 - x0).hypot(y1 - y0)
        })
        .fold(0.0, f64::max)
}

fn notifies(clip: &Value) -> Vec<String> {
    clip["events"]
        .as_array()
        .expect("events")
        .iter()
        .map(|e| e["name"].as_str().unwrap_or_default().to_owned())
        .collect()
}

#[test]
fn a_copy_takes_notifies_and_a_layer_and_undo_restores_it() {
    let mut gate = RigGate::open();
    // Edits are journaled against an open scene, as in the editor.
    gate.scene(&scene("mannequin"));
    // Create Editable Copy: the walk's motion as a text clip.
    gate.ok(
        "anim.clip_copy",
        json!({"clip": WALK, "path": COPY, "actor": ACTOR}),
    );
    let copy = gate.ok("anim.clip_get", json!({"clip": COPY}));
    assert_eq!(copy["kind"], "text");
    assert_eq!(copy["source"], WALK);

    // A notify on the copy, and one in place on the imported original.
    gate.ok(
        "anim.clip_apply",
        json!({"clip": COPY, "actor": ACTOR, "edits": [{"AddEvent": {"name": "gate_step", "frame": 6}}]}),
    );
    assert!(
        notifies(&gate.ok("anim.clip_get", json!({"clip": COPY}))).contains(&"gate_step".into())
    );
    gate.ok(
        "anim.clip_apply",
        json!({"clip": WALK, "actor": ACTOR, "edits": [{"AddEvent": {"name": "gate_heel", "frame": 3}}]}),
    );
    assert!(
        read(&gate, SIDECAR).contains("gate_heel"),
        "written to the model's settings"
    );
    assert!(
        notifies(&gate.ok("anim.clip_get", json!({"clip": WALK}))).contains(&"gate_heel".into())
    );

    // A layer key turns the bone in the render.
    let before_text = read(&gate, COPY);
    let before = joints(&mut gate);
    gate.ok(
        "anim.key_set",
        json!({"path": COPY, "target": "layers", "actor": ACTOR,
            "keys": [{"channel": format!("{BONE}.rotation.z"), "frame": FRAME as u32, "value": 40.0}]}),
    );
    let layered = joints(&mut gate);
    assert!(moved(&before, &layered) > 2.0, "the layer moves the arm");

    // Undo restores the file and the picture.
    gate.ok("txn.undo", json!({"actor": ACTOR}));
    assert_eq!(read(&gate, COPY), before_text, "the file is as it was");
    let undone = joints(&mut gate);
    let d = moved(&before, &undone);
    assert!(d < 0.5, "the picture is as it was ({d} px)");
}
