//! `AssetDb::uv_layout` (M15 15.4d) on a real model: the Fox's generated `uv1`, laid out as the
//! chart mask an agent paints over. Set `CONCORDIA_UV_LAYOUT_EXAMPLE=<file.png>` to keep the PNG.

mod common;

use std::path::Path;

use common::Project;
use concordia_assets::{LAYOUT_COVERED, LayoutSize, Sidecar, UvSet};
use concordia_uv_metrics::{MetricSettings, UvMesh, measure, touched_texels};
use serde_json::json;

#[test]
fn fox_uv1_layout_marks_every_chart_texel() {
    let mut p = Project::new();
    p.sample("Fox", "glTF-Binary", "Fox.glb");
    let source = Path::new("Fox/glTF-Binary/Fox.glb");
    let sidecar_path = Sidecar::path_for(&p.dir.path().join(source));
    let mut sidecar = Sidecar::read(&sidecar_path).unwrap();
    sidecar.settings["uv1"] = json!("generate");
    sidecar.write(&sidecar_path).unwrap();
    let report = p.db.import(source).unwrap();
    let sub = report
        .sub_assets
        .keys()
        .find(|k| k.starts_with("mesh/"))
        .expect("the Fox has a mesh")
        .clone();
    let part = Project::sub(&report, &sub);
    let mesh = p.db.load_mesh(&part).unwrap();
    assert!(!mesh.uv1.is_empty(), "uv1 was generated");

    let layout =
        p.db.uv_layout(&part, UvSet::Uv1, LayoutSize::DEFAULT)
            .unwrap();
    if let Ok(out) = std::env::var("CONCORDIA_UV_LAYOUT_EXAMPLE") {
        std::fs::write(out, &layout.png).unwrap();
    }
    let png = image::load_from_memory(&layout.png).unwrap().to_rgb8();
    assert_eq!(png.dimensions(), (1024, 1024));
    let corners: Vec<[[f32; 2]; 3]> = mesh
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|t| t.map(|i| mesh.uv1[i as usize]))
        .collect();
    let touched = touched_texels(&corners, 1024).unwrap();
    for (i, (pixel, t)) in png.pixels().zip(&touched).enumerate() {
        assert_eq!(pixel.0[0] != 0, *t, "texel {i}");
        assert_eq!(pixel.0[1] == LAYOUT_COVERED, *t, "texel {i}");
    }
    let uv_mesh = UvMesh {
        positions: &mesh.positions,
        indices: &mesh.indices,
        uvs: &mesh.uv1,
    };
    let metrics = measure(&uv_mesh, &MetricSettings::default()).unwrap();
    assert_eq!(layout.legend.len() as u32, metrics.charts);
    let lo = mesh.aabb.0.map(f64::from);
    let hi = mesh.aabb.1.map(f64::from);
    for chart in &layout.legend {
        let inside =
            (0..3).all(|k| lo[k] - 1e-3 <= chart.centroid[k] && chart.centroid[k] <= hi[k] + 1e-3);
        assert!(inside, "{chart:?} inside {lo:?}..{hi:?}");
    }
}
