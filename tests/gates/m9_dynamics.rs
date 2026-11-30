//! M9 gate item 2 (dynamics) on the `door` scene (`examples/m9-photon`): with the door shut and GI
//! settled, the door opens; within 8 frames the indirect light in the camera's room reaches 90% of
//! what it converges to, and with nothing changing it holds within ±1%. Judged per tracing path
//! (`CONCORDIA_CAPS_MASK=ray_tracing` for the software path) against the bars and known gaps in
//! `tests/golden/m4_reference/m9_dynamics_gaps.ron`. Gate item 3 (no leaking) is `m9_fallbacks`'s.

use std::path::Path;

use concordia_tests::known_gap::{GateGaps, judge};
use concordia_tests::scene_build::SceneBuilder;
use serde_json::{Value, json};

const ACTOR: &str = "tool:m9-dynamics";
/// The view's size (Photon gathers at half of it).
const WIDTH: u32 = 320;
const HEIGHT: u32 = 180;
/// Frames GI settles with the door shut before it opens.
const CLOSED_FRAMES: u32 = 96;
/// The plan's response window: frames after the door opens.
const RESPONSE_FRAMES: usize = 8;
/// Frames after the response window before the light counts as converged.
const CONVERGE_FRAMES: u32 = 120;
/// Frames the converged light is watched for drift (nothing changes).
const STABLE_FRAMES: usize = 32;
/// The door shut: a 0.08 m slab centred in the 1.2 × 2.2 m doorway of the 20 cm party wall.
const SHUT: ([f32; 3], [f32; 3]) = ([0.0, 1.1, 0.0], [0.08, 2.2, 1.2]);
/// Exposure for the measurement: with the linear tonemap the room's indirect light stays under
/// white, so the 8-bit view is proportional to it.
const EXPOSURE_EV100: f32 = 1.0;
/// Highest share of the view allowed to clip at white (the measurement must stay linear).
const MAX_CLIPPED: f32 = 0.001;

fn root() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/.."))
}

