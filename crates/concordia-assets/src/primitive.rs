//! Parametric primitive meshes (box, sphere, capsule, cylinder, plane, prism, torus) with the
//! parameters scene editors expose, laid out as Godot lays them out (its UV atlases and seams).
//! Engine space: +Y up, metres, counter-clockwise from outside. Tangents are left to the caller
//! (MikkTSpace, `concordia_import_model::finish_mesh`). Trigonometry is `libm`'s, so the bytes
//! are the same on every OS (as `shapes::sphere`).

use std::f32::consts::{PI, TAU};

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::data::MeshData;

/// The most vertices a primitive may have (larger parameters are refused, not built).
pub const MAX_PRIMITIVE_VERTICES: u64 = 1 << 22;

/// A primitive's parameters can't build a mesh.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("primitive {field}: {reason}")]
pub struct PrimitiveError {
    /// The parameter.
    pub field: &'static str,
    /// Why.
    pub reason: String,
}

/// The axis a plane faces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum PlaneFacing {
    /// +X.
    X,
    /// +Y (a floor).
    #[default]
    Y,
    /// +Z (a quad facing the default camera).
    Z,
}

/// A parametric mesh, centred on the origin unless an offset says otherwise.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum Primitive {
    /// A box; UVs in a 3×2 atlas (front, right, back / left, top, bottom).
    Box {
        /// Width, height, depth.
        size: [f32; 3],
        /// Extra cuts along X, Y, Z.
        subdivide: [u32; 3],
    },
    /// A UV sphere (an ellipsoid when `height` ≠ 2 × radius).
    Sphere {
        /// Radius.
        radius: f32,
        /// Full height (the hemisphere's height when `hemisphere`).
        height: f32,
        /// Steps around (≥ 3).
        radial_segments: u32,
        /// Latitude rows between the poles (≥ 1).
        rings: u32,
        /// Only the upper half, closed by a flat disc.
        hemisphere: bool,
    },
    /// A cylinder capped by hemispheres, along Y; UVs in thirds (top cap, side, bottom cap).
    Capsule {
        /// Radius (at most half the height).
        radius: f32,
        /// Total height, caps included.
        height: f32,
        /// Steps around (≥ 3).
        radial_segments: u32,
        /// Extra rows per section.
        rings: u32,
    },
    /// A cylinder or cone along Y; the side takes the upper half of the UVs, the caps the lower.
    Cylinder {
        /// Top radius (0: a point).
        top_radius: f32,
        /// Bottom radius (0: a point).
        bottom_radius: f32,
        /// Height.
        height: f32,
        /// Steps around (≥ 3).
        radial_segments: u32,
        /// Extra rows along the side.
        rings: u32,
        /// Closes the top.
        cap_top: bool,
        /// Closes the bottom.
        cap_bottom: bool,
    },
    /// A flat rectangle.
    Plane {
        /// Extent along the plane's two axes.
        size: [f32; 2],
        /// Extra cuts along its two axes.
        subdivide: [u32; 2],
        /// Moves the plane off the origin.
        center_offset: [f32; 3],
        /// The axis it faces.
        facing: PlaneFacing,
    },
    /// A triangular prism along Z (apex at the top); UVs in the box's 3×2 atlas.
    Prism {
        /// Where the apex sits across the width, 0 (left) to 1 (right).
        left_to_right: f32,
        /// Width, height, depth.
        size: [f32; 3],
    },
    /// A torus around Y.
    Torus {
        /// Hole radius.
        inner_radius: f32,
        /// Outer radius.
        outer_radius: f32,
        /// Steps around Y (≥ 3).
        rings: u32,
        /// Steps around the tube (≥ 3).
        ring_segments: u32,
    },
}

