//! M16's gate (post-processing): what no step test covers. Items 1, 3, 4 and 5 (CPU references,
//! energy, flicker, convergence), the effects' off-is-bit-for-bit tests, 16.7c's importer
//! mappings (item 7) and M9's quality and fallback gates (item 8) are selected by `just
//! gate-tests M16`'s `extra` arm; `concordia new`'s defaults (item 6) are `concordia-cli`'s
//! `new_project_renders_with_bloom_and_auto_exposure`. Item 2's pinned scenes are here: every
//! scene whose tests compare radiometry pins bloom and exposure (ADR-0345), so it renders bit for
//! bit as it did before `Camera::default()` turned bloom and auto-exposure on.

use std::path::Path;

use concordia_render::{Bloom, Camera, Exposure, ExposureMode};
use concordia_testkit::golden::RgbaImage;
use concordia_tests::scene_build::SceneBuilder;
use serde_json::{Value, json};

/// The committed scenes pinned post-off by `concordia fmt --pin-post-off` (16.8's sorted list in
/// the plan's As built: the M1 golden and state hash, M4's lighting, canyon and culling scenes,
/// M8's quarry, M9's atrium (its perf scenes too), door and gallery, M10's shadow scenes and
/// M12's rig scenes).
pub(crate) const PINNED: [&str; 23] = [
    "examples/m1-physics-stack/scenes/stack.scene.ron",
    "examples/m4-canyon/scenes/canyon.scene.ron",
    "examples/m4-lighting/scenes/cornell_spell.scene.ron",
    "examples/m4-lighting/scenes/iso_arena.scene.ron",
    "examples/m4-lighting/scenes/point_seams.scene.ron",
    "examples/m4-lighting/scenes/spell_arena_256.scene.ron",
    "examples/m4-lighting/scenes/spell_arena_direct.scene.ron",
    "examples/m4-lighting/scenes/spell_arena_soft.scene.ron",
    "examples/m4-lighting/scenes/sun_courtyard.scene.ron",
    "examples/m4-lighting/scenes/sun_courtyard_soft.scene.ron",
    "examples/m8-quarry/scenes/quarry.scene.ron",
    "examples/m9-photon/scenes/atrium.scene.ron",
    "examples/m9-photon/scenes/door.scene.ron",
    "examples/m9-photon/scenes/gallery.scene.ron",
    "examples/m10-shadows/scenes/glass_hall.scene.ron",
    "examples/m10-shadows/scenes/lantern_hall.scene.ron",
    "examples/m10-shadows/scenes/rubble.scene.ron",
    "examples/m10-shadows/scenes/spell_arena.scene.ron",
    "examples/m12-rig/scenes/crane.scene.ron",
    "examples/m12-rig/scenes/crowd.scene.ron",
    "examples/m12-rig/scenes/mannequin.scene.ron",
    "examples/m12-rig/scenes/reed.scene.ron",
    "examples/m12-rig/scenes/strider.scene.ron",
];

/// Showcase scenes that take the full defaults (the dark room and fog hall); their goldens are
/// re-blessed once. Tests that compare their radiometry pin them in the harness
/// (`concordia_tests::post_pin`).
pub(crate) const SHOWCASE: [&str; 2] = [
    "examples/m9-photon/scenes/dark_room.scene.ron",
    "examples/m9-photon/scenes/fog_hall.scene.ron",
];

/// Lamplight's night scenes: the default bloom and auto-exposure, with `min_ev100` authored at
/// the camera's manual EV, so the eye can darken for bright lamps but never adapt the night into
/// day (ADR-0345's pattern for dark-by-intent games).
pub(crate) const NIGHT: [&str; 2] = [
    "examples/m2-lamplight/scenes/harbour_watch.scene.ron",
    "examples/m2-lamplight/scenes/town.scene.ron",
];

/// Sparx's scenes: lit in the dark, so they keep the default bloom but author Manual exposure at
/// their own EV (as Unreal artists set min = max), which auto-exposure would lift to a white
/// field (ADR-0345).
pub(crate) const SPARX: [&str; 7] = [
    "examples/m11-sparx/scenes/brazier_hall.scene.ron",
    "examples/m11-sparx/scenes/campfire.scene.ron",
    "examples/m11-sparx/scenes/comet_trail.scene.ron",
    "examples/m11-sparx/scenes/glass_and_fog.scene.ron",
    "examples/m11-sparx/scenes/million_motes.scene.ron",
    "examples/m11-sparx/scenes/shard_burst.scene.ron",
    "examples/m11-sparx/scenes/spark_fountain.scene.ron",
];

fn root() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/.."))
}

/// Every camera of the scene file at `path` (repository-relative).
fn cameras(path: &str) -> Vec<Camera> {
    let text = std::fs::read_to_string(root().join(path)).unwrap_or_else(|e| panic!("{path}: {e}"));
    let found = concordia_scene::read_components::<Camera>(&text, "Camera")
        .unwrap_or_else(|e| panic!("{path}: {e}"));
    assert!(!found.is_empty(), "{path} has a camera");
    found.into_iter().map(|(_, camera)| camera).collect()
}

