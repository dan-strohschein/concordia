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

/// A map's range: in words, and the test of a (finite) value.
type Range = (&'static str, fn(f32) -> bool);

const AT_LEAST_ZERO: Range = ("0 or more", |v| v >= 0.0);
const ANY: Range = ("finite", |_| true);
const UNIT: Range = ("from 0 to 1", |v| (0.0..=1.0).contains(&v));
const POSITIVE: Range = ("more than 0", |v| v > 0.0);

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
    /// Scales the stiffness of the links a vertex is in (0: loose, 1: the solver's own).
    pub stiffness: Map,
    /// Kilograms per vertex (more than 0).
    pub mass: Map,
    /// Velocity damping per second (0 or more).
    pub damping: Map,
}

impl Default for Maps {
    /// Every vertex skinned (max distance 0) until freed; light cloth, damped at 0.1 per second.
    fn default() -> Self {
        Self {
            max_distance: Map::Uniform(0.0),
            backstop_distance: Map::Uniform(0.0),
            backstop_radius: Map::Uniform(0.0),
            stiffness: Map::Uniform(1.0),
            mass: Map::Uniform(0.01),
            damping: Map::Uniform(0.1),
        }
    }
}

/// A garment's maps, one value per simulation vertex each.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct VertexMaps {
    /// Metres from the skinned place (0: skinned).
    pub max_distance: Vec<f32>,
    /// Metres the backstop sphere sits behind the skin.
    pub backstop_distance: Vec<f32>,
    /// The backstop sphere's radius (0: none).
    pub backstop_radius: Vec<f32>,
    /// Link stiffness, 0 to 1.
    pub stiffness: Vec<f32>,
    /// Kilograms.
    pub mass: Vec<f32>,
    /// Damping per second.
    pub damping: Vec<f32>,
}

impl Maps {
    /// Every map resolved for `vertices` and checked against its range; errors name the map.
    pub fn resolve(&self, vertices: usize) -> Result<VertexMaps, ClothError> {
        let all = |name: &str, m: &Map| {
            m.resolve(vertices)
                .map_err(|e| ClothError::Invalid(format!("{name}: {e}")))
        };
        let maps = VertexMaps {
            max_distance: all("max_distance", &self.max_distance)?,
            backstop_distance: all("backstop_distance", &self.backstop_distance)?,
            backstop_radius: all("backstop_radius", &self.backstop_radius)?,
            stiffness: all("stiffness", &self.stiffness)?,
            mass: all("mass", &self.mass)?,
            damping: all("damping", &self.damping)?,
        };
        maps.check(vertices)?;
        Ok(maps)
    }

    /// [`Maps::resolve`]'s checks alone.
    pub fn check(&self, vertices: usize) -> Result<(), ClothError> {
        self.resolve(vertices).map(|_| ())
    }
}

impl VertexMaps {
    /// Every map has `vertices` values, each finite and in its range; errors name the map.
    pub fn check(&self, vertices: usize) -> Result<(), ClothError> {
        let maps: [(&str, &[f32], Range); 6] = [
            ("max_distance", &self.max_distance, AT_LEAST_ZERO),
            ("backstop_distance", &self.backstop_distance, ANY),
            ("backstop_radius", &self.backstop_radius, AT_LEAST_ZERO),
            ("stiffness", &self.stiffness, UNIT),
            ("mass", &self.mass, POSITIVE),
            ("damping", &self.damping, AT_LEAST_ZERO),
        ];
        for (name, values, (range, ok)) in maps {
            if values.len() != vertices {
                return Err(ClothError::Invalid(format!(
                    "{name}: {} values for {vertices} vertices",
                    values.len()
                )));
            }
            if let Some(v) = values.iter().position(|&x| !(x.is_finite() && ok(x))) {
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