/// The gate's bars and known gaps.
fn gaps() -> GateGaps {
    let path = root().join("tests/golden/m4_reference/m9_dynamics_gaps.ron");
    GateGaps::from_text(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// Whether Photon traces in hardware here (the device's caps with `CONCORDIA_CAPS_MASK`'s hidden).
fn hardware_tracing() -> bool {
    use concordia_rhi_select::{CAPS_MASK_ENV, choose_from_env, mask_from, probe};
    let backend = choose_from_env(Default::default()).expect("a valid CONCORDIA_BACKEND");
    let mask = mask_from(std::env::var(CAPS_MASK_ENV).ok().as_deref()).expect("a valid mask");
    let caps = probe(backend).expect("a device").masked(&mask);
    caps.ray_tracing && caps.hw_ray_tracing
}

/// The door scene with Photon on, still frames (no temporal resolve) and a linear tonemap.
struct DoorScene {
    b: SceneBuilder,
    door: Value,
}

impl DoorScene {
    fn open() -> Self {
        std::env::set_current_dir(root()).unwrap();
        let project = root().join("examples/m9-photon");
        let mut b = SceneBuilder::open(&project, ACTOR, "m9-dynamics").unwrap();
        b.call(
            "scene.open",
            json!({"path": "scenes/door.scene.ron", "discard": true}),
        )
        .unwrap();
        for (method, params) in [
            ("render.set_temporal", json!({"backend": "off"})),
            ("render.set_shadows", json!({"technique": "vsm"})),
            ("render.set_gi", json!({"technique": "photon"})),
        ] {
            b.call(method, params)
                .unwrap_or_else(|e| panic!("{method}: {e}"));
        }
        let camera = entity(&mut b, "Camera");
        b.call(
            "component.patch",
            json!({"entity": camera, "component": "Camera", "actor": ACTOR,
                "patch": {"tonemap": "Linear", "exposure_ev100": EXPOSURE_EV100}}),
        )
        .unwrap();
        let door = entity(&mut b, "Door");
        Self { b, door }
    }

    /// The door's transform (where the scene stands it open).
    fn door_transform(&mut self) -> Value {
        let got = self
            .b
            .call(
                "component.get",
                json!({"entity": self.door, "component": "Transform"}),
            )
            .unwrap();
        got["value"].clone()
    }

    /// Moves the door to `transform`.
    fn place_door(&mut self, transform: Value) {
        self.b
            .call(
                "component.set",
                json!({"entity": self.door, "component": "Transform", "actor": ACTOR,
                    "value": transform}),
            )
            .unwrap();
    }

    /// One frame of the room's indirect light (`gi_only`): its mean linear luminance.
    fn frame(&mut self) -> f32 {
        use base64::Engine as _;
        let shot = self
            .b
            .call(
                "capture.screenshot",
                json!({"width": WIDTH, "height": HEIGHT, "ui": false, "view_mode": "gi_only",
                    "view": view()}),
            )
            .unwrap();
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(shot["image"]["data_base64"].as_str().unwrap_or_default())
            .unwrap();
        luminance(&concordia_testkit::golden::RgbaImage::from_png(&bytes).unwrap())
    }

    /// `n` frames; the last one's light.
    fn frames(&mut self, n: u32) -> f32 {
        (0..n).fold(0.0, |_, _| self.frame())
    }
}

/// Entity `name`'s id in the open scene.
fn entity(b: &mut SceneBuilder, name: &str) -> Value {
    let rows = b
        .call("query.run", json!({"with": ["Name"], "limit": 1000}))
        .unwrap();
    rows["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|r| r["components"]["Name"] == name)
        .map(|r| r["id"].clone())
        .unwrap_or_else(|| panic!("no {name} in the door scene: {rows}"))
}

/// In the east room (the scene camera's) by the doorway, looking east away from it: every pixel
/// sees the room the light comes into.
fn view() -> Value {
    json!({"eye": [0.6, 1.8, 0.0], "target": [6.0, 0.8, 0.0], "projection": {"Perspective": {
        "fov_y": 1.1, "near": 0.1, "far": 50.0}}})
}

fn srgb_to_linear(c: u8) -> f32 {
    let c = f32::from(c) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// The mean linear luminance of `image`, which must not clip at white.
fn luminance(image: &concordia_testkit::golden::RgbaImage) -> f32 {
    let (mut sum, mut clipped, mut n) = (0.0f64, 0usize, 0usize);
    for p in image.pixels().as_chunks::<4>().0 {
        clipped += usize::from(p[..3].contains(&255));
        let [r, g, b] = [p[0], p[1], p[2]].map(srgb_to_linear);
        sum += f64::from(0.2126 * r + 0.7152 * g + 0.0722 * b);
        n += 1;
    }
    let share = clipped as f32 / n as f32;
    assert!(
        share <= MAX_CLIPPED,
        "{share} of the view clips at white: lower EXPOSURE_EV100"
    );
    (sum / n as f64) as f32
}

/// `value` of the door against bar `bar` on this tracing path: None, or why it fails.
fn verdict(gaps: &GateGaps, hardware: bool, bar: &str, value: f32) -> Option<String> {
    let b = gaps.bar(bar).unwrap();
    match judge(
        "door",
        value,
        b.limit,
        b.gaps(hardware).get("door"),
        gaps.margin,
    ) {
        Ok(note) => {
            println!("{bar} {note}");
            None
        }
        Err(e) => Some(format!("{bar} {e}")),
    }
}

/// After the door opens the room's indirect light reaches 90% of its converged value within 8
/// frames (`response`: 1 − the 8th frame's light / converged ≤ 0.1), and with nothing changing
/// every frame stays within ±1% of the converged value (`stability`: the worst relative drift
/// ≤ 0.01).
#[test]
fn gi_follows_the_door_within_8_frames_and_holds_steady() {
    let hardware = hardware_tracing();
    let path = if hardware { "hardware" } else { "software" };
    let mut s = DoorScene::open();
    let open = s.door_transform();
    let mut shut = open.clone();
    shut["translation"] = json!(SHUT.0);
    shut["scale"] = json!(SHUT.1);
    shut["rotation"] = json!([0.0, 0.0, 0.0, 1.0]);
    s.place_door(shut);
    let closed = s.frames(CLOSED_FRAMES);
    s.place_door(open);
    let response: Vec<f32> = (0..RESPONSE_FRAMES).map(|_| s.frame()).collect();
    s.frames(CONVERGE_FRAMES);
    let window: Vec<f32> = (0..STABLE_FRAMES).map(|_| s.frame()).collect();
    let converged = window.iter().sum::<f32>() / window.len() as f32;
    let after = response[RESPONSE_FRAMES - 1];
    let drift = window
        .iter()
        .map(|v| (v - converged).abs() / converged)
        .fold(0.0f32, f32::max);
    println!(
        "dynamics ({path}): shut {closed:.5}; frames 1–8 after opening {response:.5?}; \
         converged {converged:.5} ({:.1}% after 8 frames, {:.1}% of the change); drift {:.3}%",
        100.0 * after / converged,
        100.0 * (after - closed) / (converged - closed),
        100.0 * drift
    );
    assert!(
        converged > 5.0 * closed.max(1e-4),
        "the open door lets light into the room: {closed} → {converged}"
    );
    let gaps = gaps();
    let failed: Vec<String> = [
        verdict(&gaps, hardware, "response", 1.0 - after / converged),
        verdict(&gaps, hardware, "stability", drift),
    ]
    .into_iter()
    .flatten()
    .collect();
    assert!(failed.is_empty(), "{path}: {failed:#?}");
}

/// The gaps file holds this gate's two bars, and its gaps name the door, each owned by a step.
#[test]
fn m9_dynamics_gaps_name_the_gate_bars() {
    let gaps = gaps();
    let bars: Vec<&str> = gaps.bars.keys().map(String::as_str).collect();
    assert_eq!(bars, ["response", "stability"]);
    for (bar, b) in &gaps.bars {
        for (name, gap) in b.hardware.iter().chain(&b.software) {
            assert_eq!(name, "door", "{bar}: {name} is no gate view");
            assert!(!gap.plan.is_empty(), "{bar}: {name} names its plan step");
        }
    }
}
