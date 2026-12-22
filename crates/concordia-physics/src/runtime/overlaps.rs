//! Overlap events (M21 21.38, ADR-0453): after each step, every monitoring sensor with
//! `OverlapEvents` collides its own shape with the world, and what entered or left since the last
//! step is raised as `OverlapBegan`/`OverlapEnded`: sensors in id order, each sensor's ends before
//! its begins, both by the other entity's id. A begin carries the lowest pair of touching shape
//! parts (M21 21.92).

use std::collections::BTreeMap;

use concordia_core::id::EntityId;
use concordia_script_protocol::overlap::{OverlapBegan, OverlapEnded, OverlapEvents};
use concordia_terra::World;

use super::PhysicsRuntime;
use crate::jolt::QueryFilter as RawFilter;

/// What a sensor overlaps: each entity with its (sensor part, other's part).
type Overlaps = BTreeMap<EntityId, (u32, u32)>;

impl PhysicsRuntime {
    /// Updates every `OverlapEvents` list and raises the changes as signals.
    pub(super) fn raise_overlaps(&self, world: &mut World) {
        let mut sensors: Vec<(EntityId, bool)> = world
            .iter::<OverlapEvents>()
            .map(|(e, o)| (e, o.monitoring))
            .collect();
        sensors.sort_unstable();
        let changes: Vec<(EntityId, Overlaps)> = sensors
            .iter()
            .map(|&(sensor, monitoring)| match monitoring {
                true => (sensor, self.overlapping(world, sensor)),
                false => (sensor, Overlaps::new()),
            })
            .collect();
        for (sensor, now) in changes {
            self.apply_change(world, sensor, now);
        }
    }

    /// What `sensor`'s shape overlaps now: solid bodies, characters and monitorable sensors on
    /// the layers its layer collides with (nothing when it has no sensor body).
    fn overlapping(&self, world: &World, sensor: EntityId) -> Overlaps {
        let Some(tracked) = self.bodies.get(&sensor) else {
            return Overlaps::new();
        };
        if !tracked.source.collider.is_sensor {
            return Overlaps::new();
        }
        let mask = tracked
            .source
            .collider
            .layer
            .index()
            .and_then(|i| self.collide.get(usize::from(i)).copied())
            .unwrap_or(0);
        let ignore = [tracked.user];
        let filter = RawFilter {
            mask,
            groups: u32::MAX,
            solids: true,
            sensors: true,
            characters: true,
            ignore: &ignore,
        };
        let mut found = Overlaps::new();
        for hit in self.jolt.collide_body(tracked.id, &filter) {
            let Some(e) = self.users.get(&hit.user).copied() else {
                continue;
            };
            if e != sensor && self.seen_by_sensors(world, e) {
                let parts = (hit.part, hit.other_part);
                let at = found.entry(e).or_insert(parts);
                *at = (*at).min(parts);
            }
        }
        found
    }

    /// Solid bodies and characters always; a sensor only when it is monitorable.
    fn seen_by_sensors(&self, world: &World, entity: EntityId) -> bool {
        !self.is_sensor(entity)
            || world
                .get::<OverlapEvents>(entity)
                .is_some_and(|o| o.monitorable)
    }

    /// Whether `entity`'s body is a sensor.
    fn is_sensor(&self, entity: EntityId) -> bool {
        self.bodies
            .get(&entity)
            .is_some_and(|t| t.source.collider.is_sensor)
    }

    /// Stores `now` as `sensor`'s list and raises what left, then what entered.
    fn apply_change(&self, world: &mut World, sensor: EntityId, parts: Overlaps) {
        let now: Vec<EntityId> = parts.keys().copied().collect();
        let unchanged = world
            .get::<OverlapEvents>(sensor)
            .is_none_or(|e| e.overlapping == now);
        let Some(events) = world
            .get_mut::<OverlapEvents>(sensor)
            .filter(|_| !unchanged)
        else {
            return;
        };
        let (left, entered) = events.update(now);
        for other in left {
            let other_sensor = self.is_sensor(other);
            world.signal(
                sensor,
                OverlapEnded {
                    other,
                    other_sensor,
                },
            );
        }
        for other in entered {
            let other_sensor = self.is_sensor(other);
            let (shape, other_shape) = parts.get(&other).copied().unwrap_or_default();
            world.signal(
                sensor,
                OverlapBegan {
                    other,
                    other_sensor,
                    other_shape,
                    shape,
                },
            );
        }
    }
}