impl Primitive {
    /// The vertex count [`Primitive::build`] gives (before any check).
    pub fn vertex_count(&self) -> u64 {
        let grid = |cols: u32, rows: u32| (u64::from(cols) + 1).saturating_mul(u64::from(rows) + 1);
        match *self {
            Self::Box {
                subdivide: [w, h, d],
                ..
            } => {
                let [w, h, d] = [w, h, d].map(|c| c.saturating_add(1));
                grid(w, h)
                    .saturating_add(grid(d, h))
                    .saturating_add(grid(w, d))
                    .saturating_mul(2)
            }
            Self::Sphere {
                radial_segments,
                rings,
                ..
            } => grid(radial_segments, rings.saturating_add(1)),
            Self::Capsule {
                radial_segments,
                rings,
                ..
            } => grid(radial_segments, rings.saturating_add(1)).saturating_mul(3),
            Self::Cylinder {
                top_radius,
                bottom_radius,
                radial_segments,
                rings,
                cap_top,
                cap_bottom,
                ..
            } => {
                let caps = [(cap_top, top_radius), (cap_bottom, bottom_radius)]
                    .iter()
                    .filter(|(on, r)| *on && *r > 0.0)
                    .count() as u64;
                grid(radial_segments, rings.saturating_add(1))
                    .saturating_add(caps * (u64::from(radial_segments) + 2))
            }
            Self::Plane {
                subdivide: [w, d], ..
            } => grid(w.saturating_add(1), d.saturating_add(1)),
            Self::Prism { .. } => 18,
            Self::Torus {
                rings,
                ring_segments,
                ..
            } => grid(rings, ring_segments),
        }
    }

    /// Refuses parameters that build no mesh, or too large a one.
    pub fn check(&self) -> Result<(), PrimitiveError> {
        match *self {
            Self::Box { size, .. } => size.iter().try_for_each(|s| positive("size", *s)),
            Self::Sphere {
                radius,
                height,
                radial_segments,
                rings,
                ..
            } => {
                positive("radius", radius)?;
                positive("height", height)?;
                at_least("radial_segments", radial_segments, 3)?;
                at_least("rings", rings, 1)
            }
            Self::Capsule {
                radius,
                height,
                radial_segments,
                ..
            } => {
                positive("radius", radius)?;
                positive("height", height)?;
                if 2.0 * radius > height {
                    return Err(invalid(
                        "radius",
                        format!("{radius} is more than half the height {height}"),
                    ));
                }
                at_least("radial_segments", radial_segments, 3)
            }
            Self::Cylinder {
                top_radius,
                bottom_radius,
                height,
                radial_segments,
                ..
            } => {
                not_negative("top_radius", top_radius)?;
                not_negative("bottom_radius", bottom_radius)?;
                if top_radius == 0.0 && bottom_radius == 0.0 {
                    return Err(invalid("top_radius", "both radii are 0".to_owned()));
                }
                positive("height", height)?;
                at_least("radial_segments", radial_segments, 3)
            }
            Self::Plane {
                size,
                center_offset,
                ..
            } => {
                size.iter().try_for_each(|s| positive("size", *s))?;
                match center_offset.iter().all(|c| c.is_finite()) {
                    true => Ok(()),
                    false => Err(invalid("center_offset", "must be finite".to_owned())),
                }
            }
            Self::Prism {
                left_to_right,
                size,
            } => {
                size.iter().try_for_each(|s| positive("size", *s))?;
                match left_to_right.is_finite() {
                    true => Ok(()),
                    false => Err(invalid("left_to_right", "must be finite".to_owned())),
                }
            }
            Self::Torus {
                inner_radius,
                outer_radius,
                rings,
                ring_segments,
            } => {
                positive("inner_radius", inner_radius)?;
                positive("outer_radius", outer_radius)?;
                if inner_radius == outer_radius {
                    return Err(invalid(
                        "inner_radius",
                        "equals the outer radius".to_owned(),
                    ));
                }
                at_least("rings", rings, 3)?;
                at_least("ring_segments", ring_segments, 3)
            }
        }?;
        match self.vertex_count() <= MAX_PRIMITIVE_VERTICES {
            true => Ok(()),
            false => Err(invalid(
                "subdivisions",
                format!(
                    "{} vertices is more than {MAX_PRIMITIVE_VERTICES}",
                    self.vertex_count()
                ),
            )),
        }
    }

