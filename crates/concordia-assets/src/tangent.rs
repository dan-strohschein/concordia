//! MikkTSpace tangents for a finished mesh, shared by the importers and run-time meshes
//! (M21 21.9). Reference: Mikkelsen, "Simulation of Wrinkled Surfaces Revisited" (2008), through
//! the MIT/Apache `bevy_mikktspace` crate.

use crate::data::MeshData;

/// MikkTSpace tangents (or any perpendicular when the mesh has no UVs); an error when the
/// normals or UVs don't match the positions.
pub fn generate_tangents(mesh: &mut MeshData) -> Result<(), String> {
    let n = mesh.positions.len();
    mesh.tangents = mesh.normals.iter().map(|nrm| perpendicular(*nrm)).collect();
    if n == 0 || mesh.normals.len() != n || mesh.uv0.len() != n {
        return Err(format!(
            "{} normals and {} UVs don't match the {n} positions",
            mesh.normals.len(),
            mesh.uv0.len()
        ));
    }
    if mesh.uv0.iter().all(|uv| *uv == [0.0, 0.0]) || mesh.indices.is_empty() {
        return Ok(());
    }
    let mut geometry = Geometry { mesh, n };
    bevy_mikktspace::generate_tangents(&mut geometry).map_err(|e| format!("MikkTSpace: {e:?}"))
}

struct Geometry<'a> {
    mesh: &'a mut MeshData,
    n: usize,
}

impl Geometry<'_> {
    fn vertex(&self, face: usize, vert: usize) -> usize {
        (self.mesh.indices[face * 3 + vert] as usize).min(self.n.saturating_sub(1))
    }
}

impl bevy_mikktspace::Geometry for Geometry<'_> {
    fn num_faces(&self) -> usize {
        self.mesh.indices.len() / 3
    }

    fn num_vertices_of_face(&self, _: usize) -> usize {
        3
    }

    fn position(&self, face: usize, vert: usize) -> [f32; 3] {
        self.mesh.positions[self.vertex(face, vert)]
    }

    fn normal(&self, face: usize, vert: usize) -> [f32; 3] {
        self.mesh.normals[self.vertex(face, vert)]
    }

    /// glTF's V axis points down; MikkTSpace assumes up, so V is flipped to get glTF's handedness (w).
    fn tex_coord(&self, face: usize, vert: usize) -> [f32; 2] {
        let [u, v] = self.mesh.uv0[self.vertex(face, vert)];
        [u, 1.0 - v]
    }

    fn set_tangent(
        &mut self,
        tangent_space: Option<bevy_mikktspace::TangentSpace>,
        face: usize,
        vert: usize,
    ) {
        if let Some(t) = tangent_space {
            let v = self.vertex(face, vert);
            self.mesh.tangents[v] = t.tangent_encoded();
        }
    }
}

fn perpendicular(n: [f32; 3]) -> [f32; 4] {
    let axis = if n[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let t = normalize(cross(axis, n)).unwrap_or([1.0, 0.0, 0.0]);
    [t[0], t[1], t[2], 1.0]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn normalize(v: [f32; 3]) -> Option<[f32; 3]> {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    (len > 1e-12).then(|| v.map(|c| c / len))
}
