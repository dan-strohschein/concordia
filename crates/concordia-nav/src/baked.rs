//! Baked navmeshes (M21 21.100, ADR-0535; Unreal's Runtime Generation Static): a volume's own
//! polygons, placed by its transform and loaded as one static Detour tile, with no Recast build.

use concordia_core::id::EntityId;
use concordia_scene::builtin::Transform;
use recast_sys::{MAX_POLY_VERTS, static_tile};

use crate::components::NavBakedMesh;
use crate::data::NavMeshData;
use crate::error::NavError;
use crate::gather::{BakedInput, NavInput};

/// `baked` placed in the world by `t` (scale, rotation, then translation), each polygon longer
/// than [`MAX_POLY_VERTS`] fanned into pieces that share its first vertex.
pub(crate) fn placed(
    volume: EntityId,
    baked: &NavBakedMesh,
    t: &Transform,
) -> Result<BakedInput, NavError> {
    let invalid = |message: String| NavError::Invalid {
        entity: volume,
        message: format!("NavMeshVolume.baked: {message}"),
    };
    if let Some(i) = baked.vertices.iter().position(|v| !v.is_finite()) {
        return Err(invalid(format!("vertex {i} is not finite")));
    }
    let count = baked.vertices.len();
    let mut polygons = Vec::with_capacity(baked.polygons.len());
    for (i, p) in baked.polygons.iter().enumerate() {
        if p.len() < 3 || p.iter().any(|v| *v as usize >= count) {
            return Err(invalid(format!(
                "polygon {i} needs 3 or more of the {count} vertices; it has {p:?}"
            )));
        }
        polygons.extend(fan(p));
    }
    let vertices = baked
        .vertices
        .iter()
        .map(|v| (t.translation + t.rotation * (t.scale * *v)).to_array())
        .collect();
    Ok(BakedInput { vertices, polygons })
}

/// A convex polygon in pieces of at most [`MAX_POLY_VERTS`] vertices, each sharing an edge with
/// the next.
fn fan(p: &[u32]) -> Vec<Vec<u32>> {
    if p.len() <= MAX_POLY_VERTS {
        return vec![p.to_vec()];
    }
    let step = MAX_POLY_VERTS - 2;
    (1..p.len() - 1)
        .step_by(step)
        .map(|i| {
            let end = (i + step + 1).min(p.len());
            std::iter::once(p[0])
                .chain(p[i..end].iter().copied())
                .collect()
        })
        .collect()
}

/// `baked`'s bytes, for the input's cache key.
pub(crate) fn key_bytes(baked: &BakedInput) -> Vec<u8> {
    let mut out: Vec<u8> = baked
        .vertices
        .as_flattened()
        .iter()
        .flat_map(|x| x.to_le_bytes())
        .collect();
    for p in &baked.polygons {
        out.extend((p.len() as u32).to_le_bytes());
        out.extend(p.iter().flat_map(|v| v.to_le_bytes()));
    }
    out
}

/// The navmesh of `baked`: one static tile over its vertices' bounds, every polygon walkable.
pub(crate) fn data(input: &NavInput, baked: &BakedInput) -> Result<NavMeshData, NavError> {
    let c = &input.settings.config;
    let tile = static_tile(
        &baked.vertices,
        &baked.polygons,
        [c.agent_height, c.agent_radius, c.agent_max_climb],
    )?;
    let (lo, hi) = baked.vertices.iter().fold(
        ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]),
        |(lo, hi), v| {
            (
                std::array::from_fn(|i| lo[i].min(v[i])),
                std::array::from_fn(|i| hi[i].max(v[i])),
            )
        },
    );
    let width = (hi[0] - lo[0]).max(hi[2] - lo[2]).max(1.0e-3) * 1.001;
    Ok(NavMeshData {
        origin: lo,
        tile_width: width,
        grid: [1, 1],
        search: [2.0, c.agent_height.max(2.0), 2.0],
        costs: Vec::new(),
        tiles: vec![([0, 0], tile.bytes().to_vec())],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_polygons_fan_into_pieces_sharing_edges() {
        assert_eq!(fan(&[0, 1, 2]), vec![vec![0, 1, 2]]);
        let eight: Vec<u32> = (0..8).collect();
        assert_eq!(fan(&eight), vec![vec![0, 1, 2, 3, 4, 5], vec![0, 5, 6, 7]]);
        let ten: Vec<u32> = (0..10).collect();
        assert_eq!(
            fan(&ten),
            vec![vec![0, 1, 2, 3, 4, 5], vec![0, 5, 6, 7, 8, 9]]
        );
    }
}
