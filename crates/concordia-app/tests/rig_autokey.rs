//! Auto-key (M12 12.13b): with `viewport.overlays { auto_key: true }`, a control drag on a
//! character that `anim.preview` shows at a clip's frame keys the changed channels at that frame,
//! in the drag's one transaction, instead of patching `RigInstance.controls`.

use serde_json::{Value, json};

use crate::rig::{ACTOR, HUMAN};
use crate::rig_overlay::Scene;

const CLIP: &str = "assets/anim/clips/pose.clip.ron";

/// `foot_fl` (initially at (0.9, 0.0, 0.7)) keyed along x and y over a 24-frame loop.
fn key_clip(scene: &mut Scene) {
    let rig = scene.stage.rig.clone();
    scene.stage.ok(
        "anim.key_set",
        json!({"path": CLIP, "rig": rig, "rate": 24, "frames": 24, "looping": true, "actor": ACTOR, "keys": [
            {"channel": "foot_fl.translation.x", "frame": 0, "value": 0.9, "interp": "Linear"},
            {"channel": "foot_fl.translation.x", "frame": 12, "value": 0.6, "interp": "Linear"},
            {"channel": "foot_fl.translation.x", "frame": 24, "value": 0.9},
            {"channel": "foot_fl.translation.y", "frame": 0, "value": 0.0},
            {"channel": "foot_fl.translation.y", "frame": 24, "value": 0.0},
        ]}),
    );
}

fn clip_text(scene: &Scene) -> String {
    std::fs::read_to_string(scene.stage.dir.path().join(CLIP)).unwrap()
}

fn preview(scene: &mut Scene, frame: f32) {
    let strider = scene.strider.clone();
    let shown = scene.stage.ok(
        "anim.preview",
        json!({"entity": strider, "path": CLIP, "frame": frame}),
    );
    assert_eq!(shown["posed"], true, "{shown}");
}

fn history(scene: &mut Scene) -> usize {
    scene.stage.ok("txn.history", json!({}))["entries"]
        .as_array()
        .map_or(0, Vec::len)
}

/// Drags `foot_fl` along its space's x from pixel 200 to 260 as the human; the results of the
/// begin, the last move and the end.
fn drag_foot(scene: &mut Scene) -> (Value, Value) {
    scene.stage.ok(
        "viewport.navigate",
        json!({"preset": "front", "focus": [0.6, 0.0, 0.7]}),
    );
    let at = |x: f64| json!({"x": x, "y": 150.0, "width": 400.0, "height": 300.0, "actor": HUMAN});
    let mut begin = at(200.0);
    begin["action"] = json!("begin");
    begin["entity"] = scene.strider.clone();
    begin["control"] = json!("foot_fl");
    begin["axis"] = json!("x");
    let grabbed = scene.gizmo(begin);
    let mut moved = Value::Null;
    for x in [230.0, 260.0] {
        let mut step = at(x);
        step["action"] = json!("move");
        moved = scene.gizmo(step);
    }
    (grabbed, moved)
}

fn end(scene: &mut Scene) {
    scene.gizmo(json!({"action": "end", "actor": HUMAN}));
}

/// The keys of every channel of the clip on frames `from..=to`, by channel.
fn keys(scene: &mut Scene, from: u32, to: u32) -> Value {
    let got = scene.stage.ok(
        "anim.key_get",
        json!({"path": CLIP, "from": from, "to": to}),
    );
    let mut by_channel = serde_json::Map::new();
    for channel in got["channels"].as_array().unwrap() {
        by_channel.insert(
            channel["channel"].as_str().unwrap().to_owned(),
            channel["keys"].clone(),
        );
    }
    Value::Object(by_channel)
}

fn x(translation: &Value) -> f32 {
    translation[0].as_f64().unwrap() as f32
}

