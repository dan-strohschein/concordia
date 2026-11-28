//! Welding: imported meshes split vertices along hard edges and UV seams, which leaves them
//! open to the cutter. Vertices at the same position become one.

use manifold_sys::safe::Mesh;

/// `mesh` with vertices at bit-identical positions merged (first occurrence first).
pub fn weld(mesh: &Mesh) -> Mesh {
    let welded = concordia_assets::weld_positions(&mesh.positions);
    let triangles = mesh
        .triangles
        .iter()
        .map(|t| t.map(|i| welded.remap.get(i as usize).copied().unwrap_or(u32::MAX)))
        .collect();
    Mesh {
        positions: welded.positions,
        triangles,
    }
}
