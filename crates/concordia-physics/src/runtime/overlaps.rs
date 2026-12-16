//! Overlap events (M21 21.38, ADR-0453): after each step, every monitoring sensor with
//! `OverlapEvents` collides its own shape with the world, and what entered or left since the last
//! step is raised as `OverlapBegan`/`OverlapEnded`: sensors in id order, each sensor's ends before
//! its begins, both by the other entity's id.

use concordia_core::id::EntityId;
use concordia_script_protocol::overlap::{OverlapBegan, OverlapEnded, OverlapEvents};
use concordia_terra::World;

use super::PhysicsRuntime;
use crate::jolt::QueryFilter as RawFilter;

impl PhysicsRuntime {
    /// Updates every `OverlapEvents` list and raises the changes as signals.
    pub(super) fn raise_overlaps(&self, world: &mut World) {
        let mut sensors: Vec<(EntityId, bool)> = world
            .iter::<OverlapEvents>()
            .map(|(e, o)| (e, o.monitoring))
            .collect();
        sensors.sort_unstable();
        let changes: Vec<(EntityId, Vec<EntityId>)> = sensors
            .iter()
            .map(|&(sensor, monitoring)| match monitoring {
                true => (sensor, self.overlapping(world, sensor)),
                false => (sensor, Vec::new()),
            })
            .collect();
        for (sensor, now) in changes {
            self.apply_change(world, sensor, now);
        }
    }

    /// What `sensor`'s shape overlaps now: solid bodies, characters and monitorable sensors on
    /// the layers its layer collides with (nothing when it has no sensor body).
    fn overlapping(&self, world: &World, sensor: EntityId) -> Vec<EntityId> {
        let Some(tracked) = self.bodies.get(&sensor) else {
            return Vec::new();
        };
        if !tracked.source.collider.is_sensor {
            return Vec::new();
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
            solids: true,
            sensors: true,
            characters: true,
            ignore: &ignore,
        };
        let mut found: Vec<EntityId> = self
            .jolt
            .collide_body(tracked.id, &filter)
            .into_iter()
            .filter_map(|user| self.users.get(&user).copied())
            .filter(|e| *e != sensor && self.seen_by_sensors(world, *e))
            .collect();
        found.sort_unstable();
        found.dedup();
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
    fn apply_change(&self, world: &mut World, sensor: EntityId, now: Vec<EntityId>) {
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
            world.signal(
                sensor,
                OverlapBegan {
                    other,
                    other_sensor,
                },
            );
        }
    }
}
