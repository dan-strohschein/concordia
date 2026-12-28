//! Jolt's world as cloth colliders (M8 8.9): the adapter from `concordia-physics` to
//! [`Primitive`]s. Bodies near the cloth come from Jolt's broad phase
//! ([`PhysicsRuntime::bodies_in_box`]); each collider becomes round or convex primitives.

use concordia_core::math::{Quat, Vec3, portable};
use concordia_physics::{ColliderShape, LayerMask, NearbyBody, PhysicsRuntime, hull_triangles};

use crate::{ClothError, ColliderSource, Plane, Primitive};

/// Sides of the prism standing in for a cylinder (its faces touch the cylinder).
const CYLINDER_SIDES: u32 = 16;

/// A physics world's solid bodies on some layers, as a [`ColliderSource`].
#[derive(Debug, Clone, Copy)]
pub struct WorldColliders<'a> {
    /// The physics world.
    pub physics: &'a PhysicsRuntime,
    /// The layers cloth collides with.
    pub layers: LayerMask,
}

impl ColliderSource for WorldColliders<'_> {
    fn colliders_near(&self, min: Vec3, max: Vec3) -> Result<Vec<Primitive>, ClothError> {
        let bodies = self
            .physics
            .bodies_in_box(min, max, self.layers)
            .map_err(|e| ClothError::Invalid(e.to_string()))?;
        let mut out = Vec::new();
        for body in &bodies {
            out.extend(primitives(body)?);
        }
        Ok(out)
    }
}

/// Where a collider sits in the world: its body's pose, then its offset.
#[derive(Debug, Clone, Copy)]
struct Pose {
    position: Vec3,
    rotation: Quat,
}

impl Pose {
    fn point(&self, local: Vec3) -> Vec3 {
        self.position + self.rotation * local
    }
}

/// A body's collider as primitives, where it is now (a compound gives one per part).
pub fn primitives(body: &NearbyBody) -> Result<Vec<Primitive>, ClothError> {
    // The shape's own pose: the body's, moved by the collider's offset and rotation.
    let pose = Pose {
        position: body.position + body.rotation * body.collider.offset,
        rotation: body.rotation * body.collider.rotation,
    };
    let offset = Vec3::ZERO;
    let centre = pose.position;
    let r = pose.rotation;
    Ok(match &body.collider.shape {
        ColliderShape::Box { half_extents } => vec![box_shape(centre, r, *half_extents)?],
        ColliderShape::Sphere { radius } => vec![Primitive::sphere(centre, *radius)?],
        ColliderShape::Capsule {
            half_height,
            radius,
        } => {
            let up = r * Vec3::new(0.0, *half_height, 0.0);
            vec![Primitive::capsule(centre - up, centre + up, *radius)?]
        }
        ColliderShape::Cylinder {
            half_height,
            radius,
        } => vec![cylinder(centre, r, *half_height, *radius)?],
        ColliderShape::ConvexHull { points } => vec![hull(&pose, offset, points)?],
        ColliderShape::Compound { parts } => parts
            .iter()
            .map(|part| hull(&pose, offset, part))
            .collect::<Result<_, _>>()?,
        // Cloth collides with convex primitives; a triangle mesh or height field has none.
        ColliderShape::TriMesh { .. } | ColliderShape::HeightField { .. } => Vec::new(),
    })
}

/// A box as its six face planes.
fn box_shape(centre: Vec3, r: Quat, half: Vec3) -> Result<Primitive, ClothError> {
    let mut planes = Vec::with_capacity(6);
    for (axis, h) in [(Vec3::X, half.x), (Vec3::Y, half.y), (Vec3::Z, half.z)] {
        for n in [r * axis, r * -axis] {
            planes.push(Plane::new(n, n.dot(centre) + h)?);
        }
    }
    Primitive::convex(planes)
}

/// A Y-aligned cylinder as a prism whose sides touch it, and its two caps.
fn cylinder(centre: Vec3, r: Quat, half_height: f32, radius: f32) -> Result<Primitive, ClothError> {
    let mut planes = Vec::with_capacity(CYLINDER_SIDES as usize + 2);
    for n in [r * Vec3::Y, r * Vec3::NEG_Y] {
        planes.push(Plane::new(n, n.dot(centre) + half_height)?);
    }
    for k in 0..CYLINDER_SIDES {
        let a = k as f32 * std::f32::consts::TAU / CYLINDER_SIDES as f32;
        let n = r * Vec3::new(portable::cosf(a), 0.0, portable::sinf(a));
        planes.push(Plane::new(n, n.dot(centre) + radius)?);
    }
    Primitive::convex(planes)
}

/// A hull's face planes: the normals of Jolt's hull faces, each pushed out to the furthest point
/// (Jolt places those faces around the centre of mass; the points say where the hull really is).
fn hull(pose: &Pose, offset: Vec3, points: &[Vec3]) -> Result<Primitive, ClothError> {
    let faces = hull_triangles(points).map_err(|e| ClothError::Mesh(e.to_string()))?;
    let world: Vec<Vec3> = points.iter().map(|p| pose.point(offset + *p)).collect();
    let mut normals: Vec<Vec3> = Vec::new();
    for [a, b, c] in faces {
        let n = pose.rotation * (b - a).cross(c - a).normalize_or_zero();
        if n != Vec3::ZERO && !normals.iter().any(|m| m.dot(n) > 1.0 - 1e-6) {
            normals.push(n);
        }
    }
    let planes = normals
        .into_iter()
        .map(|n| {
            let reach = world
                .iter()
                .map(|p| n.dot(*p))
                .fold(f32::NEG_INFINITY, f32::max);
            Plane::new(n, reach)
        })
        .collect::<Result<_, _>>()?;
    Primitive::convex(planes)
}
