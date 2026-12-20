//! Discrete levels of detail (M21 21.89, ADR-0525): a chain of ever coarser triangle lists over
//! a mesh's own vertices, each with the object-space error the renderer projects to pixels.

use crate::{ClusterError, ClusterInput};

/// The most coarser levels a mesh keeps (the renderer holds the full mesh and these).
pub const MAX_LODS: usize = 7;

/// A level must keep at most this share of the level before's triangles, or the chain stops.
const MIN_SAVING: f32 = 0.9;

/// The fewest triangles a level may keep.
const MIN_TRIANGLES: usize = 4;

/// A level may stray at most this share of the mesh's extent: past it, the shape is gone.
const MAX_RELATIVE_ERROR: f32 = 0.5;

/// One coarser level: its triangles and the most its surface strays, in object space.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LodLevel {
    /// Triangle list indices into the input's positions.
    pub indices: Vec<u32>,
    /// The error reached (object-space units), never less than the level before's.
    pub error: f32,
}

/// Simplifies `mesh` again and again, halving its triangles each time, until a level saves too
/// little, strays over half the mesh's extent, or [`MAX_LODS`] are made;
/// an empty chain when not even the first level helps.
pub fn build_lods(mesh: &ClusterInput<'_>) -> Result<Vec<LodLevel>, ClusterError> {
    let scale = extent(mesh.positions());
    let mut levels: Vec<LodLevel> = Vec::new();
    let mut last = mesh.indices();
    if scale <= 0.0 {
        return Ok(levels);
    }
    while levels.len() < MAX_LODS {
        let target = (last.len() / 6) * 3;
        if target / 3 < MIN_TRIANGLES {
            break;
        }
        // Each level simplifies the full mesh, so its error is measured against it.
        let s = meshopt_sys::safe::simplify(mesh.indices(), mesh.positions(), target, 1.0)?;
        if s.indices.len() < MIN_TRIANGLES * 3
            || s.indices.len() as f32 > last.len() as f32 * MIN_SAVING
            || s.error > MAX_RELATIVE_ERROR
        {
            break;
        }
        let floor = levels.last().map_or(0.0, |l| l.error);
        levels.push(LodLevel {
            indices: s.indices,
            error: (s.error * scale).max(floor),
        });
        last = &levels[levels.len() - 1].indices;
    }
    Ok(levels)
}

/// The positions' largest bounding-box side: meshoptimizer's errors are relative to it.
fn extent(positions: &[[f32; 3]]) -> f32 {
    let (lo, hi) = positions.iter().fold(
        ([f32::MAX; 3], [f32::MIN; 3]),
        |(lo, hi): ([f32; 3], [f32; 3]), p| {
            (
                std::array::from_fn(|i| lo[i].min(p[i])),
                std::array::from_fn(|i| hi[i].max(p[i])),
            )
        },
    );
    (0..3).map(|i| hi[i] - lo[i]).fold(0.0, f32::max)
}
