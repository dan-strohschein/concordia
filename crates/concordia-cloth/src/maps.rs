//! Per-vertex maps: how far each simulation vertex may leave its skinned place, its backstop,
//! stiffness, mass and damping.

use concordia_core::math::Vec3;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::ClothError;

/// One value per simulation vertex, or the same for all.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum Map {
    /// Every vertex.
    Uniform(f32),
    /// Vertex by vertex.
    PerVertex(Vec<f32>),
}

impl Map {
    /// One value per vertex of `vertices` (a per-vertex map must have exactly that many).
    pub fn resolve(&self, vertices: usize) -> Result<Vec<f32>, ClothError> {
        match self {
            Self::Uniform(v) => Ok(vec![*v; vertices]),
            Self::PerVertex(values) if values.len() == vertices => Ok(values.clone()),
            Self::PerVertex(values) => Err(ClothError::Invalid(format!(
                "{} values for {vertices} vertices",
                values.len()
            ))),
        }
    }
}

/// A map's name, the map, its range in words, and the test of a value.
type Rule<'a> = (&'static str, &'a Map, &'static str, fn(f32) -> bool);

/// A garment's maps.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct Maps {
    /// Metres a vertex may move from its skinned place (0: skinned exactly).
    pub max_distance: Map,
    /// How far behind the skinned surface the backstop sphere sits (metres, along the normal).
    pub backstop_distance: Map,
    /// The backstop sphere's radius (metres, 0: none).
    pub backstop_radius: Map,
    /// Scales the constraints' stiffness (0 or more).
    pub stiffness: Map,
    /// Kilograms per vertex (more than 0).
    pub mass: Map,
    /// Velocity damping per second (0 to 1).
    pub damping: Map,
}

impl Maps {
    /// Each map resolved for `vertices`, checked against its range; errors name the map.
    pub fn check(&self, vertices: usize) -> Result<(), ClothError> {
        let finite = |v: f32| v.is_finite();
        let rules: [Rule<'_>; 6] = [
            ("max_distance", &self.max_distance, "0 or more", |v| {
                v >= 0.0
            }),
            (
                "backstop_distance",
                &self.backstop_distance,
                "finite",
                |_| true,
            ),
            ("backstop_radius", &self.backstop_radius, "0 or more", |v| {
                v >= 0.0
            }),
            ("stiffness", &self.stiffness, "0 or more", |v| v >= 0.0),
            ("mass", &self.mass, "more than 0", |v| v > 0.0),
            ("damping", &self.damping, "from 0 to 1", |v| {
                (0.0..=1.0).contains(&v)
            }),
        ];
        for (name, map, range, ok) in rules {
            let values = map
                .resolve(vertices)
                .map_err(|e| ClothError::Invalid(format!("{name}: {e}")))?;
            if let Some(v) = values.iter().position(|&x| !(finite(x) && ok(x))) {
                return Err(ClothError::Invalid(format!(
                    "{name}: vertex {v} is {}, but must be {range}",
                    values[v]
                )));
            }
        }
        Ok(())
    }
}

/// Pulls each vertex back within its max distance of its skinned place (0: onto it exactly).
pub fn project_max_distance(
    positions: &mut [Vec3],
    skinned: &[Vec3],
    max_distance: &[f32],
) -> Result<(), ClothError> {
    if skinned.len() != positions.len() || max_distance.len() != positions.len() {
        return Err(ClothError::Invalid(format!(
            "{} positions, {} skinned and {} max distances",
            positions.len(),
            skinned.len(),
            max_distance.len()
        )));
    }
    for ((p, &s), &md) in positions.iter_mut().zip(skinned).zip(max_distance) {
        let away = *p - s;
        let gap = away.length();
        if md <= 0.0 {
            *p = s;
        } else if gap > md && md.is_finite() {
            *p = s + away * (md / gap);
        }
    }
    Ok(())
}
