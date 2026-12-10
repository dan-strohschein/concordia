//! Mesh finishing: bounds, missing normals and UVs, MikkTSpace tangents, validation.
//! UVs follow glTF's convention (V points down); importers of V-up formats flip V first.

use concordia_assets::MeshData;
pub use concordia_assets::generate_tangents;

/// Fills what the source left out (bounds; smooth normals; zero UVs; tangents) and validates.
pub fn finish_mesh(mesh: &mut MeshData) -> Result<(), String> {
    let n = mesh.positions.len();
    mesh.aabb = MeshData::compute_aabb(&mesh.positions);
    if mesh.normals.len() != n {
        mesh.normals = concordia_assets::vertex_normals(&mesh.positions, &mesh.indices);
    }
    if mesh.uv0.len() != n {
        mesh.uv0 = vec![[0.0; 2]; n];
    }
    if mesh.tangents.len() != n {
        generate_tangents(mesh)?;
    }
    mesh.validate().map_err(|e| e.to_string())
}
