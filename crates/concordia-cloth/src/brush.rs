//! The garment paint brush (M8 8.10c): pure functions that paint, erase and smooth a per-vertex
//! map around points on the simulation mesh, with a falloff and an optional mirror.

use concordia_bvh::{Ray, Triangle};
use concordia_core::math::{Mat4, Vec3};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::ClothError;

/// What a dab does to the values under it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum BrushMode {
    /// Moves values towards the brush's value.
    #[default]
    Paint,
    /// Moves values back to the map's default.
    Erase,
    /// Moves values towards the mean of their mesh neighbours.
    Smooth,
}

/// How a dab's weight fades from its centre (1) to its rim (0).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum BrushFalloff {
    /// 1 − smoothstep: flat near the centre, soft at the rim.
    #[default]
    Smooth,
    /// Straight from 1 to 0.
    Linear,
    /// 1 everywhere inside.
    Constant,
}

/// One brush: its mode, value, radius and falloff.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Brush {
    /// What it does.
    pub mode: BrushMode,
    /// The value it paints.
    pub value: f32,
    /// Its radius (m, more than 0).
    pub radius: f32,
    /// How it fades.
    pub falloff: BrushFalloff,
}

/// Where a ray meets a surface.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceHit {
    /// The point.
    pub point: Vec3,
    /// The unit normal of the triangle hit (facing the ray's origin).
    pub normal: Vec3,
    /// Distance along the ray's unit direction.
    pub distance: f32,
}

impl BrushFalloff {
    /// The weight at `distance` from a dab of `radius` (0 outside it).
    pub fn weight(self, distance: f32, radius: f32) -> f32 {
        if !(radius > 0.0 && distance >= 0.0 && distance <= radius) {
            return 0.0;
        }
        let t = distance / radius;
        match self {
            Self::Smooth => 1.0 - t * t * (3.0 - 2.0 * t),
            Self::Linear => 1.0 - t,
            Self::Constant => 1.0,
        }
    }
}

impl Brush {
    /// Checks the value is finite and the radius finite and more than 0.
    pub fn validate(&self) -> Result<(), ClothError> {
        if !self.value.is_finite() {
            return Err(invalid(format!(
                "the brush value {} must be finite",
                self.value
            )));
        }
        if !(self.radius.is_finite() && self.radius > 0.0) {
            return Err(invalid(format!(
                "the brush radius {} must be finite and more than 0",
                self.radius
            )));
        }
        Ok(())
    }

    /// Where a value of `old` goes at `weight`, given its neighbours' mean and the erased value.
    fn apply(&self, old: f32, weight: f32, mean: f32, erased: f32) -> f32 {
        let target = match self.mode {
            BrushMode::Paint => self.value,
            BrushMode::Erase => erased,
            BrushMode::Smooth => mean,
        };
        old * (1.0 - weight) + target * weight
    }
}

/// Each vertex's neighbours along the triangles' edges, ascending and without repeats.
pub fn neighbours(vertices: usize, indices: &[u32]) -> Result<Vec<Vec<u32>>, ClothError> {
    let (faces, rest) = indices.as_chunks::<3>();
    if !rest.is_empty() {
        return Err(invalid(format!(
            "{} indices are not whole triangles",
            indices.len()
        )));
    }
    let mut out = vec![Vec::new(); vertices];
    for &[a, b, c] in faces {
        if let Some(&bad) = [a, b, c].iter().find(|&&i| i as usize >= vertices) {
            return Err(invalid(format!("index {bad} is past {vertices} vertices")));
        }
        for (x, y) in [(a, b), (b, c), (c, a)] {
            out[x as usize].push(y);
            out[y as usize].push(x);
        }
    }
    for list in &mut out {
        list.sort_unstable();
        list.dedup();
    }
    Ok(out)
}

/// `point` reflected through the plane x = 0 of `frame`'s space (the wearer's left and right).
pub fn mirror_x(point: Vec3, frame: Mat4) -> Vec3 {
    let local = frame.inverse().transform_point3(point);
    frame.transform_point3(Vec3::new(-local.x, local.y, local.z))
}

