//! The simulation mesh: the render mesh welded at seams and simplified.

use concordia_assets::{MeshData, weld_positions};

use crate::{ClothError, SimSpec};

/// `render`'s simulation mesh: positions, triangles, joints and weights (each welded vertex
/// keeps its first original's skin), simplified toward `spec`, vertices in order of first use.
pub fn sim_mesh(render: &MeshData, spec: &SimSpec) -> Result<MeshData, ClothError> {
    check(render)?;
    let welded = weld_positions(&render.positions);
    let indices = welded_triangles(&render.indices, &welded.remap);
    let target = (spec.triangles as usize).saturating_mul(3);
    let simplified =
        meshopt_sys::safe::simplify(&indices, &welded.positions, target, spec.max_error)
            .map_err(|e| ClothError::Mesh(e.to_string()))?;
    if simplified.indices.is_empty() {
        return Err(ClothError::Mesh("nothing is left after simplifying".into()));
    }
    let mut first_of = vec![u32::MAX; welded.positions.len()];
    for (original, &w) in welded.remap.iter().enumerate().rev() {
        first_of[w as usize] = original as u32;
    }
    Ok(compact(
        render,
        &welded.positions,
        &first_of,
        &simplified.indices,
    ))
}

/// A render mesh with triangles and a skin on every vertex.
fn check(render: &MeshData) -> Result<(), ClothError> {
    let n = render.positions.len();
    if render.indices.is_empty() || !render.indices.len().is_multiple_of(3) {
        return Err(ClothError::Mesh(
            "the render mesh needs whole triangles".into(),
        ));
    }
    if render.joints.len() != n || render.weights.len() != n {
        return Err(ClothError::Mesh(
            "the render mesh must be skinned (joints and weights on every vertex)".into(),
        ));
    }
    if render.indices.iter().any(|&i| i as usize >= n) {
        return Err(ClothError::Mesh("an index is past the last vertex".into()));
    }
    Ok(())
}

/// `indices` through `remap`, without triangles a weld collapsed.
fn welded_triangles(indices: &[u32], remap: &[u32]) -> Vec<u32> {
    indices
        .chunks(3)
        .map(|t| {
            [
                remap[t[0] as usize],
                remap[t[1] as usize],
                remap[t[2] as usize],
            ]
        })
        .filter(|[a, b, c]| a != b && b != c && a != c)
        .flatten()
        .collect()
}

/// Only the vertices `indices` uses, in order of first use, with their original's skin.
fn compact(
    render: &MeshData,
    positions: &[[f32; 3]],
    first_of: &[u32],
    indices: &[u32],
) -> MeshData {
    let mut new_index = vec![u32::MAX; positions.len()];
    let mut out = MeshData::default();
    for &w in indices {
        if new_index[w as usize] == u32::MAX {
            new_index[w as usize] = out.positions.len() as u32;
            let original = first_of[w as usize] as usize;
            out.positions.push(positions[w as usize]);
            out.joints.push(render.joints[original]);
            out.weights.push(render.weights[original]);
        }
        out.indices.push(new_index[w as usize]);
    }
    out.aabb = MeshData::compute_aabb(&out.positions);
    out
}
