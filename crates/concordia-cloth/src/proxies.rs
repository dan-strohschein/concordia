//! Body proxies (M8 8.9): spheres, capsules and tapered capsules attached to a skeleton's joints,
//! the wearer's body as cloth sees it. Generated from a skeleton and its skinned mesh, kept as
//! editable text (`.proxies.ron`), and posed each step by the same matrices that skin the mesh.

use concordia_anim::Skeleton;
use concordia_assets::MeshData;
use concordia_core::math::{Mat4, Vec3};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::{ClothError, Primitive};

/// A body proxies file's extension.
pub const PROXIES_EXTENSION: &str = ".proxies.ron";

/// A wearer's body proxies (`.proxies.ron`), shared by every garment it wears.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct BodyProxies {
    /// The proxies, in joint order.
    pub proxies: Vec<BodyProxy>,
}

/// One proxy, moved by one joint.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct BodyProxy {
    /// The joint that moves it (the skin's joint index).
    pub joint: u32,
    /// Its shape, in the bind mesh's space.
    pub shape: ProxyShape,
}

/// A proxy's shape, in the bind mesh's space (where the skinned mesh is at rest).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum ProxyShape {
    /// A sphere.
    Sphere {
        /// Its centre.
        centre: Vec3,
        /// Its radius (m).
        radius: f32,
    },
    /// A capsule around the segment from `a` to `b`.
    Capsule {
        /// One end.
        a: Vec3,
        /// The other end.
        b: Vec3,
        /// Its radius (m).
        radius: f32,
    },
    /// The convex hull of a sphere at `a` and one at `b`.
    TaperedCapsule {
        /// One end.
        a: Vec3,
        /// The other end.
        b: Vec3,
        /// The radius at `a` (m).
        radius_a: f32,
        /// The radius at `b` (m).
        radius_b: f32,
    },
}

impl BodyProxies {
    /// Proxies for `skeleton` from its skinned `mesh`: a segment from each joint to its children
    /// (a sphere for a leaf), its radii from the vertices the joint influences most.
    pub fn generate(skeleton: &Skeleton, mesh: &MeshData) -> Result<Self, ClothError> {
        let held = held_by(skeleton.len(), mesh)?;
        let binds = bind_positions(skeleton)?;
        let mut proxies = Vec::new();
        for (j, vertices) in held.iter().enumerate() {
            if vertices.is_empty() {
                continue;
            }
            let children: Vec<Vec3> = skeleton
                .joints()
                .iter()
                .enumerate()
                .filter(|(_, c)| c.parent == Some(j))
                .map(|(c, _)| binds[c])
                .collect();
            let points: Vec<Vec3> = vertices
                .iter()
                .map(|&v| Vec3::from_array(mesh.positions[v]))
                .collect();
            proxies.push(BodyProxy {
                joint: j as u32,
                shape: fit(binds[j], &children, &points),
            });
        }
        Ok(Self { proxies })
    }

    /// Checks every proxy against a skeleton of `joints` joints.
    pub fn validate(&self, joints: usize) -> Result<(), ClothError> {
        for (i, proxy) in self.proxies.iter().enumerate() {
            if proxy.joint as usize >= joints {
                return Err(ClothError::Invalid(format!(
                    "proxy {i}: joint {} of a skeleton of {joints}",
                    proxy.joint
                )));
            }
            let (a, b, ra, rb) = proxy.shape.round();
            Primitive::tapered_capsule(a, b, ra, rb)
                .map_err(|e| ClothError::Invalid(format!("proxy {i}: {e}")))?;
        }
        Ok(())
    }

    /// Each proxy moved by its joint's skinning matrix (`palette`, as `skin_vertices` takes).
    pub fn pose(&self, palette: &[Mat4]) -> Result<Vec<Primitive>, ClothError> {
        self.posed(palette)?
            .into_iter()
            .map(|(a, b, ra, rb)| Primitive::tapered_capsule(a, b, ra, rb))
            .collect()
    }

    /// Each proxy's ends and radii (as `ProxyShape::round`) moved by its joint's matrix.
    pub fn posed(&self, palette: &[Mat4]) -> Result<Vec<(Vec3, Vec3, f32, f32)>, ClothError> {
        self.validate(palette.len())?;
        Ok(self
            .proxies
            .iter()
            .map(|proxy| {
                let m = palette[proxy.joint as usize];
                let (a, b, ra, rb) = proxy.shape.round();
                let scale = mean_scale(&m);
                (
                    m.transform_point3(a),
                    m.transform_point3(b),
                    ra * scale,
                    rb * scale,
                )
            })
            .collect())
    }
}