    /// The mesh: positions, normals, UVs, indices and bounds (no tangents).
    pub fn build(&self) -> Result<MeshData, PrimitiveError> {
        self.check()?;
        let mut out = Out::default();
        match *self {
            Self::Box { size, subdivide } => cuboid(&mut out, size, subdivide),
            Self::Sphere {
                radius,
                height,
                radial_segments,
                rings,
                hemisphere,
            } => sphere(&mut out, radius, height, radial_segments, rings, hemisphere),
            Self::Capsule {
                radius,
                height,
                radial_segments,
                rings,
            } => capsule(&mut out, radius, height, radial_segments, rings),
            Self::Cylinder { .. } => cylinder(&mut out, self),
            Self::Plane {
                size,
                subdivide,
                center_offset,
                facing,
            } => plane(&mut out, size, subdivide, center_offset, facing),
            Self::Prism {
                left_to_right,
                size,
            } => prism(&mut out, left_to_right, size),
            Self::Torus {
                inner_radius,
                outer_radius,
                rings,
                ring_segments,
            } => torus(&mut out, inner_radius, outer_radius, rings, ring_segments),
        }
        Ok(out.finish())
    }
}

/// Turns a mesh inside out: normals negated, triangles reversed (tangent handedness kept).
pub fn flip_faces(mesh: &mut MeshData) {
    for n in &mut mesh.normals {
        *n = n.map(|c| -c);
    }
    for t in &mut mesh.tangents {
        t[3] = -t[3];
    }
    for tri in mesh.indices.as_chunks_mut::<3>().0 {
        tri.swap(1, 2);
    }
}

fn invalid(field: &'static str, reason: String) -> PrimitiveError {
    PrimitiveError { field, reason }
}

fn positive(field: &'static str, v: f32) -> Result<(), PrimitiveError> {
    match v.is_finite() && v > 0.0 {
        true => Ok(()),
        false => Err(invalid(field, format!("{v} must be a positive number"))),
    }
}

fn not_negative(field: &'static str, v: f32) -> Result<(), PrimitiveError> {
    match v.is_finite() && v >= 0.0 {
        true => Ok(()),
        false => Err(invalid(field, format!("{v} must be a number ≥ 0"))),
    }
}

fn at_least(field: &'static str, n: u32, least: u32) -> Result<(), PrimitiveError> {
    match n >= least {
        true => Ok(()),
        false => Err(invalid(field, format!("{n} is fewer than {least}"))),
    }
}

type V3 = [f32; 3];

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale(a: V3, s: f32) -> V3 {
    a.map(|c| c * s)
}

fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn normalize(v: V3) -> V3 {
    let len = dot(v, v).sqrt();
    match len > 0.0 {
        true => scale(v, 1.0 / len),
        false => [0.0, 1.0, 0.0],
    }
}

/// Vertices and triangles under construction.
#[derive(Default)]
struct Out {
    positions: Vec<V3>,
    normals: Vec<V3>,
    uv0: Vec<[f32; 2]>,
    indices: Vec<u32>,
}

impl Out {
    fn vertex(&mut self, p: V3, n: V3, uv: [f32; 2]) -> u32 {
        self.positions.push(p);
        self.normals.push(normalize(n));
        self.uv0.push(uv);
        (self.positions.len() - 1) as u32
    }

    /// A triangle facing the way its vertex normals point; one with two equal corners is skipped.
    fn triangle(&mut self, a: u32, b: u32, c: u32) {
        let [pa, pb, pc] = [a, b, c].map(|i| self.positions[i as usize]);
        if pa == pb || pb == pc || pa == pc {
            return;
        }
        let face = cross(sub(pb, pa), sub(pc, pa));
        let want = [a, b, c]
            .iter()
            .fold([0.0; 3], |s, &i| add(s, self.normals[i as usize]));
        match dot(face, want) < 0.0 {
            true => self.indices.extend([a, c, b]),
            false => self.indices.extend([a, b, c]),
        }
    }

