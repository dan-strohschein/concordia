//! Bone layers (M20 20.8, ADR-0421): additive keys on an editable copy. The clip plays the layered
//! motion (`anim.clip_get` samples it); Apply Layers bakes exactly that into the tracks; Remove
//! Layers gives the original back; `anim.key_*` reach layers with `target`.

use serde_json::{Value, json};

use super::anim_project::{Stage, WALK, pointer};

const ACTOR: &str = "agent:test";
const COPY: &str = "assets/anim/clips/walk_layers.clip.ron";

/// A copy of the walk and a bone whose rotation it animates.
fn copy(s: &mut Stage) -> String {
    s.ok(
        "anim.clip_copy",
        json!({"clip": WALK, "path": COPY, "actor": ACTOR}),
    );
    let clip = s.ok("anim.clip_get", json!({"clip": COPY}));
    clip["bones"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| {
            b["parts"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["part"] == "rotation")
        })
        .expect("the walk rotates a bone")["bone"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn samples(s: &mut Stage, bone: &str) -> Value {
    s.ok(
        "anim.clip_get",
        json!({"clip": COPY, "samples": true, "bones": [bone]}),
    )["samples"][0]
        .clone()
}

fn apply(s: &mut Stage, edits: Value) -> Value {
    s.ok(
        "anim.clip_apply",
        json!({"clip": COPY, "actor": ACTOR, "edits": edits}),
    )
}

/// The largest difference between two sample lists of `part`.
fn widest(a: &Value, b: &Value, part: &str) -> f64 {
    let flat = |v: &Value| -> Vec<f64> {
        v[part]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|s| s.as_array().unwrap().iter().map(|x| x.as_f64().unwrap()))
            .collect()
    };
    let (a, b) = (flat(a), flat(b));
    assert_eq!(a.len(), b.len());
    a.iter()
        .zip(&b)
        .map(|(x, y)| (x - y).abs())
        .fold(0.0, f64::max)
}

fn layer_edit(bone: &str) -> Value {
    json!([{"SetKeys": {"on": "layers", "channel": format!("{bone}.rotation.z"), "keys": [
        {"frame": 0, "value": 0.0}, {"frame": 12, "value": 25.0}, {"frame": 24, "value": 0.0},
    ]}}])
}

#[test]
fn a_layer_changes_the_played_motion_and_apply_layers_bakes_exactly_it() {
    let mut s = Stage::new();
    let bone = copy(&mut s);
    let original = samples(&mut s, &bone);
    apply(&mut s, layer_edit(&bone));
    let layered = samples(&mut s, &bone);
    assert!(
        widest(&original, &layered, "rotation") > 10.0,
        "the layer turns the bone"
    );
    let at0 = widest(
        &json!({"rotation": [original["rotation"][0]]}),
        &json!({"rotation": [layered["rotation"][0]]}),
        "rotation",
    );
    assert!(at0 < 1e-3, "a zero key leaves frame 0 alone ({at0})");
    apply(&mut s, json!([{"ApplyLayers": {}}]));
    let clip = s.ok("anim.clip_get", json!({"clip": COPY}));
    assert_eq!(clip["layers"], json!({}), "applied layers are gone");
    let baked = samples(&mut s, &bone);
    let d = widest(&layered, &baked, "rotation");
    assert!(d < 1e-3, "the bake plays what the layer did ({d} degrees)");
}

#[test]
fn remove_layers_gives_the_original_back_and_is_one_undo_step() {
    let mut s = Stage::new();
    let bone = copy(&mut s);
    let before = s.read(COPY).unwrap();
    let original = samples(&mut s, &bone);
    apply(&mut s, layer_edit(&bone));
    apply(&mut s, json!([{"RemoveLayers": {"bones": [bone]}}]));
    assert_eq!(s.read(COPY).unwrap(), before, "the file is as it was");
    assert_eq!(widest(&original, &samples(&mut s, &bone), "rotation"), 0.0);
    s.ok("txn.undo", json!({"actor": ACTOR}));
    let clip = s.ok("anim.clip_get", json!({"clip": COPY}));
    assert_eq!(
        clip["layers"].as_object().unwrap().len(),
        1,
        "undo brings the layer back"
    );
}

#[test]
fn key_methods_reach_layers_with_target() {
    let mut s = Stage::new();
    let bone = copy(&mut s);
    let channel = format!("{bone}.rotation.x");
    let set = s.ok(
        "anim.key_set",
        json!({"path": COPY, "target": "layers", "actor": ACTOR,
            "keys": [{"channel": channel, "frame": 6, "value": 12.0}]}),
    );
    assert_eq!(set["changed"], true);
    // What Details reads at the playhead: the pose (layers folded in) and the layer values.
    let pose = s.ok(
        "anim.clip_get",
        json!({"clip": COPY, "samples": true, "bones": [bone], "from": 6, "to": 6}),
    );
    assert_eq!(pose["samples"][0]["rotation"].as_array().unwrap().len(), 1);
    let got = s.ok(
        "anim.key_get",
        json!({"path": COPY, "target": "layers", "channel": channel, "frames": [6.0]}),
    );
    assert_eq!(got["channels"][0]["keys"][0]["value"], 12.0);
    assert_eq!(got["channels"][0]["samples"][0]["value"], 12.0);
    let curves = s.err("anim.key_get", json!({"path": COPY, "channel": channel}));
    assert_eq!(
        pointer(&curves),
        "/channel",
        "curves are the default target"
    );
    let deleted = s.ok(
        "anim.key_delete",
        json!({"path": COPY, "target": "layers", "channel": channel, "from": 0, "to": 48, "actor": ACTOR}),
    );
    assert_eq!(deleted["removed"], 1);
}

#[test]
fn layers_on_parts_the_clip_does_not_animate_are_refused() {
    let mut s = Stage::new();
    copy(&mut s);
    let e = s.err(
        "anim.key_set",
        json!({"path": COPY, "target": "layers", "actor": ACTOR,
            "keys": [{"channel": "no_such_bone.rotation.z", "frame": 0, "value": 1.0}]}),
    );
    assert_eq!(pointer(&e), "/keys", "{}", e.message);
    assert!(e.message.contains("doesn't animate"), "{}", e.message);
    let e = s.err(
        "anim.clip_apply",
        json!({"clip": COPY, "actor": ACTOR, "edits": [{"ApplyLayers": {"bones": ["nobody"]}}]}),
    );
    assert_eq!(pointer(&e), "/edits/0/bones/0", "{}", e.message);
    let e = s.err(
        "anim.clip_apply",
        json!({"clip": WALK, "actor": ACTOR, "edits": [{"ApplyLayers": {}}]}),
    );
    assert_eq!(
        pointer(&e),
        "/edits/0",
        "imported motion is read-only: {}",
        e.message
    );
}
