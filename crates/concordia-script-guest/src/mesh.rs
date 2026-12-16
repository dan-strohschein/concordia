//! `MeshBuilder`: a mesh built a vertex at a time, like Godot's SurfaceTool, that ends in one
//! create (or replace) call; nothing crosses to the host per vertex.

use concordia_core::transient::TransientId;
use concordia_script_protocol::asset::MeshArrays;

use crate::RunCtx;

/// Builds a triangle mesh: set the next vertex's attributes, then add it; add indices (or none,
/// for a plain triangle list); then [`commit`](Self::commit). An attribute set for any vertex
/// becomes a stream for all of them (earlier vertices take its first value).
#[derive(Debug, Clone, Default)]
pub struct MeshBuilder {
    arrays: MeshArrays,
    normal: Option<[f32; 3]>,
    tangent: Option<[f32; 4]>,
    uv: Option<[f32; 2]>,
    uv2: Option<[f32; 2]>,
    color: Option<[f32; 4]>,
    clockwise: bool,
    smooth: bool,
    mikktspace: bool,
    indexed: bool,
}

impl MeshBuilder {
    /// An empty builder (counter-clockwise front faces, the engine's).
    pub fn new() -> Self {
        Self::default()
    }

    /// Front faces wind clockwise (Godot's convention); triangles are flipped on build.
    #[must_use]
    pub fn clockwise(mut self) -> Self {
        self.clockwise = true;
        self
    }

    /// The next vertices' normal.
    pub fn set_normal(&mut self, normal: [f32; 3]) {
        self.normal = Some(normal);
    }

    /// The next vertices' tangent (xyz) and bitangent sign (w).
    pub fn set_tangent(&mut self, tangent: [f32; 4]) {
        self.tangent = Some(tangent);
    }

    /// The next vertices' first UV.
    pub fn set_uv(&mut self, uv: [f32; 2]) {
        self.uv = Some(uv);
    }

    /// The next vertices' second UV.
    pub fn set_uv2(&mut self, uv: [f32; 2]) {
        self.uv2 = Some(uv);
    }

    /// The next vertices' linear colour.
    pub fn set_color(&mut self, color: [f32; 4]) {
        self.color = Some(color);
    }

    /// Adds a vertex at `position` with the current attributes.
    pub fn add_vertex(&mut self, position: [f32; 3]) {
        let n = self.arrays.positions.len();
        let a = &mut self.arrays;
        push(&mut a.normals, self.normal, n);
        push(&mut a.tangents, self.tangent, n);
        push(&mut a.uv0, self.uv, n);
        push(&mut a.uv1, self.uv2, n);
        push(&mut a.colors, self.color, n);
        a.positions.push(position);
    }

    /// Adds an index (three make a triangle).
    pub fn add_index(&mut self, index: u32) {
        self.arrays.indices.push(index);
    }

    /// Normals are computed from the triangles when the mesh is made (smooth, area-weighted),
    /// replacing any set.
    pub fn generate_normals(&mut self) {
        self.smooth = true;
    }

    /// Tangents are computed by MikkTSpace from the UVs when the mesh is made, replacing any set.
    pub fn generate_tangents(&mut self) {
        self.mikktspace = true;
    }

    /// Equal vertices are merged when the mesh is made (Godot's `SurfaceTool.index`), so smooth
    /// normals of a mesh added triangle by triangle are shared across its faces.
    pub fn index(&mut self) {
        self.indexed = true;
    }

    /// Vertices added so far.
    pub fn vertex_count(&self) -> usize {
        self.arrays.positions.len()
    }

    /// The streams and indices (`0..n` when no index was added).
    pub fn build(self) -> MeshArrays {
        let mut a = self.arrays;
        if a.indices.is_empty() {
            a.indices = (0..a.positions.len() as u32).collect();
        }
        if self.smooth {
            a.normals.clear();
        }
        if self.mikktspace {
            a.tangents.clear();
        }
        if self.indexed {
            a = a.indexed();
        }
        if self.clockwise {
            a.indices
                .as_chunks_mut::<3>()
                .0
                .iter_mut()
                .for_each(|t| t.swap(1, 2));
        }
        a
    }

    /// Makes the mesh (one asset command); returns its reference.
    pub fn commit(self, ctx: &mut RunCtx<'_>) -> Result<TransientId, String> {
        ctx.create_mesh(self.build())
    }
}

/// Appends `value` to `stream` for vertex `n`, first filling earlier vertices with it.
fn push<T: Copy>(stream: &mut Vec<T>, value: Option<T>, n: usize) {
    if let Some(v) = value {
        stream.resize(n, v);
        stream.push(v);
    }
}
