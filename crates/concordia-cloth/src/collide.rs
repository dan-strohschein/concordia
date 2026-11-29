//! Collision primitives (M8 8.9): what cloth collides with, in world space, independent of where
//! the shapes come from (body proxies, Jolt's world). Round shapes are the convex hull of two
//! spheres (a sphere, a capsule or a tapered capsule); convex shapes are a set of planes.
//!
//! Both solvers use the same precomputed numbers ([`Round`]), so the GPU kernel repeats this
//! arithmetic operation for operation.

use concordia_core::math::Vec3;

use crate::ClothError;

/// Below this, a length counts as zero (a point on an axis, two coincident centres).
pub(crate) const TINY: f32 = 1e-7;

/// A plane bounding a convex shape: points with `normal · p <= offset` are on its inside.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plane {
    normal: Vec3,
    offset: f32,
}

impl Plane {
    /// A plane with outward `normal` (normalized here) at signed distance `offset` from the origin.
    pub fn new(normal: Vec3, offset: f32) -> Result<Self, ClothError> {
        let length = normal.length();
        if !(normal.is_finite() && length > TINY && offset.is_finite()) {
            return Err(ClothError::Invalid(format!(
                "a plane needs a finite, non-zero normal and a finite offset, got {normal} and \
                 {offset}"
            )));
        }
        Ok(Self {
            normal: normal / length,
            offset: offset / length,
        })
    }

    /// The plane through `point` facing `normal`.
    pub fn through(point: Vec3, normal: Vec3) -> Result<Self, ClothError> {
        Self::new(normal, normal.dot(point))
    }

    /// The unit outward normal.
    pub fn normal(&self) -> Vec3 {
        self.normal
    }

    /// The signed distance of the plane from the origin, along its normal.
    pub fn offset(&self) -> f32 {
        self.offset
    }
}

/// A shape cloth collides with, in world space.
#[derive(Debug, Clone, PartialEq)]
pub struct Primitive(pub(crate) Shape);

/// A primitive's geometry, with what both solvers need precomputed.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Shape {
    /// The convex hull of two spheres.
    Round(Round),
    /// The intersection of half-spaces.
    Convex(Vec<Plane>),
}

/// The convex hull of the spheres at `a` (radius `ra`) and `b` (radius `rb`). In the plane
/// through the axis, its side is the line touching both circles: with `k = (ra - rb) / length`
/// and `c = √(1 - k²)`, its outward normal is `k · axis + c · radial`. `length` is 0 for a sphere
/// (one sphere inside the other is the bigger one).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Round {
    pub(crate) a: Vec3,
    pub(crate) ra: f32,
    pub(crate) b: Vec3,
    pub(crate) rb: f32,
    /// The unit direction from `a` to `b` (any unit vector for a sphere).
    pub(crate) axis: Vec3,
    pub(crate) length: f32,
    /// A unit vector across the axis: the outward direction of a point on the axis.
    pub(crate) across: Vec3,
    pub(crate) k: f32,
    pub(crate) c: f32,
}

impl Round {
    fn new(a: Vec3, b: Vec3, ra: f32, rb: f32) -> Self {
        let length = a.distance(b);
        if length <= (ra - rb).abs() || length <= TINY {
            let (centre, r) = if rb > ra { (b, rb) } else { (a, ra) };
            return Self::sphere(centre, r);
        }
        let axis = (b - a) / length;
        let k = (ra - rb) / length;
        Self {
            a,
            ra,
            b,
            rb,
            axis,
            length,
            across: axis.any_orthonormal_vector(),
            k,
            c: (1.0 - k * k).sqrt(),
        }
    }

    fn sphere(centre: Vec3, r: f32) -> Self {
        Self {
            a: centre,
            ra: r,
            b: centre,
            rb: r,
            axis: Vec3::Y,
            length: 0.0,
            across: Vec3::Y,
            k: 0.0,
            c: 1.0,
        }
    }

    /// The signed distance from `p` and the outward normal there.
    fn contact(&self, p: Vec3) -> (f32, Vec3) {
        if self.length == 0.0 {
            return sphere_contact(p, self.a, self.ra, self.across);
        }
        let rel = p - self.a;
        let x = rel.dot(self.axis);
        let radial = rel - self.axis * x;
        let y = radial.length();
        let out = if y > TINY { radial / y } else { self.across };
        let s = x * self.c - y * self.k;
        if s < 0.0 {
            sphere_contact(p, self.a, self.ra, out)
        } else if s > self.length * self.c {
            sphere_contact(p, self.b, self.rb, out)
        } else {
            let normal = self.axis * self.k + out * self.c;
            (x * self.k + y * self.c - self.ra, normal)
        }
    }
}

