//! M9 gate: the fallbacks (gate items 3, 4 and 7's "probes where the caps can't run it"; P3, P8).
//! Each runs in one process with its features hidden through `Project::with_caps_mask`, whatever
//! `CONCORDIA_CAPS_MASK` says:
//! - Photon asked for on each device runs the tier its caps allow (high with hardware ray tracing,
//!   medium on the distance-field tracer with ray tracing masked, probe GI without 3D textures),
//!   says why it fell back, and its indirect light on the door scene meets the quality bar;
//! - no light leaks through the door scene's 20 cm walls (the door closed) on either tracing path;
//! - without 3D textures the fog hall renders (its fog skipped) rather than failing.

use std::path::Path;

use concordia_rhi::CapsMask;
use concordia_tests::scene_build::SceneBuilder;
use serde_json::{Value, json};

/// Frames Photon renders at a view before it is read (its gather blends over frames; as
/// `m9_quality`'s).
const SETTLE_FRAMES: u32 = 64;

/// The leak bar's ε: the dark side's gathered irradiance at most this fraction of the lit side's
/// (the plan's `no_light_leaks_through_20cm_walls`, as M9 9.6a set it).
const LEAK_EPSILON: f32 = 0.01;

/// The door scene's indirect-only references (M9 9.6c).
const DOOR_VIEWS: [&str; 2] = ["m9_door_eye_indirect", "m9_door_iso_indirect"];

fn root() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/.."))
}

/// The device's capabilities with `mask` hidden, or `None` without a GPU.
fn caps(mask: &CapsMask) -> Option<concordia_rhi::RhiCaps> {
    use concordia_rhi_select::{choose_from_env, probe};
    let backend = choose_from_env(Default::default()).ok()?;
    probe(backend).ok().map(|c| c.masked(mask))
}

/// A GI fallback configuration: the features hidden, and what must run there.
struct Fallback {
    name: &'static str,
    mask: CapsMask,
    technique: &'static str,
    tier: &'static str,
    /// Words `tier_reason` must hold (None: no fallback, so no reason).
    reason: Option<&'static str>,
}

/// The device's fallback paths: hardware ray tracing (only where the device has it), the
/// software path, and no 3D textures.
fn fallbacks() -> Vec<Fallback> {
    let full = CapsMask::default();
    let mut paths = Vec::new();
    if caps(&full).is_some_and(|c| c.ray_tracing && c.hw_ray_tracing) {
        paths.push(Fallback {
            name: "hardware",
            mask: full,
            technique: "photon",
            tier: "high",
            reason: None,
        });
    }
    paths.push(Fallback {
        name: "software",
        mask: CapsMask {
            ray_tracing: true,
            ..CapsMask::default()
        },
        technique: "photon",
        tier: "medium",
        reason: None,
    });
    paths.push(Fallback {
        name: "no 3D textures",
        mask: CapsMask {
            texture_3d: true,
            ..CapsMask::default()
        },
        technique: "probes",
        tier: "low",
        reason: Some("3D textures"),
    });
    paths
}

/// The quality gate's indirect bar (`m9_quality_gaps.ron`).
fn indirect_limit() -> f32 {
    let text =
        std::fs::read_to_string(root().join("tests/golden/m4_reference/m9_quality_gaps.ron"))
            .unwrap();
    let gaps = concordia_tests::known_gap::GateGaps::from_text(&text).unwrap();
    gaps.bar("indirect").unwrap().limit
}