    /// A `cols` × `rows` grid of quads; `at(i, j)` gives vertex (column i, row j).
    fn grid(&mut self, cols: u32, rows: u32, at: impl Fn(u32, u32) -> (V3, V3, [f32; 2])) {
        let base = self.positions.len() as u32;
        for j in 0..=rows {
            for i in 0..=cols {
                let (p, n, uv) = at(i, j);
                self.vertex(p, n, uv);
            }
        }
        let k = |i: u32, j: u32| base + j * (cols + 1) + i;
        for j in 0..rows {
            for i in 0..cols {
                self.triangle(k(i, j), k(i + 1, j), k(i + 1, j + 1));
                self.triangle(k(i, j), k(i + 1, j + 1), k(i, j + 1));
            }
        }
    }

    fn finish(self) -> MeshData {
        MeshData {
            aabb: MeshData::compute_aabb(&self.positions),
            positions: self.positions,
            normals: self.normals,
            uv0: self.uv0,
            indices: self.indices,
            ..MeshData::default()
        }
    }
}

/// One flat face: `right` runs along increasing U, `up` against increasing V; `uv` is its
/// rectangle (origin, size) in the texture.
struct Face {
    center: V3,
    right: V3,
    up: V3,
    extent: [f32; 2],
    cuts: [u32; 2],
    uv: ([f32; 2], [f32; 2]),
}

impl Face {
    fn add_to(&self, out: &mut Out) {
        let normal = normalize(cross(self.right, self.up));
        let (cols, rows) = (self.cuts[0] + 1, self.cuts[1] + 1);
        out.grid(cols, rows, |i, j| {
            let (u, v) = (i as f32 / cols as f32, j as f32 / rows as f32);
            let p = add(
                self.center,
                add(
                    scale(self.right, (u - 0.5) * self.extent[0]),
                    scale(self.up, (0.5 - v) * self.extent[1]),
                ),
            );
            let (o, s) = self.uv;
            (p, normal, [o[0] + u * s[0], o[1] + v * s[1]])
        });
    }
}

const X: V3 = [1.0, 0.0, 0.0];
const Y: V3 = [0.0, 1.0, 0.0];
const Z: V3 = [0.0, 0.0, 1.0];
const THIRD: f32 = 1.0 / 3.0;

fn neg(v: V3) -> V3 {
    scale(v, -1.0)
}

/// Cell `(col, row)` of the 3×2 box atlas.
fn cell(col: u32, row: u32) -> ([f32; 2], [f32; 2]) {
    ([col as f32 * THIRD, row as f32 * 0.5], [THIRD, 0.5])
}

fn cuboid(out: &mut Out, size: V3, [w, h, d]: [u32; 3]) {
    let half = scale(size, 0.5);
    let faces = [
        (
            scale(Z, half[2]),
            X,
            Y,
            [size[0], size[1]],
            [w, h],
            cell(0, 0),
        ),
        (
            scale(X, half[0]),
            neg(Z),
            Y,
            [size[2], size[1]],
            [d, h],
            cell(1, 0),
        ),
        (
            scale(Z, -half[2]),
            neg(X),
            Y,
            [size[0], size[1]],
            [w, h],
            cell(2, 0),
        ),
        (
            scale(X, -half[0]),
            Z,
            Y,
            [size[2], size[1]],
            [d, h],
            cell(0, 1),
        ),
        (
            scale(Y, half[1]),
            neg(X),
            Z,
            [size[0], size[2]],
            [w, d],
            cell(1, 1),
        ),
        (
            scale(Y, -half[1]),
            X,
            Z,
            [size[0], size[2]],
            [w, d],
            cell(2, 1),
        ),
    ];
    for (center, right, up, extent, cuts, uv) in faces {
        Face {
            center,
            right,
            up,
            extent,
            cuts,
            uv,
        }
        .add_to(out);
    }
}

