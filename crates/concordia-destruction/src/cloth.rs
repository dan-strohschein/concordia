//! 8.4's fields acting on cloth (M8 8.9): force and impulse fields as a cloth
//! [`ForceSource`]. The adapter lives here, so cloth never depends on destruction.

use concordia_cloth::{ForceSource, Push};
use concordia_core::math::Vec3;
use concordia_scene::builtin::Transform;
use concordia_terra::World;

use crate::{Field, FieldAge, FieldEffect};

/// The force and impulse fields acting on cloth this tick.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ClothPushes {
    /// Each field, where it is, and whether this is its first tick (impulses act only then).
    fields: Vec<(Field, Transform, bool)>,
}

impl ClothPushes {
    /// Pushes from `fields`: each with its place and whether this is its first tick.
    pub fn new(fields: Vec<(Field, Transform, bool)>) -> Self {
        Self { fields }
    }

    /// The fields in `world`, in entity order; a field with no `FieldAge` yet is on its first
    /// tick (read this before the destruction system ages them).
    pub fn of(world: &World) -> Self {
        let fields = world
            .sorted_with::<Field>()
            .into_iter()
            .filter_map(|id| {
                let field = world.get::<Field>(id)?;
                if !matches!(field.effect, FieldEffect::Force | FieldEffect::Impulse) {
                    return None;
                }
                let first = world.get::<FieldAge>(id).is_none();
                Some((field.clone(), *world.get::<Transform>(id)?, first))
            })
            .collect();
        Self { fields }
    }
}

impl ForceSource for ClothPushes {
    /// Force fields push with `magnitude` newtons per vertex, impulse fields kick with
    /// `magnitude` N·s per vertex on their first tick, both scaled by the field's weight.
    fn push_at(&self, p: Vec3) -> Push {
        let mut push = Push::default();
        for (field, at, first) in &self.fields {
            let w = field.weight(at, p);
            if w <= 0.0 {
                continue;
            }
            let along = field.away(at, p) * (field.magnitude * w);
            match field.effect {
                FieldEffect::Force => push.force += along,
                FieldEffect::Impulse if *first => push.impulse += along,
                _ => {}
            }
        }
        push
    }
}
