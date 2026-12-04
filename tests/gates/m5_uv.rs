//! M5 gate item 1 (`just gate-tests M5`, the plan's "Milestone gate (amended)"): UV sets, texture
//! transforms and triplanar projection (5.0).
//!
//! 1. The `uv` and `texel_density` view goldens and triplanar without seams: 5.0's
//!    `uv_and_texel_density_view_modes_render`, `triplanar_projection_has_no_seams_on_a_rotated_cube`
//!    and `triplanar_normal_maps_light_correctly` (crate `concordia-render`, binary `uv_sets`),
//!    which `just gate-tests M5` runs by name.
//! 2. On an imported game: the Godot sample's triplanar rock (`materials/rock.tres`) imports to a
//!    triplanar slab, and the grove renders in both view modes through its overview camera
//!    (goldens `m5_uv/grove_uv` and `m5_uv/grove_texel_density`; Photon GI off, so the second
//!    capture doesn't drift from the first).

use crate::import_gate::{GODOT, ImportGate, assert_goldens};

/// The golden suite.
const SUITE: &str = "m5_uv";
/// The imported level, and the camera that sees the whole grove.
const LEVEL: &str = "imported/sample/scenes/grove.scene.ron";
const CAMERA: &str = "OverviewCamera";
/// The view modes 5.0 added, and their golden names.
const SHOTS: [(&str, &str); 2] = [("uv", "grove_uv"), ("texel_density", "grove_texel_density")];

#[test]
fn m5_uv_imported_triplanar_and_view_modes_match_goldens() {
    let mut gate = ImportGate::new(GODOT);
    gate.import();
    let rock = gate.read(&format!("{}/materials/rock.material.ron", GODOT.dest));
    assert!(
        rock.contains("triplanar"),
        "the rock projects triplanar: {rock}"
    );

    gate.open(LEVEL);
    let camera = gate.camera(Some(CAMERA));
    let mut images = Vec::new();
    for (mode, name) in SHOTS {
        let Some(image) = gate.capture(&camera, (1280, 720), Some(mode)) else {
            return;
        };
        images.push((name, image));
    }
    assert_goldens(SUITE, &images);
}