fn plane(out: &mut Out, size: [f32; 2], cuts: [u32; 2], offset: V3, facing: PlaneFacing) {
    let (right, up) = match facing {
        PlaneFacing::X => (neg(Z), Y),
        PlaneFacing::Y => (X, neg(Z)),
        PlaneFacing::Z => (X, Y),
    };
    Face {
        center: offset,
        right,
        up,
        extent: size,
        cuts,
        uv: ([0.0, 0.0], [1.0, 1.0]),
    }
    .add_to(out);
}

/// The (x, z) direction of column `i` of `segments` around Y: +Z at 0, turning towards +X,
/// `phase` turns on; the last column equals the first.
fn column(i: u32, segments: u32, phase: f32) -> (f32, f32) {
    libm::sincosf(TAU * ((i % segments) as f32 / segments as f32 + phase))
}

fn sphere(out: &mut Out, radius: f32, height: f32, segments: u32, rings: u32, hemisphere: bool) {
    let bands = rings + 1;
    let stretch = height / radius * if hemisphere { 1.0 } else { 0.5 };
    out.grid(segments, bands, |i, j| {
        let v = j as f32 / bands as f32;
        let (w, y) = match j == bands {
            true => (0.0, -1.0),
            false => libm::sincosf(PI * v),
        };
        let (x, z) = column(i, segments, 0.0);
        let uv = [i as f32 / segments as f32, v];
        if hemisphere && y < 0.0 {
            return ([x * radius * w, 0.0, z * radius * w], neg(Y), uv);
        }
        let p = [x * w * radius, y * stretch * radius, z * w * radius];
        (p, [x * w * stretch, y, z * w * stretch], uv)
    });
}

/// A capsule section's (sin, cos) from the top pole at V in 0..=1.
type Ring = dyn Fn(f32) -> (f32, f32);

fn capsule(out: &mut Out, radius: f32, height: f32, segments: u32, rings: u32) {
    let rows = rings + 1;
    let mid = 0.5 * height - radius;
    // (sin, cos) of the angle from the top pole for each section, and its centre and V band.
    let sections: [(&Ring, f32, f32); 3] = [
        (&|v| ends(v, (1.0, 0.0), 0.5 * PI * v), mid, 0.0),
        (&|_| (1.0, 0.0), 0.0, THIRD),
        (
            &|v| ends(v, (0.0, -1.0), 0.5 * PI * (1.0 + v)),
            -mid,
            2.0 * THIRD,
        ),
    ];
    for (k, (ring, center, band)) in sections.into_iter().enumerate() {
        out.grid(segments, rows, |i, j| {
            let v = j as f32 / rows as f32;
            let (w, y) = ring(v);
            let (x, z) = column(i, segments, 0.5);
            let n = [x * w, y, z * w];
            let p = match k {
                1 => [x * radius, mid - 2.0 * mid * v, z * radius],
                _ => add(scale(n, radius), [0.0, center, 0.0]),
            };
            (p, n, [i as f32 / segments as f32, band + v * THIRD])
        });
    }
}

/// (sin, cos) of `angle`, exactly `last` at the section's end (v = 1), so poles meet.
fn ends(v: f32, last: (f32, f32), angle: f32) -> (f32, f32) {
    match v >= 1.0 {
        true => last,
        false => libm::sincosf(angle),
    }
}

