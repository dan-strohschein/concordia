//! Priority with accumulated starvation, spent against the byte budget (M22 22.1d).
//!
//! An entity's priority for one connection is a base weight (owned and nearby entities score
//! higher) plus its starvation (ticks since it was last sent) times a per-tick weight, so an
//! entity that keeps missing the budget climbs until it is sent.

use crate::{NetId, ReplicationError};

/// The weights behind each entity's priority.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PriorityWeights {
    /// Added when the connection owns the entity.
    pub owned: f32,
    /// The closeness weight at distance zero; it halves at `falloff_distance`.
    pub near: f32,
    /// The distance at which the closeness weight halves; above zero.
    pub falloff_distance: f32,
    /// Added per tick the entity waited.
    pub starvation_per_tick: f32,
}

impl Default for PriorityWeights {
    fn default() -> Self {
        Self {
            owned: 20.0,
            near: 10.0,
            falloff_distance: 10.0,
            starvation_per_tick: 1.0,
        }
    }
}

impl PriorityWeights {
    /// Errors unless every weight is finite and non-negative and the falloff is above zero.
    pub fn validate(&self) -> Result<(), ReplicationError> {
        let weights = [
            ("owned", self.owned),
            ("near", self.near),
            ("starvation_per_tick", self.starvation_per_tick),
        ];
        for (name, w) in weights {
            if !w.is_finite() || w < 0.0 {
                return Err(ReplicationError::Invalid(format!(
                    "priority weight {name} = {w} is not a finite number of at least zero"
                )));
            }
        }
        if !self.falloff_distance.is_finite() || self.falloff_distance <= 0.0 {
            return Err(ReplicationError::Invalid(format!(
                "priority falloff distance {} is not a finite number above zero",
                self.falloff_distance
            )));
        }
        Ok(())
    }

    /// The base weight: the owned bonus plus closeness (zero for a non-finite distance).
    pub fn base_weight(&self, owned: bool, distance: f32) -> f32 {
        let owned = if owned { self.owned } else { 0.0 };
        owned + self.closeness(distance)
    }

    /// The full priority: base weight plus starvation.
    pub fn priority(&self, owned: bool, distance: f32, starvation: u32) -> f32 {
        self.base_weight(owned, distance) + self.starvation_weight(starvation)
    }

    /// The weight starvation alone adds.
    pub fn starvation_weight(&self, starvation: u32) -> f32 {
        starvation as f32 * self.starvation_per_tick
    }

    fn closeness(&self, distance: f32) -> f32 {
        if !distance.is_finite() || distance < 0.0 {
            return 0.0;
        }
        self.near / (1.0 + distance / self.falloff_distance)
    }
}

/// One entity waiting to be written, with its priority this tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Candidate {
    /// The entity.
    pub id: NetId,
    /// Its priority; higher goes first.
    pub priority: f32,
}

/// Sorts highest priority first, ties (and NaN) broken by ascending `NetId`, deterministically.
pub fn order_by_priority(candidates: &mut [Candidate]) {
    candidates.sort_by(|a, b| {
        sanitize(b.priority)
            .total_cmp(&sanitize(a.priority))
            .then(a.id.cmp(&b.id))
    });
}

/// Euclidean distance between two points.
pub fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    crate::relevance::distance_squared(a, b).sqrt()
}

fn sanitize(p: f32) -> f32 {
    if p.is_nan() { f32::NEG_INFINITY } else { p }
}
