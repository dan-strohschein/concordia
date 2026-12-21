//! Sleep events (M21 21.91, ADR-0526): after each step, every dynamic body whose sleeping state
//! the simulation changed gets `SleepChanged` (Unreal's `OnComponentSleep`/`OnComponentWake`,
//! Godot's `sleeping_state_changed`), in entity order. A body's first step only records it.

use std::collections::BTreeMap;

use concordia_script_protocol::body::SleepChanged;
use concordia_terra::World;

use super::PhysicsRuntime;
use crate::components::BodyKind;

impl PhysicsRuntime {
    /// Records each dynamic body's sleeping state and raises the changes as signals.
    pub(super) fn raise_sleep(&mut self, world: &mut World) {
        let mut now = BTreeMap::new();
        for (entity, tracked) in &self.bodies {
            if tracked.source.body.kind != BodyKind::Dynamic {
                continue;
            }
            let Some(state) = self.jolt.state(tracked.id) else {
                continue;
            };
            let sleeping = !state.active;
            if self.asleep.get(entity).is_some_and(|was| *was != sleeping) {
                world.signal(*entity, SleepChanged { sleeping });
            }
            now.insert(*entity, sleeping);
        }
        self.asleep = now;
    }
}
