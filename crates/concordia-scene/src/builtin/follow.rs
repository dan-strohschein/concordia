//! Following another entity's place (M22 22.3b): cameras above all. The simulated `Transform`
//! follows the target's simulated place; what is drawn follows where the target is drawn.

use concordia_core::id::EntityId;
use concordia_core::math::Vec3;
use concordia_reflect::Reflect;
use concordia_terra::{SystemCtx, World};
use serde::{Deserialize, Serialize};

use super::presented::offset_transform;
use super::{Parent, Transform, world_matrix_with, world_transform};

/// The follow system's name.
pub const FOLLOW: &str = "scene.follow";

/// Keeps this entity at `offset` from another's world position, at the end of every tick (a
/// follow camera). It is drawn there too while a corrected prediction fades, so the view stays
/// smooth. Its rotation is its own. Only for entities without a `Parent`.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Core", default)]
#[serde(default, deny_unknown_fields)]
pub struct Follow {
    /// Who it follows (none, or one that is gone: it stays where it is).
    pub target: Option<EntityId>,
    /// From the target's position, in world axes (meters).
    pub offset: Vec3,
}

/// Moves every follower to its target.
pub fn follow_targets(world: &mut World, _: &SystemCtx<'_>) {
    let places: Vec<(EntityId, Vec3)> = world
        .iter::<Follow>()
        .filter(|(id, _)| world.get::<Parent>(*id).is_none())
        .filter_map(|(id, follow)| {
            let target = follow.target.filter(|t| *t != id)?;
            let at = world_transform(world, target)?.w_axis.truncate();
            Some((id, at + follow.offset))
        })
        .collect();
    for (id, at) in places {
        if world
            .get::<Transform>(id)
            .is_some_and(|t| t.translation != at)
            && let Some(transform) = world.get_mut::<Transform>(id)
        {
            transform.translation = at;
        }
    }
}

/// How far from its simulated place `id` is drawn because its target is (zero: it follows nothing,
/// or nothing fades). A target that follows someone else isn't looked through.
pub(super) fn drawn_shift(world: &World, id: EntityId) -> Vec3 {
    let shift = || {
        let target = world.get::<Follow>(id)?.target.filter(|t| *t != id)?;
        if world.get::<Parent>(id).is_some() {
            return None;
        }
        let parent = |e: EntityId| world.get::<Parent>(e).map(|p| p.0);
        let drawn = world_matrix_with(target, &|e| offset_transform(world, e), &parent)?;
        Some((drawn.w_axis - world_transform(world, target)?.w_axis).truncate())
    };
    shift().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use concordia_core::id::DeterministicIdGen;

    use super::super::{PresentedOffset, drawn_transform, set_parent};
    use super::*;

    fn at(world: &mut World, ids: &mut DeterministicIdGen, place: Vec3) -> EntityId {
        let id = world.spawn(ids).unwrap();
        let transform = Transform {
            translation: place,
            ..Transform::default()
        };
        world.insert(id, transform).unwrap();
        id
    }

    fn follow(world: &mut World, id: EntityId, target: Option<EntityId>) {
        let offset = Vec3::Y;
        world.insert(id, Follow { target, offset }).unwrap();
    }

    fn step(world: &mut World) {
        let mut schedule = concordia_terra::Schedule::new();
        schedule.add_in(
            concordia_terra::Phase::FrameEnd,
            concordia_terra::system(FOLLOW, follow_targets),
        );
        let rate = concordia_core::time::TickRate::HZ_60;
        let mut sim = concordia_terra::SimLoop::new(rate, schedule, world).unwrap();
        let jobs = concordia_core::jobs::JobSystem::new(std::num::NonZeroUsize::MIN).unwrap();
        sim.step(world, &jobs, 1);
    }

    fn place(world: &World, id: EntityId) -> Vec3 {
        world.get::<Transform>(id).unwrap().translation
    }

    #[test]
    fn a_follower_goes_to_its_targets_world_place() {
        let (mut world, mut ids) = (World::new(), DeterministicIdGen::new(1));
        let (w, i) = (&mut world, &mut ids);
        let base = at(w, i, Vec3::new(5.0, 0.0, 0.0));
        let target = at(w, i, Vec3::Z);
        set_parent(w, target, base).unwrap();
        let camera = at(w, i, Vec3::ZERO);
        follow(w, camera, Some(target));
        step(w);
        assert_eq!(place(w, camera), Vec3::new(5.0, 1.0, 1.0));
        // Drawn with the target's fade, and its parent's; simulated where it was.
        for id in [base, target] {
            let fade = PresentedOffset {
                translation: Vec3::X,
                ..PresentedOffset::default()
            };
            w.insert(id, fade).unwrap();
        }
        let drawn = drawn_transform(w, camera).unwrap().translation;
        assert_eq!(drawn, Vec3::new(7.0, 1.0, 1.0));
        assert_eq!(place(w, camera), Vec3::new(5.0, 1.0, 1.0));
    }

    #[test]
    fn a_follower_of_nothing_stays() {
        let (mut world, mut ids) = (World::new(), DeterministicIdGen::new(1));
        let (w, i) = (&mut world, &mut ids);
        let gone = at(w, i, Vec3::ZERO);
        w.despawn(gone).unwrap();
        let alone = at(w, i, Vec3::X);
        for target in [None, Some(alone), Some(gone)] {
            follow(w, alone, target);
            step(w);
            assert_eq!(place(w, alone), Vec3::X);
            assert_eq!(drawn_transform(w, alone).unwrap().translation, Vec3::X);
        }
        // Two that follow each other end too.
        let other = at(w, i, Vec3::ZERO);
        follow(w, alone, Some(other));
        follow(w, other, Some(alone));
        step(w);
        assert!(drawn_transform(w, alone).is_some());
    }
}
