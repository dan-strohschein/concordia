//! Hides corrections: what a correction moves is drawn where it was, and the difference fades out.
//! The simulation holds the corrected value at once; only `PresentedOffset`, which the renderer
//! adds, remembers the old one.

use std::collections::BTreeMap;

use concordia_core::id::EntityId;
use concordia_scene::builtin::{PresentedOffset, Transform, drawn_transform};
use concordia_terra::World;

/// A smaller jump isn't worth hiding (metres, and radians).
const SMALLEST: f32 = 1e-5;

/// Corrections still fading, with the seconds each has left.
#[derive(Debug, Clone, Default)]
pub(super) struct Fades(BTreeMap<EntityId, f32>);

/// Where entities were drawn before a correction.
pub(super) struct Drawn(Vec<(EntityId, Transform)>);

impl Drawn {
    /// Notes where `entities` are drawn now.
    pub(super) fn of(world: &World, entities: impl Iterator<Item = EntityId>) -> Self {
        Self(
            entities
                .filter_map(|e| Some((e, drawn_transform(world, e)?)))
                .collect(),
        )
    }
}

impl Fades {
    /// Fades every offset by `dt` seconds, linearly to nothing.
    pub(super) fn advance(&mut self, world: &mut World, dt: f32) {
        self.0.retain(|&entity, left| {
            let now = *left - dt;
            let offset = world.get::<PresentedOffset>(entity).copied();
            match offset {
                Some(offset) if now > 0.0 => {
                    let _ = world.insert(entity, offset.faded(now / *left));
                    *left = now;
                    true
                }
                _ => {
                    remove(world, entity);
                    false
                }
            }
        });
    }

    /// Draws what moved since `before` where it was, to fade over `seconds` (0: shows it at once).
    /// What moved further than `snap` metres is shown at once.
    pub(super) fn start(&mut self, world: &mut World, before: Drawn, seconds: f32, snap: f32) {
        for (entity, was) in before.0 {
            let Some(now) = world.get::<Transform>(entity).copied() else {
                continue;
            };
            let offset = PresentedOffset::between(&was, &now);
            let distance = offset.translation.length();
            let moved =
                distance > SMALLEST || offset.rotation.angle_between(Default::default()) > SMALLEST;
            if moved && distance <= snap && seconds > 0.0 && world.insert(entity, offset).is_ok() {
                self.0.insert(entity, seconds);
            } else {
                self.stop(world, entity);
            }
        }
    }

    /// Draws `entity` where it is.
    pub(super) fn stop(&mut self, world: &mut World, entity: EntityId) {
        if self.0.remove(&entity).is_some() {
            remove(world, entity);
        }
    }
}

fn remove(world: &mut World, entity: EntityId) {
    let _ = world.remove::<PresentedOffset>(entity);
}
