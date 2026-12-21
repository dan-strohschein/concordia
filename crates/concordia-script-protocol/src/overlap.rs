//! Overlap events (M21 21.38, ADR-0453): Unreal's "Generate Overlap Events" on a trigger shape
//! and its `OnComponentBeginOverlap`/`OnComponentEndOverlap`, Godot's `Area3D` and its
//! `body_entered`/`body_exited`/`area_entered`/`area_exited`. The physics step fills them; they
//! live here so gameplay modules read them as the engine's own types.

use concordia_core::id::EntityId;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// The most entities an overlap list holds; more are left out (the lowest ids are kept).
pub const MAX_OVERLAPS: usize = 256;

/// Makes a sensor collider report what enters and leaves it (Unreal's Generate Overlap Events on a
/// trigger, Godot's `Area3D`). The physics step keeps `overlapping` and raises [`OverlapBegan`]
/// and [`OverlapEnded`] on this entity when it changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Physics", default)]
#[serde(default, deny_unknown_fields)]
pub struct OverlapEvents {
    /// Reports what overlaps it (Godot `monitoring`; default true).
    pub monitoring: bool,
    /// Other monitoring sensors see it (Godot `monitorable`; default true). Solid bodies and
    /// characters are always seen; a sensor without this component never is.
    pub monitorable: bool,
    /// What overlaps it now, by entity id (written by the physics step; Unreal's
    /// `GetOverlappingActors`, Godot's `get_overlapping_bodies`/`_areas`).
    pub overlapping: Vec<EntityId>,
}

impl Default for OverlapEvents {
    fn default() -> Self {
        Self {
            monitoring: true,
            monitorable: true,
            overlapping: Vec::new(),
        }
    }
}

impl OverlapEvents {
    /// Whether `other` overlaps it now.
    pub fn overlaps(&self, other: EntityId) -> bool {
        self.overlapping.binary_search(&other).is_ok()
    }

    /// Replaces the list with `now` (sorted, unique, at most [`MAX_OVERLAPS`]); returns what
    /// left and what entered, each by id.
    pub fn update(&mut self, mut now: Vec<EntityId>) -> (Vec<EntityId>, Vec<EntityId>) {
        now.sort_unstable();
        now.dedup();
        now.truncate(MAX_OVERLAPS);
        let left = self
            .overlapping
            .iter()
            .filter(|e| now.binary_search(e).is_err())
            .copied()
            .collect();
        let entered = now
            .iter()
            .filter(|e| self.overlapping.binary_search(e).is_err())
            .copied()
            .collect();
        self.overlapping = now;
        (left, entered)
    }
}

/// Signal: `other` began overlapping this sensor (Unreal's `OnComponentBeginOverlap`; Godot's
/// `body_entered`, or `area_entered` when `other_sensor`). Delivered the tick after the step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[reflect(signal, category = "Physics")]
#[serde(deny_unknown_fields)]
pub struct OverlapBegan {
    /// The entity that entered.
    pub other: EntityId,
    /// It is a sensor (an area), not a body or character.
    pub other_sensor: bool,
    /// The part of `other`'s shape that overlaps first (0 unless it is a compound; M21 21.92):
    /// Unreal's `OtherBodyIndex`, Godot's `body_shape_index`.
    #[serde(default)]
    pub other_shape: u32,
    /// The part of this sensor's shape that overlaps first (0 unless it is a compound): Godot's
    /// `local_shape_index`.
    #[serde(default)]
    pub shape: u32,
}

/// Signal: `other` stopped overlapping this sensor, or is gone (Unreal's
/// `OnComponentEndOverlap`; Godot's `body_exited`, or `area_exited` when `other_sensor`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[reflect(signal, category = "Physics")]
#[serde(deny_unknown_fields)]
pub struct OverlapEnded {
    /// The entity that left.
    pub other: EntityId,
    /// It was a sensor (an area).
    pub other_sensor: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use concordia_core::id::{DeterministicIdGen, IdSource};

    #[test]
    fn update_reports_what_left_and_entered_in_id_order() {
        let mut source = DeterministicIdGen::new(3);
        let ids: Vec<EntityId> = (0..4).map(|_| source.next_id().unwrap()).collect();
        let mut events = OverlapEvents::default();
        let (left, entered) = events.update(vec![ids[2], ids[0], ids[2]]);
        assert!(left.is_empty());
        assert_eq!(entered, vec![ids[0], ids[2]]);
        let (left, entered) = events.update(vec![ids[3], ids[2]]);
        assert_eq!(left, vec![ids[0]]);
        assert_eq!(entered, vec![ids[3]]);
        assert!(events.overlaps(ids[2]) && !events.overlaps(ids[0]));
    }
}