/// The signed distance from `p` to a sphere and its outward normal (`fallback` at the centre).
fn sphere_contact(p: Vec3, centre: Vec3, r: f32, fallback: Vec3) -> (f32, Vec3) {
    let away = p - centre;
    let d = away.length();
    let normal = if d > TINY { away / d } else { fallback };
    (d - r, normal)
}

/// The deepest plane: the signed distance from `p` and that plane's normal (the first of equals;
/// no infinities, like the kernel).
fn convex_contact(planes: &[Plane], p: Vec3) -> (f32, Vec3) {
    debug_assert!(!planes.is_empty());
    let mut best = (planes[0].normal.dot(p) - planes[0].offset, planes[0].normal);
    for plane in &planes[1..] {
        let d = plane.normal.dot(p) - plane.offset;
        if d > best.0 {
            best = (d, plane.normal);
        }
    }
    best
}

/// A radius: finite and 0 or more.
fn radius(name: &str, r: f32) -> Result<(), ClothError> {
    match r.is_finite() && r >= 0.0 {
        true => Ok(()),
        false => Err(ClothError::Invalid(format!(
            "{name} must be finite and 0 or more, got {r}"
        ))),
    }
}

impl Primitive {
    /// A sphere.
    pub fn sphere(centre: Vec3, radius: f32) -> Result<Self, ClothError> {
        Self::tapered_capsule(centre, centre, radius, radius)
    }

    /// A capsule: the segment from `a` to `b`, `radius` thick.
    pub fn capsule(a: Vec3, b: Vec3, radius: f32) -> Result<Self, ClothError> {
        Self::tapered_capsule(a, b, radius, radius)
    }

    /// A tapered capsule: the convex hull of a sphere at `a` and one at `b`.
    pub fn tapered_capsule(
        a: Vec3,
        b: Vec3,
        radius_a: f32,
        radius_b: f32,
    ) -> Result<Self, ClothError> {
        if !(a.is_finite() && b.is_finite()) {
            return Err(ClothError::Invalid(format!(
                "a round collider's ends must be finite, got {a} and {b}"
            )));
        }
        radius("radius_a", radius_a)?;
        radius("radius_b", radius_b)?;
        Ok(Self(Shape::Round(Round::new(a, b, radius_a, radius_b))))
    }

    /// The convex shape inside every plane (at least one).
    pub fn convex(planes: Vec<Plane>) -> Result<Self, ClothError> {
        if planes.is_empty() {
            return Err(ClothError::Invalid(
                "a convex collider needs at least one plane".into(),
            ));
        }
        Ok(Self(Shape::Convex(planes)))
    }

    /// Everything behind the plane through `point` facing `normal` (a floor, a wall).
    pub fn half_space(point: Vec3, normal: Vec3) -> Result<Self, ClothError> {
        Self::convex(vec![Plane::through(point, normal)?])
    }

    /// The signed distance from `p` to the surface (negative inside).
    pub fn distance(&self, p: Vec3) -> f32 {
        self.contact(p).0
    }

    /// The signed distance from `p` and the outward normal there.
    pub(crate) fn contact(&self, p: Vec3) -> (f32, Vec3) {
        match &self.0 {
            Shape::Round(round) => round.contact(p),
            Shape::Convex(planes) => convex_contact(planes, p),
        }
    }
}

/// Pushes `p` (which was at `from` when the substep began) out to `thickness` from each collider
/// in turn, then takes friction off its sliding: Coulomb-like, by `friction` times how far it was
/// pushed (Macklin et al., "Unified Particle Physics", 2014).
pub(crate) fn collide(p: &mut Vec3, from: Vec3, colliders: &[Primitive], thickness: f32, mu: f32) {
    for collider in colliders {
        let (d, n) = collider.contact(*p);
        if d >= thickness {
            continue;
        }
        let depth = thickness - d;
        *p += n * depth;
        let moved = *p - from;
        let slide = moved - n * moved.dot(n);
        let length = slide.length();
        if length > TINY {
            *p -= slide * (mu * depth / length).min(1.0);
        }
    }
}
