//! The `lods` import setting (M21 21.89, ADR-0525): off by default; on, every mesh part without
//! meshlets carries coarser levels of detail with object-space errors.

mod common;

use std::path::Path;

use common::Project;

#[test]
fn lods_setting_builds_levels_only_when_asked() {
    let mut p = Project::new();
    let report = p.sample("BoomBox", "glTF-Binary", "BoomBox.glb");
    let reference = Project::sub(&report, "mesh/BoomBox/0");
    let plain = p.db.load_mesh(&reference).unwrap();
    assert!(plain.lods.is_empty(), "off by default");
    let rel = Path::new("BoomBox/glTF-Binary/BoomBox.glb");
    let sidecar = p.dir.path().join(format!("{}.import.ron", rel.display()));
    let text = std::fs::read_to_string(&sidecar).unwrap();
    let text = text.replacen(
        "\"meshlets\": \"auto\"",
        "\"meshlets\": \"auto\", \"lods\": true",
        1,
    );
    std::fs::write(&sidecar, text).unwrap();
    let again = p.db.import(rel).unwrap();
    let mesh =
        p.db.load_mesh(&Project::sub(&again, "mesh/BoomBox/0"))
            .unwrap();
    assert!(mesh.meshlets.is_empty());
    assert!(!mesh.lods.is_empty(), "lods: true builds levels");
    mesh.validate().unwrap();
    assert_eq!(
        (mesh.positions.clone(), mesh.indices.clone()),
        (plain.positions, plain.indices)
    );
    let extent = (0..3)
        .map(|i| mesh.aabb.1[i] - mesh.aabb.0[i])
        .fold(0.0f32, f32::max);
    for (k, lod) in mesh.lods.iter().enumerate() {
        assert!(lod.indices.len() < mesh.indices.len(), "level {k}");
        assert!(
            lod.error > 0.0 && lod.error < extent,
            "level {k}: {}",
            lod.error
        );
    }
}