fn cylinder(out: &mut Out, shape: &Primitive) {
    let Primitive::Cylinder {
        top_radius,
        bottom_radius,
        height,
        radial_segments: segments,
        rings,
        cap_top,
        cap_bottom,
    } = *shape
    else {
        return;
    };
    let rows = rings + 1;
    let slope = (bottom_radius - top_radius) / height;
    out.grid(segments, rows, |i, j| {
        let v = j as f32 / rows as f32;
        let r = top_radius + (bottom_radius - top_radius) * v;
        let (x, z) = column(i, segments, 0.0);
        let p = [x * r, 0.5 * height - height * v, z * r];
        (p, [x, slope, z], [i as f32 / segments as f32, 0.5 * v])
    });
    if cap_top && top_radius > 0.0 {
        cap(out, top_radius, 0.5 * height, segments, 1.0);
    }
    if cap_bottom && bottom_radius > 0.0 {
        cap(out, bottom_radius, -0.5 * height, segments, -1.0);
    }
}

/// A disc at height `y` facing `up` (±1); the top cap's UVs sit at (0.25, 0.75), the bottom's
/// at (0.75, 0.75).
fn cap(out: &mut Out, radius: f32, y: f32, segments: u32, up: f32) {
    let n = [0.0, up, 0.0];
    let u0 = if up > 0.0 { 0.25 } else { 0.75 };
    let centre = out.vertex([0.0, y, 0.0], n, [u0, 0.75]);
    let ring: Vec<u32> = (0..=segments)
        .map(|i| {
            let (x, z) = column(i, segments, 0.0);
            let v = 0.75 + up * z * 0.25;
            out.vertex([x * radius, y, z * radius], n, [u0 + x * 0.25, v])
        })
        .collect();
    for pair in ring.windows(2) {
        out.triangle(centre, pair[0], pair[1]);
    }
}

fn prism(out: &mut Out, left_to_right: f32, size: V3) {
    let [hx, hy, hz] = scale(size, 0.5);
    let apex_x = -hx + left_to_right * size[0];
    let (bl, br, top) = ([-hx, -hy], [hx, -hy], [apex_x, hy]);
    for (z, uv) in [(hz, cell(0, 0)), (-hz, cell(2, 0))] {
        let n = [0.0, 0.0, z.signum()];
        let corner = |p: [f32; 2]| {
            let u = (p[0] + hx) / size[0];
            let u = if z > 0.0 { u } else { 1.0 - u };
            let v = (hy - p[1]) / size[1];
            (
                [p[0], p[1], z],
                [uv.0[0] + u * uv.1[0], uv.0[1] + v * uv.1[1]],
            )
        };
        let [a, b, c] = [bl, br, top].map(|p| {
            let (pos, t) = corner(p);
            out.vertex(pos, n, t)
        });
        out.triangle(a, b, c);
    }
    let slopes = [
        (br, top, cell(1, 0)),
        (top, bl, cell(0, 1)),
        (bl, br, cell(2, 1)),
    ];
    for (from, to, uv) in slopes {
        let edge = [to[0] - from[0], to[1] - from[1], 0.0];
        let len = dot(edge, edge).sqrt();
        let centre = [0.5 * (from[0] + to[0]), 0.5 * (from[1] + to[1]), 0.0];
        Face {
            center: centre,
            right: scale(edge, 1.0 / len),
            up: Z,
            extent: [len, size[2]],
            cuts: [0, 0],
            uv,
        }
        .add_to(out);
    }
}

fn torus(out: &mut Out, inner: f32, outer: f32, rings: u32, ring_segments: u32) {
    let (lo, hi) = (inner.min(outer), inner.max(outer));
    let tube = 0.5 * (hi - lo);
    let centre = lo + tube;
    out.grid(ring_segments, rings, |j, i| {
        let (x, z) = column(i, rings, 0.5);
        let (s, c) = libm::sincosf(TAU * (j % ring_segments) as f32 / ring_segments as f32);
        let (nr, ny) = (-c, s);
        let r = centre + tube * nr;
        let p = [x * r, tube * ny, z * r];
        let uv = [i as f32 / rings as f32, j as f32 / ring_segments as f32];
        (p, [x * nr, ny, z * nr], uv)
    });
}
