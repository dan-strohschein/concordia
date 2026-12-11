//! World Position Offset baked into the traced geometry (M21 21.13, ADR-0441): an instance whose
//! material offsets its vertices traces its own copy of the mesh, moved by
//! `MaterialProgram::world_position_offset` at the scene's time. The oracle traces one instant: a
//! time-varying offset is exact at that time and carries no motion.

use concordia_assets::MeshData;
use concordia_core::math::{Mat3, Mat4, Vec3};
use concordia_material::MaterialProgram;
use concordia_material_graph::{INSTANCE_ROWS, ShaderIn};

/// What a vertex's offset sees besides the vertex: the scene's time, the object's random number
/// and per-instance block, the camera's position and what graphs read of the camera.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct OffsetInputs {
    pub(crate) time: f32,
    pub(crate) random: f32,
    pub(crate) instance: [[f32; 4]; INSTANCE_ROWS],
    pub(crate) eye: Vec3,
    pub(crate) view: crate::scene::ViewInputs,
}

/// The streams a displaced copy needs (positions, normals, UVs, colours and indices; the rest is
/// dropped).
pub(crate) fn traced_streams(mesh: &MeshData) -> MeshData {
    MeshData {
        positions: mesh.positions.clone(),
        normals: mesh.normals.clone(),
        uv0: mesh.uv0.clone(),
        uv1: mesh.uv1.clone(),
        colors: mesh.colors.clone(),
        indices: mesh.indices.clone(),
        ..MeshData::default()
    }
}

/// `mesh` placed by `world` with each vertex moved by `program`'s offset, back in object space
/// (`None`: the program moves nothing, or `world` can't be inverted).
pub(crate) fn displaced(
    mesh: &MeshData,
    world: Mat4,
    program: &MaterialProgram,
    at: OffsetInputs,
) -> Option<MeshData> {
    program.displacement()?;
    let linear = Mat3::from_mat4(world);
    if linear.determinant().abs() <= f32::EPSILON {
        return None;
    }
    let to_object = linear.inverse();
    let normals = linear.inverse().transpose();
    let mut out = mesh.clone();
    for (i, p) in out.positions.iter_mut().enumerate() {
        let input = vertex_input(mesh, i, world, normals, at);
        let offset = Vec3::from_array(program.world_position_offset(&input)?);
        *p = (Vec3::from_array(*p) + to_object * offset).to_array();
    }
    Some(out)
}

/// Vertex `i` of `mesh` as the vertex stage sees it (the renderer's `wpo_offset`).
fn vertex_input(
    mesh: &MeshData,
    i: usize,
    world: Mat4,
    normals: Mat3,
    at: OffsetInputs,
) -> ShaderIn {
    let object = Vec3::from_array(mesh.positions[i]);
    let world_p = world.transform_point3(object);
    let object_normal = mesh
        .normals
        .get(i)
        .copied()
        .map_or(Vec3::ZERO, Vec3::from_array);
    let uv0 = mesh.uv0.get(i).copied().unwrap_or_default();
    let input = ShaderIn {
        uv0,
        uv1: mesh.uv1.get(i).copied().unwrap_or(uv0),
        world: world_p.to_array(),
        object: object.to_array(),
        normal: (normals * object_normal).normalize_or_zero().to_array(),
        object_normal: object_normal.normalize_or_zero().to_array(),
        view: (at.eye - world_p).normalize_or_zero().to_array(),
        camera: at.eye.to_array(),
        time: at.time,
        random: at.random,
        instance: at.instance,
        color: vertex_color(mesh, i),
        ..ShaderIn::default()
    };
    at.view.fill(input, world, normals)
}

/// Vertex `i`'s colour (white unless every vertex has one, as the renderer reads it).
fn vertex_color(mesh: &MeshData, i: usize) -> [f32; 4] {
    match mesh.colors.len() == mesh.positions.len() {
        true => mesh.colors[i],
        false => [1.0; 4],
    }
}
