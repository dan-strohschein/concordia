//! Which side of an open mesh (a sheet: terrain, a room without a wall) a point is on: behind the
//! nearest surface, by its pseudo-normal (Bærentzen & Aanæs, "Signed Distance Computation Using
//! the Angle Weighted Pseudonormal", 2005), and never where the nearest point is on the sheet's
//! rim, past which there is no behind.

use std::collections::BTreeMap;

use concordia_bvh::{Closest, Triangle};
use concordia_core::math::Vec3;

use crate::mesh::{Corner, Edge, corner, edge, edge_uses};

/// Barycentric weights under this are on the opposite edge.
const ON_EDGE: f32 = 1e-4;

/// A corner's or an edge's pseudo-normal (any length), and whether it is on the rim.
#[derive(Debug, Clone, Copy, Default)]
struct Feature {
    normal: Vec3,
    rim: bool,
}

/// The pseudo-normals of a mesh's corners and edges, welded by position.
pub(crate) struct Sides<'a> {
    triangles: &'a [Triangle],
    corners: BTreeMap<Corner, Feature>,
    edges: BTreeMap<Edge, Feature>,
}

impl<'a> Sides<'a> {
    pub(crate) fn new(triangles: &'a [Triangle]) -> Self {
        let (mut corners, mut edges) = (BTreeMap::new(), BTreeMap::new());
        let uses = edge_uses(triangles);
        for t in triangles {
            let normal = face_normal(t);
            for k in 0..3 {
                let [a, b, c] = [0, 1, 2].map(|i| t.v[(k + i) % 3]);
                let rim = uses[&edge(a, b)] == 1;
                let side: &mut Feature = edges.entry(edge(a, b)).or_default();
                side.normal += normal;
                side.rim |= rim;
                let at: &mut Feature = corners.entry(corner(a)).or_default();
                at.normal += normal * (b - a).angle_between(c - a);
                at.rim |= rim;
                corners.entry(corner(b)).or_default().rim |= rim;
            }
        }
        Self {
            triangles,
            corners,
            edges,
        }
    }

    /// Whether `p`, whose nearest surface point is `at`, is behind the surface.
    pub(crate) fn behind(&self, p: Vec3, at: &Closest) -> bool {
        let t = &self.triangles[at.prim as usize];
        let feature = self.feature(t, at.point);
        !feature.rim && (p - at.point).dot(feature.normal) < 0.0
    }

    /// What of `t` the point `at` on it lies on: a corner, an edge or its face.
    fn feature(&self, t: &Triangle, at: Vec3) -> Feature {
        let weights = weights(t, at);
        let off = |k: usize| weights[k] < ON_EDGE;
        for k in 0..3 {
            let (next, last) = ((k + 1) % 3, (k + 2) % 3);
            if off(next) && off(last) {
                return self.corners[&corner(t.v[k])];
            }
        }
        match (0..3).find(|&k| off(k)) {
            Some(k) => self.edges[&edge(t.v[(k + 1) % 3], t.v[(k + 2) % 3])],
            None => Feature {
                normal: face_normal(t),
                rim: false,
            },
        }
    }
}

/// The unit normal (zero for a triangle without area).
fn face_normal(t: &Triangle) -> Vec3 {
    (t.v[1] - t.v[0]).cross(t.v[2] - t.v[0]).normalize_or_zero()
}

/// The barycentric weights of `at` on `t` (a triangle without area: its first corner's).
fn weights(t: &Triangle, at: Vec3) -> [f32; 3] {
    let n = (t.v[1] - t.v[0]).cross(t.v[2] - t.v[0]);
    let area = n.length_squared();
    if area <= 0.0 {
        return [1.0, 0.0, 0.0];
    }
    [0, 1, 2].map(|k| {
        let (b, c) = (t.v[(k + 1) % 3] - at, t.v[(k + 2) % 3] - at);
        b.cross(c).dot(n) / area
    })
}
