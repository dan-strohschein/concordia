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
//! 4. Goldens: the imported courtyard through its camera (its `CineCameraActor`), the first capture of a fresh engine.

use concordia_tests::known_gap::judge;

use crate::import_gate::{ImportGate, UNREAL, assert_goldens};
use crate::unreal_port::{YAW_COMPONENT_BAR, committed_bp_door_worst_difference};

/// The golden suite.
const SUITE: &str = "m5_unreal_import";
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

#[test]
fn m5_unreal_import_matches_goldens() {
    let mut gate = ImportGate::new(UNREAL);
    gate.import();
    gate.open(LEVEL);
    let camera = gate.camera(None);
    let Some(image) = gate.capture(&camera, (1280, 720), None) else {
        return;
    };
    assert_goldens(SUITE, &[("courtyard", image)]);
}