impl ProxyShape {
    /// The ends and radii of the round shape it is (a sphere has both ends at its centre).
    pub fn round(&self) -> (Vec3, Vec3, f32, f32) {
        match *self {
            Self::Sphere { centre, radius } => (centre, centre, radius, radius),
            Self::Capsule { a, b, radius } => (a, b, radius, radius),
            Self::TaperedCapsule {
                a,
                b,
                radius_a,
                radius_b,
            } => (a, b, radius_a, radius_b),
        }
    }
}

/// The mean length of a matrix's axes (how much it scales a radius).
fn mean_scale(m: &Mat4) -> f32 {
    (m.x_axis.truncate().length() + m.y_axis.truncate().length() + m.z_axis.truncate().length())
        / 3.0
}

/// Each joint's vertices: those it has the largest weight on (ties: its first slot).
fn held_by(joints: usize, mesh: &MeshData) -> Result<Vec<Vec<usize>>, ClothError> {
    let n = mesh.positions.len();
    if mesh.joints.len() != n || mesh.weights.len() != n || n == 0 {
        return Err(ClothError::Mesh(format!(
            "proxies need a skinned mesh: {n} vertices, {} joints and {} weights",
            mesh.joints.len(),
            mesh.weights.len()
        )));
    }
    let mut held = vec![Vec::new(); joints];
    for (v, (js, ws)) in mesh.joints.iter().zip(&mesh.weights).enumerate() {
        let mut best = 0;
        for k in 1..4 {
            if ws[k] > ws[best] {
                best = k;
            }
        }
        let j = usize::from(js[best]);
        if j >= joints || ws[best].is_nan() || ws[best] <= 0.0 {
            return Err(ClothError::Mesh(format!(
                "vertex {v} is held by joint {j} (weight {}) of {joints}",
                ws[best]
            )));
        }
        held[j].push(v);
    }
    Ok(held)
}

/// Where each joint is at bind time, in the bind mesh's space.
fn bind_positions(skeleton: &Skeleton) -> Result<Vec<Vec3>, ClothError> {
    skeleton
        .joints()
        .iter()
        .map(|j| {
            let at = j.inverse_bind.inverse().transform_point3(Vec3::ZERO);
            match at.is_finite() {
                true => Ok(at),
                false => Err(ClothError::Mesh(format!(
                    "joint {} has no invertible bind matrix",
                    j.name
                ))),
            }
        })
        .collect()
}

/// A joint's proxy: toward its children's mean, with radii fitted to `points`, or a sphere
/// around `points` for a leaf (or a joint on top of its children).
fn fit(at: Vec3, children: &[Vec3], points: &[Vec3]) -> ProxyShape {
    debug_assert!(!points.is_empty());
    let to = children.iter().sum::<Vec3>() / children.len().max(1) as f32;
    if children.is_empty() || to.distance(at) < 1e-5 {
        let centre = points.iter().sum::<Vec3>() / points.len() as f32;
        let radius = points.iter().map(|p| p.distance(centre)).sum::<f32>() / points.len() as f32;
        return ProxyShape::Sphere { centre, radius };
    }
    let (radius_a, radius_b) = fit_radii(at, to, points);
    if (radius_a - radius_b).abs() <= 1e-3 * radius_a.max(radius_b) {
        return ProxyShape::Capsule {
            a: at,
            b: to,
            radius: (radius_a + radius_b) / 2.0,
        };
    }
    ProxyShape::TaperedCapsule {
        a: at,
        b: to,
        radius_a,
        radius_b,
    }
}

/// The radii at `a` and `b` of the line, in the distance from the segment against how far along
/// it each point lies, that best fits `points` (least squares; 0 or more).
fn fit_radii(a: Vec3, b: Vec3, points: &[Vec3]) -> (f32, f32) {
    let ab = b - a;
    let samples: Vec<(f32, f32)> = points
        .iter()
        .map(|p| {
            let t = ((*p - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0);
            (t, p.distance(a + ab * t))
        })
        .collect();
    let n = samples.len() as f32;
    let (mt, md) = samples
        .iter()
        .fold((0.0, 0.0), |(st, sd), (t, d)| (st + t / n, sd + d / n));
    let (cov, var) = samples.iter().fold((0.0, 0.0), |(c, v), (t, d)| {
        (c + (t - mt) * (d - md), v + (t - mt) * (t - mt))
    });
    let slope = if var > 1e-12 { cov / var } else { 0.0 };
    let at_a = md - slope * mt;
    (at_a.max(0.0), (at_a + slope).max(0.0))
}
