//! M5 gate item 5 (`just gate-tests M5`, the plan's "Milestone gate (amended)"): the synthetic
//! Unreal bundle (`tests/fixtures/unreal/sample.ixbundle`, D11).
//!
//! 1. Import: through `import.run` as `agent:gate`, one undoable transaction, a second import
//!    byte-identical, and the report matching its snapshot (`import_gate`, shared with item 2).
//! 2. Bounds within 1 mm of the bundle's oracle: 5.11's `imported_actor_world_bounds_match_unreal_oracle`
//!    and `landscape_heightmap_imported_as_terrain_matching_oracle_bounds` (crate
//!    `concordia-import-unreal`), which `just gate-tests M5` runs by name.
//! 3. BP_Door: 5.12's committed graph checks and its replay passes, the door's yaw within ±0.5°
//!    (`unreal_port::committed_bp_door_worst_difference`), judged by `known_gap::judge`.
//! 4. Goldens: the imported courtyard from above, the first capture of a fresh engine.
//! 5. The sky: through the level's camera, the fraction of the frame left at the clear colour
//!    (no sky in the level, and the engine's fog stops at 100 m), judged against its known gap.

use concordia_core::math::Vec3;
use concordia_render::{Projection, View};
use concordia_tests::known_gap::{GateGaps, judge};
use concordia_tests::read_repo_file;
use serde_json::{Value, json};

use crate::import_gate::{ACTOR, ImportGate, UNREAL, assert_goldens};
use crate::unreal_port::{YAW_COMPONENT_BAR, committed_bp_door_worst_difference};

/// The golden suite.
const SUITE: &str = "m5_unreal_import";
/// The known gaps, the sky bar and its view; a pixel at most this level in every channel is
/// the camera's black clear colour.
const GAPS: &str = "tests/fixtures/unreal/courtyard_known_gaps.ron";
const SKY_BAR: &str = "clear_fraction";
const SKY_VIEW: &str = "courtyard_camera";
const CLEAR_LEVEL: u8 = 2;
/// The imported level.
const LEVEL: &str = "imported/courtyard/scenes/Courtyard.scene.ron";

#[test]
fn m5_unreal_import_is_one_undoable_reproducible_transaction_with_snapshot() {
    let mut gate = ImportGate::new(UNREAL);
    let written = gate.assert_one_undoable_reproducible_import();
    for file in [
        "scenes/Courtyard.scene.ron",
        "import-report.ron",
        "import-provenance.ron",
    ] {
        let path = format!("{}/{file}", UNREAL.dest);
        assert!(written.contains_key(&path), "{path}: {:?}", written.keys());
    }
    insta::assert_snapshot!(
        "m5_unreal_import_report",
        gate.read_written("import-report.ron")
    );
}

#[test]
fn m5_unreal_import_bp_door_replays_within_half_a_degree() {
    let worst = committed_bp_door_worst_difference() as f32;
    let line = judge(
        "bp_door_yaw_component",
        worst,
        YAW_COMPONENT_BAR as f32,
        None,
        0.0,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    println!("{line}");
}

/// The level's own camera sees sky above the horizon; the level has no sky (no sky atmosphere or
/// sky sphere, a captured-scene sky light), and Unreal's exponential height fog covers the sky to
/// infinity while the engine's froxel fog reaches `[render.fog] max_distance` (100 m), so the sky
/// stays the camera's clear colour. Judged as the fraction of the frame at the clear colour,
/// against none, with its known gap. It measures fog alone, so post is off on the imported camera
/// first (M16 16.7c): the volume's threshold-0 bloom spreads the lit courtyard into the black sky,
/// and its auto exposure rescales it, both of which hide the clear colour without any fog.
#[test]
fn m5_unreal_import_sky_is_covered_by_fog() {
    let mut gate = level();
    let camera = gate.camera(None);
    post_off(&mut gate, &camera);
    let Some(image) = gate.capture(&camera, (1280, 720), None) else {
        return;
    };
    let clear = image
        .pixels()
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[..3].iter().all(|c| *c <= CLEAR_LEVEL))
        .count() as f32
        / (image.width() * image.height()) as f32;
    let gaps = GateGaps::from_text(&read_repo_file(GAPS)).unwrap();
    let bar = gaps.bar(SKY_BAR).unwrap();
    let line = judge(
        SKY_VIEW,
        clear,
        bar.limit,
        bar.software.get(SKY_VIEW),
        gaps.margin,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    println!("{line}");
}

/// Golden: the courtyard from above, framed on its ground (no sky in view, see
/// [`m5_unreal_import_sky_is_covered_by_fog`]), the first capture of a fresh engine.
#[test]
fn m5_unreal_import_matches_goldens() {
    let mut gate = level();
    let view = serde_json::to_value(View {
        eye: Vec3::new(0.0, 14.0, 6.0),
        target: Vec3::new(0.0, 0.0, 1.0),
        projection: Projection::default(),
    })
    .unwrap();
    let Some(image) = gate.capture_view(&view, (1280, 720)) else {
        return;
    };
    assert_goldens(SUITE, &[("courtyard", image)]);
}

/// Turns `camera`'s bloom off and its exposure to Manual at its own `exposure_ev100`.
fn post_off(gate: &mut ImportGate, camera: &Value) {
    gate.ok(
        "component.patch",
        json!({"actor": ACTOR, "entity": camera, "component": "Camera",
            "patch": {"bloom": {"intensity": 0.0}, "exposure": {"mode": "Manual"}}}),
    );
}

/// A fresh engine with the bundle imported and its level open.
fn level() -> ImportGate {
    let mut gate = ImportGate::new(UNREAL);
    gate.import();
    gate.open(LEVEL);
    gate
}