/// One dab at `centre`: each value within the radius moves by the falloff's weight towards the
/// brush's value (`Paint`), `erased` (`Erase`) or its neighbours' mean (`Smooth`, from the values
/// before the dab). Returns how many values changed.
pub fn dab(
    values: &mut [f32],
    positions: &[Vec3],
    neighbours: &[Vec<u32>],
    centre: Vec3,
    brush: &Brush,
    erased: f32,
) -> Result<usize, ClothError> {
    check(values, positions, neighbours, centre, brush, erased)?;
    let before = values.to_vec();
    let mut changed = 0;
    for (v, p) in positions.iter().enumerate() {
        let weight = brush.falloff.weight(p.distance(centre), brush.radius);
        if weight <= 0.0 {
            continue;
        }
        let mean = mean_of(&before, &neighbours[v]).unwrap_or(before[v]);
        let next = brush.apply(before[v], weight, mean, erased);
        if next != values[v] {
            values[v] = next;
            changed += 1;
        }
    }
    Ok(changed)
}

/// A dab at each of `centres` in turn, and at its mirror image through `mirror`'s x = 0 plane
/// when given. Returns how many values changed (counted once per dab).
pub fn stroke(
    values: &mut [f32],
    positions: &[Vec3],
    neighbours: &[Vec<u32>],
    centres: &[Vec3],
    brush: &Brush,
    erased: f32,
    mirror: Option<Mat4>,
) -> Result<usize, ClothError> {
    let mut changed = 0;
    for &c in centres {
        let images = std::iter::once(c).chain(mirror.map(|frame| mirror_x(c, frame)));
        for at in images {
            changed += dab(values, positions, neighbours, at, brush, erased)?;
        }
    }
    Ok(changed)
}

/// The nearest hit of the ray from `origin` along `direction` on the triangles `indices` of
/// `positions`, if any.
pub fn hit(
    positions: &[Vec3],
    indices: &[u32],
    origin: Vec3,
    direction: Vec3,
) -> Option<SurfaceHit> {
    let dir = direction.try_normalize()?;
    if !origin.is_finite() {
        return None;
    }
    let ray = Ray {
        origin,
        dir,
        t_min: 0.0,
        t_max: f32::INFINITY,
    };
    let (faces, _) = indices.as_chunks::<3>();
    let corner = |i: u32| positions.get(i as usize).copied();
    let nearest = faces
        .iter()
        .enumerate()
        .filter_map(|(k, &[a, b, c])| {
            let t = Triangle {
                v: [corner(a)?, corner(b)?, corner(c)?],
            };
            Some((t, t.intersect(&ray, k as u32)?))
        })
        .min_by(|(_, x), (_, y)| x.t.total_cmp(&y.t))?;
    let (t, h) = nearest;
    let normal = (t.v[1] - t.v[0]).cross(t.v[2] - t.v[0]).try_normalize()?;
    Some(SurfaceHit {
        point: origin + dir * h.t,
        normal: if normal.dot(dir) > 0.0 {
            -normal
        } else {
            normal
        },
        distance: h.t,
    })
}

/// The mean of `values` at `of`, if `of` isn't empty.
fn mean_of(values: &[f32], of: &[u32]) -> Option<f32> {
    let n = of.len();
    (n > 0).then(|| of.iter().map(|&v| values[v as usize]).sum::<f32>() / n as f32)
}

/// A dab's inputs, checked: matching lengths, a valid brush, a finite centre and erased value.
fn check(
    values: &[f32],
    positions: &[Vec3],
    neighbours: &[Vec<u32>],
    centre: Vec3,
    brush: &Brush,
    erased: f32,
) -> Result<(), ClothError> {
    brush.validate()?;
    if values.len() != positions.len() || neighbours.len() != positions.len() {
        return Err(invalid(format!(
            "{} values and {} neighbour lists for {} vertices",
            values.len(),
            neighbours.len(),
            positions.len()
        )));
    }
    if !(centre.is_finite() && erased.is_finite()) {
        return Err(invalid(format!(
            "the dab's centre {centre} and erased value {erased} must be finite"
        )));
    }
    if let Some(bad) = neighbours
        .iter()
        .flatten()
        .find(|&&v| v as usize >= positions.len())
    {
        return Err(invalid(format!(
            "neighbour {bad} is past {} vertices",
            positions.len()
        )));
    }
    Ok(())
}

fn invalid(message: String) -> ClothError {
    ClothError::Invalid(message)
}
