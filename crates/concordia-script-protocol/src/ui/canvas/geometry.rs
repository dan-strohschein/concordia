//! Pure tessellation for custom painting: strokes (mitred, optionally feathered by one pixel as
//! Godot's antialiased lines are), arcs, circle segment counts and polygon fills, as triangles
//! with per-corner colors and uvs. Strokes and feathers work in target pixels.

use std::f32::consts::{PI, TAU};

use concordia_core::math::polygon::triangulate;

pub use concordia_core::math::Affine2 as Affine;

/// One triangle of custom vertices.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tri {
    /// Its corners.
    pub points: [[f32; 2]; 3],
    /// Each corner's linear RGBA.
    pub colors: [[f32; 4]; 3],
    /// Each corner's texture coordinate.
    pub uvs: [[f32; 2]; 3],
}

/// The longest a mitre may reach, in half-widths (sharper joins are cut there).
const MITER_LIMIT: f32 = 4.0;
/// The feather's width in pixels.
const FEATHER: f32 = 1.0;

/// A width in pixels: `width × scale`, or a one-pixel hairline when `width` ≤ 0.
pub fn hairline_width(width: f32, scale: f32) -> f32 {
    match width > 0.0 {
        true => width * scale,
        false => 1.0,
    }
}

/// `points` points from `start` to `end` radians (clockwise on a y-down screen) on a circle;
/// a full turn ends exactly where it starts, so the outline closes.
pub fn arc_points(
    center: [f32; 2],
    radius: f32,
    start: f32,
    end: f32,
    points: u32,
) -> Vec<[f32; 2]> {
    let n = points.max(2);
    let at = |a: f32| [center[0] + radius * a.cos(), center[1] + radius * a.sin()];
    let mut out: Vec<[f32; 2]> = (0..n)
        .map(|i| at(start + (end - start) * i as f32 / (n - 1) as f32))
        .collect();
    if (end - start).abs() >= TAU - 1e-4 {
        out[n as usize - 1] = out[0];
    }
    out
}

/// Segments for a smooth circle of `radius` pixels (chords within a quarter pixel), 8..=1024.
pub fn circle_segments(radius: f32) -> u32 {
    if !radius.is_finite() || radius <= 0.25 {
        return 8;
    }
    let step = (1.0 - 0.25 / radius).clamp(-1.0, 1.0).acos();
    ((PI / step).ceil() as u32).clamp(8, 1024)
}

/// A filled simple polygon (either winding, convex or not) as triangles; empty when it encloses
/// no area or crosses itself (Godot draws nothing then too). `colors` is one or one per point,
/// `uvs` none or one per point.
pub fn fill_polygon(points: &[[f32; 2]], colors: &[[f32; 4]], uvs: &[[f32; 2]]) -> Vec<Tri> {
    let Some(tris) = triangulate(points) else {
        return Vec::new();
    };
    let color = |i: usize| {
        colors
            .get(i)
            .or(colors.first())
            .copied()
            .unwrap_or([1.0; 4])
    };
    let uv = |i: usize| uvs.get(i).copied().unwrap_or([0.0; 2]);
    tris.into_iter()
        .map(|[a, b, c]| Tri {
            points: [points[a], points[b], points[c]],
            colors: [color(a), color(b), color(c)],
            uvs: [uv(a), uv(b), uv(c)],
        })
        .collect()
}

/// A polyline `width` pixels wide (under one pixel: one pixel at proportional alpha) through
/// `points` (pixels), mitred at joins and closed when its last point equals its first; with
/// `feather`, a one-pixel ramp to transparent straddles each edge. `colors` is one or one per
/// point.
pub fn stroke(points: &[[f32; 2]], colors: &[[f32; 4]], width: f32, feather: bool) -> Vec<Tri> {
    let (mut pts, mut cols) = dedupe(points, colors);
    let closed = pts.len() > 3 && pts.first() == pts.last();
    if closed {
        pts.pop();
        cols.pop();
    }
    if pts.len() < 2 || !width.is_finite() {
        return Vec::new();
    }
    let alpha = width.clamp(0.0, 1.0);
    if alpha < 1.0 {
        cols.iter_mut().for_each(|c| c[3] *= alpha);
    }
    let half = width.max(1.0) / 2.0;
    let rings: Vec<(f32, f32)> = match feather {
        true => {
            let core = (half - FEATHER / 2.0).max(0.0);
            vec![
                (-(half + FEATHER / 2.0), 0.0),
                (-core, 1.0),
                (core, 1.0),
                (half + FEATHER / 2.0, 0.0),
            ]
        }
        false => vec![(-half, 1.0), (half, 1.0)],
    };
    let miters = miters(&pts, closed);
    strip(&pts, &cols, &miters, &rings, closed)
}