/// Photon asked for (the device's default tier) on each fallback path: what ran is that path's
/// technique and tier (with its reason when it fell back), and the door's indirect light meets
/// the quality bar (mean FLIP ≤ 0.08 against the path tracer) in both views.
#[test]
fn photon_falls_back_by_the_caps_and_still_lights_the_door() {
    if caps(&CapsMask::default()).is_none() {
        return;
    }
    std::env::set_current_dir(root()).unwrap();
    let limit = indirect_limit();
    let mut failed = Vec::new();
    for path in fallbacks() {
        for name in DOOR_VIEWS {
            let (image, reference, stats) = concordia_tests::reference::render_masked(
                name,
                &root().join("tests/golden"),
                ("vsm", Some(json!({"technique": "photon"}))),
                SETTLE_FRAMES,
                &path.mask,
            )
            .unwrap_or_else(|e| panic!("{} {name}: {e}", path.name));
            let gi = &stats["frame"]["gi"];
            println!(
                "fallback {} {name}: ran {} at {} ({})",
                path.name, gi["technique"], gi["tier"], gi["tier_reason"]
            );
            assert_eq!(gi["technique"], path.technique, "{}: {gi}", path.name);
            assert_eq!(gi["tier"], path.tier, "{}: {gi}", path.name);
            match path.reason {
                Some(words) => assert!(
                    gi["tier_reason"]
                        .as_str()
                        .is_some_and(|r| r.contains(words)),
                    "{}: says why it fell back: {gi}",
                    path.name
                ),
                None => assert!(gi["tier_reason"].is_null(), "{}: {gi}", path.name),
            }
            concordia_tests::reference::keep(
                "m9_fallbacks",
                &format!("{name}_{}", path.name.replace(' ', "_")),
                &reference,
                &image,
            );
            let score = concordia_testkit::golden::flip_score(&reference, &image).unwrap();
            let verdict = concordia_tests::known_gap::judge(name, score.mean, limit, None, 0.0);
            println!("fallback {} {verdict:?}", path.name);
            if let Err(e) = verdict {
                failed.push(format!("{}: {e}", path.name));
            }
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

/// A view of the door scene from inside one room, looking at the party wall.
struct Look {
    eye: [f32; 3],
    target: [f32; 3],
}

/// The west (lit) room's view of the party wall and the closed door.
const LIT_SIDE: Look = Look {
    eye: [-5.4, 1.6, 2.0],
    target: [0.0, 1.1, -0.3],
};

/// The east room's view of the same wall from behind it.
const DARK_SIDE: Look = Look {
    eye: [5.4, 1.6, 2.0],
    target: [0.0, 1.1, -0.3],
};

/// The leak test's image size, and the exposure both sides are seen at (EV100; the lit side's
/// gathered light stays under white).
const LEAK_SIZE: (u32, u32) = (320, 180);
const LEAK_EV100: f32 = 5.0;

/// sRGB-encoded 8-bit to linear.
fn linear(v: u8) -> f32 {
    let c = f32::from(v) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// The door scene on a device with `mask` hidden, Photon at the device's default tier, the door
/// closed (a 0.08 × 2.2 × 1.2 m slab filling the doorway), and the scene camera seeing GI's
/// gathered irradiance linearly (no tone curve) at one exposure for both sides.
fn closed_door(mask: CapsMask) -> SceneBuilder {
    let project = root().join("examples/m9-photon");
    let mut b = SceneBuilder::open_masked(&project, "tool:m9-gate", "m9-gate", mask).unwrap();
    b.call(
        "scene.open",
        json!({"path": "scenes/door.scene.ron", "discard": true}),
    )
    .unwrap();
    let door = entity(&mut b, "Door");
    b.call(
        "component.patch",
        json!({"entity": door, "component": "Transform",
            "patch": {"translation": [0.0, 1.1, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0],
                "scale": [0.08, 2.2, 1.2]}}),
    )
    .unwrap();
    let camera = entity(&mut b, "Camera");
    b.call(
        "component.patch",
        json!({"entity": camera, "component": "Camera",
            "patch": {"tonemap": "Linear", "exposure_ev100": LEAK_EV100}}),
    )
    .unwrap();
    for (method, params) in [
        ("render.set_temporal", json!({"backend": "off"})),
        ("render.set_shadows", json!({"technique": "vsm"})),
        ("render.set_gi", json!({"technique": "photon"})),
    ] {
        b.call(method, params).unwrap();
    }
    b
}

/// The id of the entity named `name` in the open scene.
fn entity(b: &mut SceneBuilder, name: &str) -> String {
    let rows = b
        .call(
            "query.run",
            json!({"with": ["Name"], "where": [{"path": "Name", "op": "eq", "value": name}]}),
        )
        .unwrap();
    rows["rows"][0]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("the scene has {name}: {rows}"))
        .to_owned()
}

/// GI's gathered irradiance seen from `look` after Photon settles there (the `screen_gather`
/// view, linear, exposed): its mean over the frame, and the fraction of pixels at white.
fn gathered(b: &mut SceneBuilder, look: &Look) -> (f32, f32) {
    use base64::Engine as _;
    let params = json!({"width": LEAK_SIZE.0, "height": LEAK_SIZE.1, "ui": false,
        "view_mode": "screen_gather",
        "view": {"eye": look.eye, "target": look.target, "projection": {"Perspective": {
            "fov_y": 1.1, "near": 0.1, "far": 50.0}}}});
    let mut shot = Value::Null;
    for _ in 0..SETTLE_FRAMES {
        shot = b.call("capture.screenshot", params.clone()).unwrap();
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(shot["image"]["data_base64"].as_str().unwrap())
        .unwrap();
    let image = concordia_testkit::golden::RgbaImage::from_png(&bytes).unwrap();
    let pixels = image.pixels().as_chunks::<4>().0;
    let n = pixels.len() as f32;
    let (mut sum, mut white) = (0.0, 0.0);
    for p in pixels {
        sum += (linear(p[0]) + linear(p[1]) + linear(p[2])) / 3.0;
        if p[..3].contains(&255) {
            white += 1.0;
        }
    }
    (sum / n, white / n)
}

/// Gate item 3 on both tracing paths (item 4): with the door closed, the east room's gathered
/// irradiance behind the 20 cm party wall stays under ε (1%) of the lit west room's.
#[test]
fn no_light_leaks_through_the_door_scenes_20cm_walls() {
    if caps(&CapsMask::default()).is_none() {
        return;
    }
    let mut failed = Vec::new();
    for path in fallbacks().into_iter().filter(|p| p.technique == "photon") {
        let mut b = closed_door(path.mask);
        let (lit, lit_white) = gathered(&mut b, &LIT_SIDE);
        let (dark, _) = gathered(&mut b, &DARK_SIDE);
        let stats = b.call("render.stats", json!({})).unwrap();
        println!(
            "leak {}: lit {lit:.5} (white {:.2}%), dark {dark:.6} = {:.4}% of lit; GI {} at {}",
            path.name,
            lit_white * 100.0,
            100.0 * dark / lit,
            stats["frame"]["gi"]["technique"],
            stats["frame"]["gi"]["tier"]
        );
        assert_eq!(stats["frame"]["gi"]["tier"], path.tier, "{}", path.name);
        assert!(
            lit > 0.02,
            "{}: the lit side gathers light: {lit}",
            path.name
        );
        assert!(
            lit_white < 0.01,
            "{}: the lit side stays under white at EV {LEAK_EV100}: {lit_white}",
            path.name
        );
        if dark > LEAK_EPSILON * lit {
            failed.push(format!(
                "{}: the dark side gathers {dark} through the wall, over ε {LEAK_EPSILON} × the lit side's {lit}",
                path.name
            ));
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

/// Without 3D textures there is no froxel volume, so the fog hall renders without its fog (and
/// with probe GI) rather than failing: the fog is skipped, everything else draws.
#[test]
fn fog_hall_renders_without_3d_textures() {
    if caps(&CapsMask::default()).is_none() {
        return;
    }
    std::env::set_current_dir(root()).unwrap();
    let mask = CapsMask {
        texture_3d: true,
        ..CapsMask::default()
    };
    let (image, _, stats) = concordia_tests::reference::render_masked(
        "m9_fog_hall_eye",
        &root().join("tests/golden"),
        ("vsm", Some(json!({"technique": "photon"}))),
        2,
        &mask,
    )
    .unwrap_or_else(|e| panic!("the fog hall renders without 3D textures: {e}"));
    assert_eq!(stats["frame"]["gi"]["tier"], "low", "{stats}");
    let lit = image
        .pixels()
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[..3] != [0, 0, 0])
        .count();
    assert!(
        lit * 2 > image.pixels().len() / 4,
        "the hall is drawn: {lit} pixels lit"
    );
}
