//! The input mesh: checked positions and indices, its triangles, and whether it is closed.

use std::collections::BTreeMap;

use concordia_bvh::Triangle;
use concordia_core::math::Vec3;

use crate::SdfError;

/// Triangles from `positions` and `indices`, refusing empty, ragged, out-of-range or non-finite
/// input.
pub(crate) fn triangles(
    positions: &[[f32; 3]],
    indices: &[u32],
) -> Result<Vec<Triangle>, SdfError> {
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

/// Whether some edge, with corners welded by exact position, isn't shared by exactly two
/// triangles (split normals and UV seams duplicate vertices but not positions).
pub(crate) fn is_open(triangles: &[Triangle]) -> bool {
    let key = |v: Vec3| v.to_array().map(f32::to_bits);
    let mut edges: BTreeMap<([u32; 3], [u32; 3]), u32> = BTreeMap::new();
    for t in triangles {
        for (a, b) in [(t.v[0], t.v[1]), (t.v[1], t.v[2]), (t.v[2], t.v[0])] {
            let (a, b) = (key(a), key(b));
            let edge = if a <= b { (a, b) } else { (b, a) };
            *edges.entry(edge).or_default() += 1;
        }
    }
    edges.values().any(|&n| n != 2)
}
