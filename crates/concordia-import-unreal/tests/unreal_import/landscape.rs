//! Landscapes → terrain: heights, layers, and lowering to a heightfield collider, chunked meshes
//! and a four-layer splat material. Bounds against the oracle are in `bundle.rs`.

use concordia_interchange::lower::PlannedContent;
use concordia_interchange::{Axis, IxComponent, IxTerrainGrid};

use crate::common::*;

#[test]
fn landscape_heightmap_imported_as_terrain_matching_oracle_bounds() {
    let doc = sample();
    let land = node(&doc, "Landscape_1");
    assert_eq!(land.transform.translation, [2500.0, -3200.0, 0.0]);
    assert_eq!(
        land.transform.scale, [1.0; 3],
        "the scale is baked into the terrain"
    );
    let t = find(land, |c| match c {
        IxComponent::Terrain(t) => Some(t),
        _ => None,
    });
    assert_eq!(
        t.grid,
        Some(IxTerrainGrid {
            columns: 65,
            rows: 65
        })
    );
    assert_eq!(t.size, [6400.0, 6400.0]);
    assert_eq!(t.axes, Some([Axis::PosX, Axis::PosY]));
    assert!(close(t.height_base, -25600.0, 1e-9));
    assert!(close(t.height_scale, 32767.0 / 128.0 * 100.0, 1e-9));
    let names: Vec<_> = t
        .layers
        .iter()
        .map(|l| l.weightmap.as_ref().unwrap().as_str())
        .collect();
    assert_eq!(
        names,
        [
            format!("{ACTOR}Landscape_1:weightmap:Grass"),
            format!("{ACTOR}Landscape_1:weightmap:Dirt")
        ]
    );
    let albedo = t.layers[1].albedo.as_ref().unwrap();
    assert!(albedo.texture.as_str().contains("T_Dirt_D"));
    assert_eq!(t.layers[0].tile_size, [100.0, 100.0], "one tile per quad");

    // Lowered: chunk meshes, the splat material with its mix maps, and a heightfield collider.
    let plan = lowered(&doc, &sample_root());
    let paths: Vec<&str> = plan.files.iter().map(|f| f.path.as_str()).collect();
    let chunks = paths
        .iter()
        .filter(|p| p.contains("/terrain/") && p.ends_with(".glb"))
        .count();
    assert_eq!(chunks, 4, "64 × 64 quads in 32-quad chunks: {paths:#?}");
    let mixes = paths
        .iter()
        .filter(|p| p.contains("/terrain/") && p.ends_with(".png"))
        .count();
    assert_eq!(mixes, 1, "two layers need one mix map");
    let splat = plan
        .files
        .iter()
        .find(|f| f.path.ends_with(".terrain_splat4.material.ron"))
        .expect("the splat material");
    let PlannedContent::Text(text) = &splat.content else {
        panic!()
    };
    assert!(
        text.contains("Horizontal") && text.contains("mix_texture"),
        "{text}"
    );
    let covered = plan.coverage.iter().any(|c| {
        c.source.object.ends_with("Landscape_1")
            && c.outcome == concordia_interchange::CoverageOutcome::Mapped
    });
    assert!(covered, "the terrain is mapped, not reported");
    assert!(
        !plan.report.entries.iter().any(|e| e.feature == "Terrain"),
        "{:#?}",
        plan.report.entries
    );
}