#[test]
fn auto_key_drag_writes_keys_at_the_preview_frame() {
    let mut scene = Scene::new();
    key_clip(&mut scene);
    preview(&mut scene, 12.0);
    scene.overlays(json!({"auto_key": true}));
    let instance = scene.rig_instance();
    let text = clip_text(&scene);
    let entries = history(&mut scene);

    let (grabbed, moved) = drag_foot(&mut scene);
    let start = &grabbed["translation"];
    assert_eq!(
        (
            x(start),
            start[1].as_f64().unwrap() as f32,
            start[2].as_f64().unwrap() as f32
        ),
        (0.6, 0.0, 0.7),
        "the drag starts at the previewed value, not the instance's: {grabbed}"
    );
    let dragged = x(&moved["translation"]);
    assert!(dragged > 0.75, "dragging right moves +x: {moved}");
    assert_eq!(
        clip_text(&scene),
        text,
        "nothing is keyed until the drag ends"
    );

    end(&mut scene);
    assert_eq!(
        scene.rig_instance(),
        instance,
        "an auto-keyed drag never patches RigInstance.controls"
    );
    let at_12 = keys(&mut scene, 12, 12);
    assert_eq!(
        at_12["foot_fl.translation.x"],
        json!([{"frame": 12, "value": dragged, "interp": "Linear", "tangent": "Auto"}]),
        "the changed channel is keyed at the preview frame, keeping the key's interpolation: {at_12}"
    );
    assert_eq!(
        at_12["foot_fl.translation.y"],
        json!([]),
        "an unchanged channel gets no key: {at_12}"
    );
    assert!(
        at_12.get("foot_fl.translation.z").is_none(),
        "an unkeyed, unchanged channel isn't added: {at_12}"
    );
    assert_eq!(history(&mut scene), entries + 1, "one undo step");
    let last = scene.stage.ok("txn.history", json!({}));
    assert!(last.to_string().contains(HUMAN), "the human's edit: {last}");

    scene.stage.ok("txn.undo", json!({"actor": HUMAN}));
    assert_eq!(clip_text(&scene), text, "undo walks the whole drag back");

    // A looping clip previewed past its end keys the frame shown (36.2 wraps to 12.2: 12).
    preview(&mut scene, 36.2);
    let (_, moved) = drag_foot(&mut scene);
    end(&mut scene);
    let at_12 = keys(&mut scene, 12, 12);
    assert_eq!(
        at_12["foot_fl.translation.x"][0]["value"].as_f64().unwrap() as f32,
        x(&moved["translation"]),
        "{at_12}"
    );
    assert_eq!(
        keys(&mut scene, 13, 24)["foot_fl.translation.x"],
        json!([{"frame": 24, "value": 0.9f32, "interp": "Cubic", "tangent": "Auto"}]),
        "no other frame is keyed"
    );
}

#[test]
fn drag_without_preview_patches_controls_not_keys() {
    let mut scene = Scene::new();
    key_clip(&mut scene);
    let text = clip_text(&scene);

    // Auto-key on, but nothing previewed: the drag patches the control.
    scene.overlays(json!({"auto_key": true}));
    let (grabbed, moved) = drag_foot(&mut scene);
    assert_eq!(
        x(&grabbed["translation"]),
        0.9,
        "the instance's value: {grabbed}"
    );
    end(&mut scene);
    let patched = scene.rig_instance();
    assert_eq!(
        x(&patched["controls"]["foot_fl"]["Transform"]["translation"]),
        x(&moved["translation"]),
        "{patched}"
    );
    assert_eq!(clip_text(&scene), text, "no key without a preview");

    // Previewed, but auto-key off: the drag patches the control too.
    scene.stage.ok("txn.undo", json!({"actor": HUMAN}));
    preview(&mut scene, 12.0);
    scene.overlays(json!({}));
    let before = scene.rig_instance();
    drag_foot(&mut scene);
    end(&mut scene);
    assert_ne!(scene.rig_instance(), before, "the control is patched");
    assert_eq!(clip_text(&scene), text, "no key without auto-key");
}
