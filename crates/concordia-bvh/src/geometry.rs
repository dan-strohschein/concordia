//! Rays, triangles and their intersection.

use concordia_core::math::Vec3;

/// A ray from `origin` along `dir`, considered on (`t_min`, `t_max`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ray {
    /// Start.
    pub origin: Vec3,
    /// Direction (need not be unit length; `t` is in its units).
    pub dir: Vec3,
    /// Nearest distance that counts.
    pub t_min: f32,
    /// Farthest distance that counts.
    pub t_max: f32,
}

/// The point of segment `s`..`e` nearest `p`.
fn segment_point(s: Vec3, e: Vec3, p: Vec3) -> Vec3 {
    let d = e - s;
    let len2 = d.length_squared();
    if len2 < f32::MIN_POSITIVE {
        return s;
    }
    s + d * ((p - s).dot(d) / len2).clamp(0.0, 1.0)
}

/// A triangle by its corners.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Triangle {
    /// Corners in winding order.
    pub v: [Vec3; 3],
}

/// Where a ray met a triangle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit {
    /// Distance along the ray.
    pub t: f32,
    /// Barycentric weight of corner 1.
    pub u: f32,
    /// Barycentric weight of corner 2.
    pub w: f32,
    /// The triangle's index.
    pub prim: u32,
}

impl Triangle {
    /// The triangle's point nearest `p` (Ericson, *Real-Time Collision Detection*, 5.1.5: the
    /// Voronoi region of a corner, an edge or the face).
    pub fn closest_point(&self, p: Vec3) -> Vec3 {
        let [a, b, c] = self.v;
        let (ab, ac, ap) = (b - a, c - a, p - a);
        let (d1, d2) = (ab.dot(ap), ac.dot(ap));
        if d1 <= 0.0 && d2 <= 0.0 {
            return a;
        }
        let bp = p - b;
        let (d3, d4) = (ab.dot(bp), ac.dot(bp));
        if d3 >= 0.0 && d4 <= d3 {
            return b;
        }
        let vc = d1 * d4 - d3 * d2;
        if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
            return a + ab * (d1 / (d1 - d3));
        }
        let cp = p - c;
        let (d5, d6) = (ab.dot(cp), ac.dot(cp));
        if d6 >= 0.0 && d5 <= d6 {
            return c;
        }
        let vb = d5 * d2 - d1 * d6;
        if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
            return a + ac * (d2 / (d2 - d6));
        }
        let va = d3 * d6 - d5 * d4;
        if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
            return b + (c - b) * ((d4 - d3) / ((d4 - d3) + (d5 - d6)));
        }
        let denom = va + vb + vc;
        if denom.abs() < f32::MIN_POSITIVE || !denom.is_finite() {
            // Degenerate: the nearest of its edges.
            return [(a, b), (b, c), (c, a)]
                .into_iter()
                .map(|(s, e)| segment_point(s, e, p))
                .min_by(|x, y| {
                    (*x - p)
                        .length_squared()
                        .total_cmp(&(*y - p).length_squared())
                })
                .unwrap_or(a);
        }
        let (v, w) = (vb / denom, vc / denom);
        a + ab * v + ac * w
    }

    /// The ray's hit on this triangle (either side), if inside (`t_min`, `t_max`).
    pub fn intersect(&self, ray: &Ray, prim: u32) -> Option<Hit> {
        // Möller & Trumbore (1997), both faces.
        let [a, b, c] = self.v;
        let (e1, e2) = (b - a, c - a);
        let p = ray.dir.cross(e2);
        let det = e1.dot(p);
        if det.abs() < f32::MIN_POSITIVE || !det.is_finite() {
            return None;
        }
        let inv = 1.0 / det;
        let s = ray.origin - a;
        let u = s.dot(p) * inv;
        if !(0.0..=1.0).contains(&u) {
            return None;
        }
        let q = s.cross(e1);
        let w = ray.dir.dot(q) * inv;
        if w < 0.0 || u + w > 1.0 {
            return None;
        }
        let t = e2.dot(q) * inv;
        (t > ray.t_min && t < ray.t_max).then_some(Hit { t, u, w, prim })
    }

    /// The triangle's bounds (min, max).
    pub fn bounds(&self) -> (Vec3, Vec3) {
        let [a, b, c] = self.v;
        (a.min(b).min(c), a.max(b).max(c))
    }

    /// The centroid.
    pub fn centroid(&self) -> Vec3 {
        (self.v[0] + self.v[1] + self.v[2]) / 3.0
    }
}