/// The bloom and exposure every camera had before the flip (16.1's and 16.2's defaults).
fn pre_flip() -> (Bloom, Exposure) {
    let bloom = Bloom {
        intensity: 0.0,
        threshold: 0.0,
        knee: 0.5,
        radius: 1.0,
        ..Bloom::default()
    };
    let exposure = Exposure {
        mode: ExposureMode::Manual,
        compensation: 0.0,
    };
    (bloom, exposure)
}

/// Gate item 2: each pinned scene names bloom off and Manual exposure, whatever the defaults.
#[test]
fn m16_pinned_scenes_hold_post_off() {
    for path in PINNED {
        for camera in cameras(path) {
            assert!(!camera.bloom.is_on(), "{path}: bloom pinned off");
            assert_eq!(
                camera.exposure,
                pre_flip().1,
                "{path}: Manual, no compensation"
            );
        }
    }
}

/// Gate item 6 on the showcase: these scenes don't pin, so they bloom and auto-expose.
#[test]
fn m16_showcase_scenes_take_the_defaults() {
    let defaults = Camera::default();
    assert!(defaults.bloom.is_on(), "bloom is on by default");
    assert!(
        defaults.exposure.auto().is_some(),
        "auto-exposure by default"
    );
    for path in SHOWCASE {
        for camera in cameras(path) {
            assert_eq!(camera.bloom, defaults.bloom, "{path}: default bloom");
            assert_eq!(
                camera.exposure, defaults.exposure,
                "{path}: default exposure"
            );
        }
    }
}

/// Lamplight auto-exposes no brighter than its authored night.
#[test]
fn m16_night_scenes_never_adapt_above_their_authored_ev() {
    let defaults = Camera::default();
    for path in NIGHT {
        for camera in cameras(path) {
            assert_eq!(camera.bloom, defaults.bloom, "{path}: default bloom");
            let auto = camera.exposure.auto().expect("auto-exposure");
            assert_eq!(
                auto.min_ev100, camera.exposure_ev100,
                "{path}: min is the night's EV"
            );
            let rest = concordia_render::AutoExposure {
                min_ev100: defaults.exposure.auto().unwrap().min_ev100,
                ..*auto
            };
            assert_eq!(
                &rest,
                defaults.exposure.auto().unwrap(),
                "{path}: the rest default"
            );
            assert_eq!(camera.exposure.compensation, 0.0);
        }
    }
}

/// The Sparx scenes bloom by default and expose by hand.
#[test]
fn m16_sparx_scenes_bloom_and_expose_by_hand() {
    for path in SPARX {
        for camera in cameras(path) {
            assert_eq!(
                camera.bloom,
                Camera::default().bloom,
                "{path}: default bloom"
            );
            assert_eq!(
                camera.exposure,
                pre_flip().1,
                "{path}: Manual, no compensation"
            );
        }
    }
}

/// A fresh engine on the M9 project with the atrium (pinned) open, its camera's bloom and
/// exposure replaced by `post` when given; its first frame. Fresh engines, so Photon's first
/// frame is compared with Photon's first frame.
fn atrium(post: Option<(Bloom, Exposure)>) -> RgbaImage {
    let project = root().join("examples/m9-photon");
    let mut b = SceneBuilder::open(&project, "tool:m16-gate", "m16-gate").unwrap();
    b.call(
        "scene.open",
        json!({"path": "scenes/atrium.scene.ron", "discard": true}),
    )
    .unwrap();
    if let Some((bloom, exposure)) = post {
        let rows = b.rows(&["Camera"]).unwrap();
        let camera = rows[0]["id"]
            .as_str()
            .expect("the atrium's camera")
            .to_owned();
        let patch: Value = json!({"bloom": bloom, "exposure": exposure});
        b.call(
            "component.patch",
            json!({"entity": camera, "component": "Camera", "patch": patch}),
        )
        .unwrap();
    }
    b.screenshot(json!({"width": 192, "height": 108})).unwrap()
}

/// Whether a device runs here (GPU tests skip without one unless `CONCORDIA_REQUIRE_GPU=1`).
fn gpu() -> bool {
    use concordia_rhi_select::{choose_from_env, probe};
    let found = choose_from_env(Default::default()).is_ok_and(|b| probe(b).is_ok());
    assert!(
        found || !concordia_testkit::gpu_required(),
        "CONCORDIA_REQUIRE_GPU=1 but no device"
    );
    found
}

/// Gate item 2: a pinned reference scene renders bit for bit as with the pre-flip camera, and
/// the new defaults would change it (so the pin, not the defaults, keeps it).
#[test]
fn m16_a_pinned_scene_renders_bit_for_bit_as_before_the_flip() {
    if !gpu() {
        return;
    }
    let pinned = atrium(None);
    let before = atrium(Some(pre_flip()));
    assert!(
        pinned.pixels() == before.pixels(),
        "the pinned atrium is the pre-flip image bit for bit"
    );
    let defaults = Camera::default();
    let flipped = atrium(Some((defaults.bloom, defaults.exposure)));
    assert!(
        flipped.pixels() != pinned.pixels(),
        "with the defaults (bloom and auto-exposure on) the atrium would change"
    );
}
