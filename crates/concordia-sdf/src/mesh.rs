//! The input mesh: checked positions and indices, its triangles, and whether it is closed.

use std::collections::BTreeMap;

use concordia_bvh::Triangle;
use concordia_core::math::Vec3;

use crate::SdfError;

/// Triangles from `positions` and `indices`, refusing empty, ragged, out-of-range or non-finite
/// input.
pub fn triangles(positions: &[[f32; 3]], indices: &[u32]) -> Result<Vec<Triangle>, SdfError> {
    if indices.is_empty() || !indices.len().is_multiple_of(3) {
        return Err(SdfError::invalid(
            "mesh",
            format!("{} indices are not whole triangles", indices.len()),
        ));
    }
    if let Some(bad) = indices.iter().find(|&&i| i as usize >= positions.len()) {
        return Err(SdfError::invalid(
            "mesh",
            format!("index {bad} is past {} positions", positions.len()),
        ));
    }
    if positions.iter().flatten().any(|c| !c.is_finite()) {
        return Err(SdfError::invalid("mesh", "a position is not finite"));
    }
    Ok(indices
        .chunks(3)
        .map(|t| Triangle {
            v: [0, 1, 2].map(|k| Vec3::from(positions[t[k] as usize])),
        })
        .collect())
}

/// A corner welded by exact position (split normals and UV seams duplicate vertices but not
/// positions).
pub(crate) type Corner = [u32; 3];
/// An edge between welded corners, either way round.
pub(crate) type Edge = (Corner, Corner);

pub(crate) fn corner(v: Vec3) -> Corner {
    v.to_array().map(f32::to_bits)
}

pub(crate) fn edge(a: Vec3, b: Vec3) -> Edge {
    let (a, b) = (corner(a), corner(b));
    if a <= b { (a, b) } else { (b, a) }
}

/// How many triangles share each edge.
pub(crate) fn edge_uses(triangles: &[Triangle]) -> BTreeMap<Edge, u32> {
    let mut edges = BTreeMap::new();
    for t in triangles {
        for (a, b) in [(t.v[0], t.v[1]), (t.v[1], t.v[2]), (t.v[2], t.v[0])] {
            *edges.entry(edge(a, b)).or_default() += 1;
        }
    }
    edges
}

/// Whether some edge isn't shared by exactly two triangles.
pub(crate) fn is_open(triangles: &[Triangle]) -> bool {
    edge_uses(triangles).values().any(|&n| n != 2)
}
