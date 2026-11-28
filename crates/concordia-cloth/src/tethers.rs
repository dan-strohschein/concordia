//! Long-range attachments: each free vertex tied to its nearest anchor (a vertex with max
//! distance 0), no farther than they are apart at rest.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BinaryHeap};

use concordia_assets::MeshData;
use concordia_core::math::Vec3;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::ClothError;

/// How a tether's length is measured.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum TetherMode {
    /// Along the mesh's edges.
    #[default]
    Geodesic,
    /// In a straight line.
    Euclidean,
}

/// One tether.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tether {
    /// The free vertex.
    pub vertex: u32,
    /// Its anchor.
    pub anchor: u32,
    /// The rest distance between them.
    pub length: f32,
}

/// A tether for every free vertex of `sim` (one whose max distance isn't 0), in vertex order.
/// Geodesic distance runs along edges; a vertex no edge path reaches falls back to a straight
/// line. No anchors: no tethers.
pub fn tethers(
    sim: &MeshData,
    max_distance: &[f32],
    mode: TetherMode,
) -> Result<Vec<Tether>, ClothError> {
    let n = sim.positions.len();
    if max_distance.len() != n {
        return Err(ClothError::Invalid(format!(
            "max_distance has {} values for {n} vertices",
            max_distance.len()
        )));
    }
    let points: Vec<Vec3> = sim.positions.iter().map(|p| Vec3::from_array(*p)).collect();
    let anchors: Vec<u32> = (0..n as u32)
        .filter(|&v| max_distance[v as usize] == 0.0)
        .collect();
    if anchors.is_empty() {
        return Ok(Vec::new());
    }
    let along = match mode {
        TetherMode::Geodesic => Some(geodesic(&points, &sim.indices, &anchors)),
        TetherMode::Euclidean => None,
    };
    Ok((0..n as u32)
        .filter(|&v| max_distance[v as usize] != 0.0)
        .map(|v| {
            let reached = along.as_ref().and_then(|a| a[v as usize]);
            let (anchor, length) = reached.unwrap_or_else(|| straight(&points, &anchors, v));
            Tether {
                vertex: v,
                anchor,
                length,
            }
        })
        .collect())
}

/// The nearest anchor to `v` in a straight line (ties: the lower).
fn straight(points: &[Vec3], anchors: &[u32], v: u32) -> (u32, f32) {
    anchors
        .iter()
        .map(|&a| (a, points[v as usize].distance(points[a as usize])))
        .min_by(|x, y| x.1.total_cmp(&y.1).then(x.0.cmp(&y.0)))
        .unwrap_or((v, 0.0))
}

/// For each vertex, its nearest anchor along edges and the distance (multi-source Dijkstra).
fn geodesic(points: &[Vec3], indices: &[u32], anchors: &[u32]) -> Vec<Option<(u32, f32)>> {
    let mut edges: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for &[x, y, z] in indices.as_chunks::<3>().0 {
        for (a, b) in [(x, y), (y, z), (z, x)] {
            edges.entry(a).or_default().push(b);
            edges.entry(b).or_default().push(a);
        }
    }
    let mut best: Vec<Option<(u32, f32)>> = vec![None; points.len()];
    let mut queue = BinaryHeap::new();
    for &a in anchors {
        best[a as usize] = Some((a, 0.0));
        queue.push(Visit {
            distance: 0.0,
            vertex: a,
            anchor: a,
        });
    }
    while let Some(Visit {
        distance,
        vertex,
        anchor,
    }) = queue.pop()
    {
        if best[vertex as usize].is_some_and(|(_, d)| d < distance) {
            continue;
        }
        for &next in edges.get(&vertex).into_iter().flatten() {
            let d = distance + points[vertex as usize].distance(points[next as usize]);
            if best[next as usize].is_none_or(|(_, old)| d < old) {
                best[next as usize] = Some((anchor, d));
                queue.push(Visit {
                    distance: d,
                    vertex: next,
                    anchor,
                });
            }
        }
    }
    best
}

/// A queued vertex, nearest first (ties: lower vertex).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Visit {
    distance: f32,
    vertex: u32,
    anchor: u32,
}

impl Eq for Visit {}

impl Ord for Visit {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .distance
            .total_cmp(&self.distance)
            .then(other.vertex.cmp(&self.vertex))
    }
}

impl PartialOrd for Visit {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