/// Consecutive duplicate points dropped (their colors with them); one color stays one.
fn dedupe(points: &[[f32; 2]], colors: &[[f32; 4]]) -> (Vec<[f32; 2]>, Vec<[f32; 4]>) {
    let color = |i: usize| {
        colors
            .get(i)
            .or(colors.first())
            .copied()
            .unwrap_or([1.0; 4])
    };
    let mut pts: Vec<[f32; 2]> = Vec::with_capacity(points.len());
    let mut cols = Vec::with_capacity(points.len());
    for (i, p) in points.iter().enumerate() {
        if pts.last() != Some(p) {
            pts.push(*p);
            cols.push(color(i));
        }
    }
    (pts, cols)
}

/// Each point's offset direction scaled so a unit offset keeps the stroke's half-width (the
/// mitre), cut at [`MITER_LIMIT`].
fn miters(pts: &[[f32; 2]], closed: bool) -> Vec<[f32; 2]> {
    let n = pts.len();
    let normal = |a: [f32; 2], b: [f32; 2]| {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len = (dx * dx + dy * dy).sqrt().max(f32::MIN_POSITIVE);
        [-dy / len, dx / len]
    };
    (0..n)
        .map(|i| {
            let prev = (i > 0 || closed).then(|| normal(pts[(i + n - 1) % n], pts[i]));
            let next = (i + 1 < n || closed).then(|| normal(pts[i], pts[(i + 1) % n]));
            match (prev, next) {
                (Some(a), Some(b)) => mitre(a, b),
                (Some(a), None) | (None, Some(a)) => a,
                (None, None) => [0.0, 0.0],
            }
        })
        .collect()
}

/// The mitre between two unit normals.
fn mitre(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    let (sx, sy) = (a[0] + b[0], a[1] + b[1]);
    let len = (sx * sx + sy * sy).sqrt();
    if len < 1e-6 {
        return a;
    }
    let m = [sx / len, sy / len];
    let cos = (m[0] * a[0] + m[1] * a[1]).max(1.0 / MITER_LIMIT);
    [m[0] / cos, m[1] / cos]
}

/// Quads between consecutive rings (`(offset, alpha)` along each point's mitre).
fn strip(
    pts: &[[f32; 2]],
    cols: &[[f32; 4]],
    miters: &[[f32; 2]],
    rings: &[(f32, f32)],
    closed: bool,
) -> Vec<Tri> {
    let n = pts.len();
    let segments = if closed { n } else { n - 1 };
    let vertex = |i: usize, r: usize| {
        let (d, a) = rings[r];
        let p = [pts[i][0] + miters[i][0] * d, pts[i][1] + miters[i][1] * d];
        let mut c = cols[i];
        c[3] *= a;
        (p, c)
    };
    let mut out = Vec::with_capacity(segments * (rings.len() - 1) * 2);
    for s in 0..segments {
        let (i, j) = (s, (s + 1) % n);
        for r in 0..rings.len() - 1 {
            let [a, b, c, d] = [
                vertex(i, r),
                vertex(i, r + 1),
                vertex(j, r),
                vertex(j, r + 1),
            ];
            if rings[r].0 == rings[r + 1].0 {
                continue;
            }
            out.push(tri([a, b, d]));
            out.push(tri([a, d, c]));
        }
    }
    out
}

fn tri(v: [([f32; 2], [f32; 4]); 3]) -> Tri {
    Tri {
        points: [v[0].0, v[1].0, v[2].0],
        colors: [v[0].1, v[1].1, v[2].1],
        uvs: [[0.0; 2]; 3],
    }
}

/// The band between two closed rings of equal length (an inner and an outer edge), colored
/// `inner` to `outer`: a fill's one-pixel feather.
pub fn band(
    inner: &[[f32; 2]],
    outer: &[[f32; 2]],
    inner_color: [f32; 4],
    outer_color: [f32; 4],
) -> Vec<Tri> {
    let n = inner.len().min(outer.len());
    let mut out = Vec::with_capacity(n * 2);
    for i in 0..n {
        let j = (i + 1) % n;
        let (a, b) = ((inner[i], inner_color), (outer[i], outer_color));
        let (c, d) = ((inner[j], inner_color), (outer[j], outer_color));
        out.push(tri([a, b, d]));
        out.push(tri([a, d, c]));
    }
    out
}
