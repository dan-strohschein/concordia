//! The rig overlay, control picking and control drags (M12 12.13a, R10) through the Engine API:
//! the strider with a rig whose controls use every shape, two-bone IK on its front legs (one out
//! of reach), and nested control and bone spaces.

use concordia_api::ApiErrorKind;
use concordia_testkit::golden::{Golden, RgbaImage, assert_golden_on};
use serde_json::{Value, json};

use crate::rig::{ACTOR, HUMAN, SKIN, Stage};

const MANIFEST: &str = "[assets]\n\n[anim]\n\n[rig]\n\n[render]\n";

/// Where `foot_fr` (a world-space `Vec3`, out of the leg's reach) sits.
const FOOT_FR: [f32; 3] = [-1.9, 0.3, 1.0];

/// Every control shape, in world, root, bone and control spaces, plus a number (never drawn).
fn overlay_rig() -> String {
    let t = |x: f32, y: f32, z: f32| {
        format!(
            "Transform((translation: ({x:?}, {y:?}, {z:?}), rotation: (0.0, 0.0, 0.0, 1.0), scale: (1.0, 1.0, 1.0)))"
        )
    };
    let [fx, fy, fz] = FOOT_FR;
    format!(
        r#"Rig(version: 1, skeleton: "{SKIN}", controls: {{
            "body": (value: Transform, space: Root, initial: Some({body}), shape: Some((kind: Circle, size: 0.55, color: (1.0, 0.8, 0.1)))),
            "foot_fl": (value: Transform, space: World, initial: Some({foot}), shape: Some((kind: Box, size: 0.07, color: (0.1, 0.6, 1.0)))),
            "knee_fl": (value: Vec3, space: Control("foot_fl"), initial: Some(Vec3((0.0, 0.8, 0.2))), shape: Some((kind: Sphere, size: 0.05, color: (0.3, 0.9, 1.0)))),
            "foot_fr": (value: Vec3, space: World, initial: Some(Vec3(({fx:?}, {fy:?}, {fz:?}))), shape: Some((kind: Diamond, size: 0.08, color: (1.0, 0.3, 0.2)))),
            "look": (value: Rotation, space: Bone("body"), shape: Some((kind: Arrow, size: 0.35, color: (0.4, 1.0, 0.4)))),
            "gain": (value: F32, space: Root),
        }}, units: {{
            "leg_fl": TwoBoneIk(root: "leg_fl_upper", mid: "leg_fl_lower", tip: "leg_fl_foot", target: Control("foot_fl"), pole: Control("knee_fl"), max_stretch: Lit(F32(1.0)), weight: Lit(F32(1.0))),
            "leg_fr": TwoBoneIk(root: "leg_fr_upper", mid: "leg_fr_lower", tip: "leg_fr_foot", target: Control("foot_fr"), pole: Lit(Vec3((-0.8, 1.2, 1.2))), max_stretch: Lit(F32(1.0)), weight: Lit(F32(1.0))),
        }}, forward: ["leg_fl", "leg_fr"])
"#,
        body = t(0.0, 0.72, 0.0),
        foot = t(0.9, 0.0, 0.7),
    )
}

/// A rig project with the overlay rig on a drawn strider at the origin, and a light.
pub(crate) struct Scene {
    pub(crate) stage: Stage,
    pub(crate) strider: Value,
    light: Value,
}

impl Scene {
    pub(crate) fn new() -> Self {
        let mut stage = Stage::new(MANIFEST, Vec::new());
        stage.rewrite_rig(&overlay_rig());
        let id = stage.ok(
            "asset.import",
            json!({"path": "assets/characters/strider.glb", "actor": ACTOR}),
        )["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let strider = stage.ok(
            "entity.spawn",
            json!({"actor": ACTOR, "components": {
                "Transform": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]},
                "Skinned": {"skin": SKIN},
                "RigInstance": {"rig": stage.rig, "controls": {}},
                "MeshRenderer": {"mesh": format!("asset:{id}#mesh/mesh/0"),
                    "material": format!("asset:{id}#material/strider"),
                    "cast_shadows": false, "mobility": "Auto"},
            }}),
        )["id"]
            .clone();
        let light = stage.ok(
            "entity.spawn",
            json!({"actor": ACTOR, "components": {
                "Transform": {"translation": [0.0, 0.0, 0.0], "rotation": [-0.35, 0.35, 0.15, 0.855], "scale": [1.0, 1.0, 1.0]},
                "DirectionalLight": {"color": [1.0, 1.0, 1.0], "illuminance_lux": 8000.0}}}),
        )["id"]
            .clone();
        // A camera pinned post-off (ADR-0345): free views copy its post settings, so the goldens
        // keep their pre-flip look.
        stage.ok(
            "entity.spawn",
            json!({"actor": ACTOR, "components": {
                "Transform": {"translation": [0.0, 0.0, 10.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]},
                "Camera": serde_json::to_value(concordia_render::Camera::reference()).unwrap()}}),
        );
        Self {
            stage,
            strider,
            light,
        }
    }

    /// Sets the viewport overlays.
    pub(crate) fn overlays(&mut self, overlays: Value) {
        self.stage.ok("viewport.overlays", overlays);
    }

    /// A capture of the edit world with the overlays, from `view`.
    fn shot(&mut self, view: Value) -> RgbaImage {
        crate::anim::decode(&self.stage.ok(
            "capture.screenshot",
            json!({"world": "edit", "width": 320, "height": 240, "view": view, "overlays": true}),
        ))
    }

    pub(crate) fn rig_instance(&mut self) -> Value {
        self.stage.ok(
            "component.get",
            json!({"entity": self.strider, "component": "RigInstance"}),
        )["value"]
            .clone()
    }

    pub(crate) fn gizmo(&mut self, params: Value) -> Value {
        self.stage.ok("viewport.gizmo", params)
    }
}

fn perspective(eye: [f32; 3], target: [f32; 3]) -> Value {
    json!({"eye": eye, "target": target, "projection": {"Perspective": {"fov_y": 0.9, "near": 0.1, "far": 50.0}}})
}

/// The front three-quarter view the goldens use.
fn three_quarter() -> Value {
    perspective([2.4, 1.5, 2.6], [-0.3, 0.45, 0.4])
}

/// The backend under test, for the golden's tolerance and failure folder.
fn backend() -> concordia_rhi::Backend {
    concordia_rhi_select::choose_from_env(Default::default()).expect("a valid CONCORDIA_BACKEND")
}

#[test]
fn control_shapes_golden() {
    let Some(_) = crate::anim::device_factory() else {
        return;
    };
    let mut scene = Scene::new();
    scene.overlays(json!({}));
    let plain = scene.shot(three_quarter());
    scene.overlays(json!({"rig": {"entities": [scene.strider], "show": ["controls"]}}));
    let controls = scene.shot(three_quarter());
    let changed = crate::anim::pixels_differing(&plain, &controls);
    assert!(
        changed > 400,
        "the control shapes are drawn ({changed} pixels)"
    );
    let side = scene.shot(perspective([-3.2, 0.9, 0.4], [-0.4, 0.4, 0.5]));
    // Both are checked (and kept for review) before either failure is reported.
    let golden = Golden::from_env();
    let failures: Vec<String> = [
        ("controls_strider", &controls),
        ("controls_strider_side", &side),
    ]
    .into_iter()
    .filter_map(|(name, image)| {
        golden
            .check_on(Some(backend()), "m12_rig", name, image)
            .err()
            .map(|e| format!("{name}: {e}"))
    })
    .collect();
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn rig_debug_view_golden() {
    let Some(_) = crate::anim::device_factory() else {
        return;
    };
    let mut scene = Scene::new();
    scene.overlays(json!({"skeleton": true}));
    let skeleton = scene.shot(three_quarter());
    scene.overlays(json!({"skeleton": true, "rig": {"entities": [scene.strider], "show": ["chains", "targets"]}}));
    let debug = scene.shot(three_quarter());
    let changed = crate::anim::pixels_differing(&skeleton, &debug);
    assert!(
        changed > 200,
        "chains, poles, targets and the reach error are drawn over the skeleton ({changed} pixels)"
    );
    assert_golden_on(Some(backend()), "m12_rig", "rig_debug_strider", &debug);
}

#[test]
fn no_rig_overlay_renders_byte_identical_to_before() {
    let Some(_) = crate::anim::device_factory() else {
        return;
    };
    // Each capture in a fresh engine (deterministic ids), so every one is the same frame of the
    // same scene: a scene's successive captures differ as its frames advance.
    let shot = |rig: Option<&dyn Fn(&Scene) -> Value>| {
        let mut scene = Scene::new();
        let mut overlays = json!({"selection": [scene.strider], "skeleton": true, "gizmo": {"entity": scene.strider}});
        if let Some(rig) = rig {
            overlays["rig"] = rig(&scene);
        }
        scene.overlays(overlays);
        scene.shot(three_quarter())
    };
    let before = shot(None);
    let elsewhere =
        |s: &Scene| json!({"entities": [s.light], "show": ["controls", "chains", "targets"]});
    let nothing = |s: &Scene| json!({"entities": [s.strider], "show": []});
    for (what, rig) in [
        (
            "covering no rigged character",
            &elsewhere as &dyn Fn(&Scene) -> Value,
        ),
        ("showing no part", &nothing),
    ] {
        let after = shot(Some(rig));
        assert_eq!(
            crate::anim::pixels_differing(&before, &after),
            0,
            "a rig overlay {what} changes no pixel"
        );
    }
}

/// M12 12.14: a capture's own `rig` draws the rig overlay without the viewport's, so an agent
/// (which has no `viewport.overlays`) sees the controls; it is what the viewport's would draw.
#[test]
fn capture_rig_draws_the_rig_overlay_without_the_viewports() {
    let Some(_) = crate::anim::device_factory() else {
        return;
    };
    let rig = |s: &Scene| json!({"entities": [s.strider], "show": ["controls", "chains"]});
    // Each capture is a fresh engine's first (a scene's successive captures differ).
    let capture = |params: &dyn Fn(&Scene) -> Value| {
        let mut scene = Scene::new();
        let mut p = json!({"world": "edit", "width": 320, "height": 240, "view": three_quarter()});
        for (k, v) in params(&scene).as_object().unwrap() {
            p[k] = v.clone();
        }
        if let Some(viewport) = p.as_object_mut().unwrap().remove("viewport") {
            scene.overlays(viewport);
        }
        crate::anim::decode(&scene.stage.ok("capture.screenshot", p))
    };
    let plain = capture(&|_| json!({}));
    let own = capture(&|s| json!({"rig": rig(s)}));
    let viewport = capture(&|s| json!({"viewport": {"rig": rig(s)}, "overlays": true}));
    let changed = crate::anim::pixels_differing(&plain, &own);
    assert!(
        changed > 400,
        "the capture draws the rig ({changed} pixels)"
    );
    assert_eq!(
        crate::anim::pixels_differing(&own, &viewport),
        0,
        "the same overlay as the viewport's"
    );
}

#[test]
fn pick_hits_a_control_before_the_mesh_behind_it() {
    let mut scene = Scene::new();
    let [x, y, z] = FOOT_FR;
    let wall = scene.stage.ok(
        "entity.spawn",
        json!({"actor": ACTOR, "components": {
            "Transform": {"translation": [x, y, z - 1.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [6.0, 6.0, 0.2]},
            "MeshRenderer": {"mesh": "builtin:mesh/cube", "material": "builtin:material/default"}}}),
    )["id"]
        .clone();
    let view = perspective([x, y, z + 4.0], FOOT_FR);
    let pick = |scene: &mut Scene, px: u32, py: u32| {
        scene.stage.ok(
            "viewport.pick",
            json!({"view": view, "x": px, "y": py, "width": 200, "height": 150}),
        )
    };
    let unshown = pick(&mut scene, 100, 75);
    assert_eq!(unshown["entity"], wall, "no overlay: the wall: {unshown}");
    assert_eq!(unshown["control"], Value::Null, "{unshown}");

    scene.overlays(json!({"rig": {"entities": [scene.strider], "show": ["chains", "targets"]}}));
    let hidden = pick(&mut scene, 100, 75);
    assert_eq!(
        hidden, unshown,
        "controls that aren't drawn can't be picked"
    );

    scene.overlays(json!({"rig": {"entities": [scene.strider], "show": ["controls"]}}));
    let hit = pick(&mut scene, 100, 75);
    assert_eq!(
        hit["control"],
        json!({"entity": scene.strider, "control": "foot_fr"}),
        "{hit}"
    );
    assert_eq!(hit["entity"], scene.strider, "{hit}");
    let distance = hit["distance"].as_f64().unwrap();
    assert!(
        (distance - 4.0).abs() < 1e-3,
        "the control's own depth: {hit}"
    );
    let beside = pick(&mut scene, 100, 20);
    assert_eq!(beside["control"], Value::Null, "{beside}");
    assert_eq!(
        beside["entity"], wall,
        "away from the control: the wall: {beside}"
    );
}

#[test]
fn control_drag_is_one_undo_step_with_the_human_actor() {
    let mut scene = Scene::new();
    scene.stage.ok(
        "viewport.navigate",
        json!({"preset": "front", "focus": [0.9, 0.0, 0.7]}),
    );
    let before = scene.rig_instance();
    let entries = |scene: &mut Scene| {
        scene.stage.ok("txn.history", json!({}))["entries"]
            .as_array()
            .map_or(0, Vec::len)
    };
    let history = entries(&mut scene);
    let at = |x: f64| json!({"x": x, "y": 150.0, "width": 400.0, "height": 300.0, "actor": HUMAN});
    let mut begin = at(200.0);
    begin["action"] = json!("begin");
    begin["entity"] = scene.strider.clone();
    begin["control"] = json!("foot_fl");
    begin["axis"] = json!("x");
    let grabbed = scene.gizmo(begin);
    assert_eq!(grabbed["axis"], "x", "{grabbed}");
    let start: Vec<f64> = serde_json::from_value(grabbed["translation"].clone()).unwrap();
    assert!(
        (start[0] - 0.9).abs() < 1e-6 && start[1] == 0.0 && (start[2] - 0.7).abs() < 1e-6,
        "the drag starts at the control's value: {grabbed}"
    );
    for x in [230.0, 260.0] {
        let mut step = at(x);
        step["action"] = json!("move");
        scene.gizmo(step);
    }
    scene.gizmo(json!({"action": "end", "actor": HUMAN}));
    let after = scene.rig_instance();
    let moved = &after["controls"]["foot_fl"]["Transform"]["translation"];
    assert!(
        moved[0].as_f64().unwrap() > 1.2,
        "dragging right moves the control along its space's +x: {after}"
    );
    assert_eq!(
        (moved[1].as_f64().unwrap(), moved[2].as_f64().unwrap()),
        (0.0, f64::from(0.7f32)),
        "only x moves: {after}"
    );
    assert_eq!(
        after["controls"].as_object().unwrap().len(),
        1,
        "only the dragged control is written: {after}"
    );
    assert_eq!(entries(&mut scene), history + 1, "one undo step");
    let last = scene.stage.ok("txn.history", json!({}));
    assert!(
        last.to_string().contains(HUMAN),
        "the drag is the human's edit: {last}"
    );
    let transform = scene.stage.ok(
        "component.get",
        json!({"entity": scene.strider, "component": "Transform"}),
    );
    assert_eq!(
        transform["value"]["translation"],
        json!([0.0, 0.0, 0.0]),
        "a control drag never moves the entity"
    );
    scene.stage.ok("txn.undo", json!({"actor": HUMAN}));
    assert_eq!(
        scene.rig_instance(),
        before,
        "undo walks the whole drag back"
    );

    // A rotation control in a bone's space turns and stays a rotation.
    let mut begin = at(200.0);
    begin["action"] = json!("begin");
    begin["entity"] = scene.strider.clone();
    begin["control"] = json!("look");
    begin["axis"] = json!("z");
    begin["mode"] = json!("rotate");
    scene.gizmo(begin);
    let mut step = at(200.0);
    step["action"] = json!("move");
    step["y"] = json!(90.0);
    scene.gizmo(step);
    scene.gizmo(json!({"action": "end", "actor": HUMAN}));
    let turned = scene.rig_instance();
    let q = &turned["controls"]["look"]["Rotation"];
    assert!(
        q.is_array() && q[3].as_f64().unwrap() < 0.9999,
        "the arrow turned: {turned}"
    );

    // A number has no gizmo; an unknown control names the rig's.
    for (control, needle) in [("gain", "no gizmo"), ("fot_fl", "foot_fl")] {
        let mut begin = at(200.0);
        begin["action"] = json!("begin");
        begin["entity"] = scene.strider.clone();
        begin["control"] = json!(control);
        begin["axis"] = json!("x");
        let err = scene.stage.err("viewport.gizmo", begin);
        assert_eq!(err.kind, ApiErrorKind::InvalidParams, "{err:?}");
        assert!(format!("{err:?}").contains(needle), "{control}: {err:?}");
    }
}

#[test]
fn gizmo_without_a_control_is_unchanged() {
    // The same entity drag with and without a rig overlay and a control gizmo elsewhere.
    let drag = |scene: &mut Scene| {
        scene.stage.ok(
            "viewport.navigate",
            json!({"preset": "front", "focus": [0.0, 0.0, 0.0]}),
        );
        let at =
            |x: f64| json!({"x": x, "y": 150.0, "width": 400.0, "height": 300.0, "actor": HUMAN});
        let mut begin = at(200.0);
        begin["action"] = json!("begin");
        begin["entity"] = scene.strider.clone();
        begin["axis"] = json!("x");
        let mut results = vec![scene.gizmo(begin)];
        for x in [230.0, 260.0] {
            let mut step = at(x);
            step["action"] = json!("move");
            results.push(scene.gizmo(step));
        }
        results.push(scene.gizmo(json!({"action": "end", "actor": HUMAN})));
        let transform = scene.stage.ok(
            "component.get",
            json!({"entity": scene.strider, "component": "Transform"}),
        );
        (results, transform)
    };
    let mut plain = Scene::new();
    let expected = drag(&mut plain);
    let mut rigged = Scene::new();
    let before = rigged.rig_instance();
    rigged.overlays(json!({
        "rig": {"entities": [rigged.strider], "show": ["controls", "chains", "targets"]},
        "gizmo": {"entity": rigged.strider},
    }));
    assert_eq!(drag(&mut rigged), expected, "an entity drag is unchanged");
    assert_eq!(rigged.rig_instance(), before, "no control was written");
}
