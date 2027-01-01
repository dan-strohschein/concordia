//! The play processors (12.6b, R1–R2): `rig.solve` writes the hashed `Pose` of Simulation rigs in
//! `FrameEnd` between `anim.sample` and `anim.attach`; `rig.present` writes the `PresentedPose`
//! of Presentation rigs in `Presentation`. Both run in fixed `CHUNK`-entity pieces, so results
//! never depend on the thread count.

use std::collections::BTreeSet;
use std::sync::Arc;

use concordia_anim::{
    ATTACH, AnimGraphPlayer, AnimPlayer, CHUNK, POSE as ANIM_POSE, Pose, PresentedPose, SAMPLE,
};
use concordia_assets::Skinned;
use concordia_core::id::EntityId;
use concordia_scene::builtin::Transform;
use concordia_terra::{Phase, Schedule, SystemCtx, View, Without, World, processor, system};

use crate::engine::instance::RigInstance;
use crate::engine::library::RigLibrary;
use crate::engine::play::PlayRigs;

/// `rig.pose`: gives Simulation rigs a rest `Pose` where they have none.
pub const POSE: &str = "rig.pose";
/// `rig.solve`: solves Simulation rigs into `Pose` (`FrameEnd`).
pub const SOLVE: &str = "rig.solve";
/// `rig.present.prepare`: gives Presentation rigs a `PresentedPose` to write.
pub const PREPARE: &str = "rig.present.prepare";
/// `rig.present`: solves Presentation rigs into `PresentedPose` (`Presentation`).
pub const PRESENT: &str = "rig.present";

/// Prepares a play world for `library`'s rigs: `PresentedPose` is presentation-only (so the
/// schedule check refuses simulation readers) and Simulation rigs get rest poses.
pub fn prepare_world(library: &RigLibrary, world: &mut World) {
    concordia_anim::register_presentation(world);
    insert_rest_poses(library, world);
}

/// Gives every Simulation rig entity whose rig is loaded its skeleton's rest `Pose`, where
/// missing (at play start, so the first tick solves).
pub fn insert_rest_poses(library: &RigLibrary, world: &mut World) {
    let mut poses = Vec::new();
    for id in world.entity_ids_sorted() {
        if world.get::<Pose>(id).is_some() {
            continue;
        }
        if let Some(pose) = rest_pose_for(library, world.get(id), world.get(id), true) {
            poses.push((id, pose));
        }
    }
    for (id, pose) in poses {
        let inserted = world.insert(id, pose);
        debug_assert!(inserted.is_ok(), "the entity was just listed");
    }
}

/// The rest pose of `instance`'s skeleton, when its rig is loaded (and, if `simulation`, it runs
/// in Simulation mode).
fn rest_pose_for(
    library: &RigLibrary,
    instance: Option<&RigInstance>,
    skinned: Option<&Skinned>,
    simulation: bool,
) -> Option<Pose> {
    let (instance, skinned) = (instance?, skinned?);
    if simulation && !instance.is_simulation() {
        return None;
    }
    library
        .get(&instance.rig, &skinned.skin)
        .map(|b| b.skeleton().rest_pose())
}

/// Adds `rig.pose` and `rig.solve` to `FrameEnd`, and `rig.present.prepare` and `rig.present`
/// to `Presentation`, over a fixed `library`. Needs the animation processors (`anim.sample`,
/// `anim.attach`).
pub fn add_processors(schedule: &mut Schedule, library: Arc<RigLibrary>) {
    add_reloadable_processors(schedule, Arc::new(PlayRigs::new(library, 0)));
}

/// [`add_processors`] over `rigs`, whose current library each processor reads every tick (so
/// reloaded rigs take over at the next tick).
pub fn add_reloadable_processors(schedule: &mut Schedule, rigs: Arc<PlayRigs>) {
    let rest = rigs.clone();
    schedule.add_processor(
        processor(POSE, Phase::FrameEnd)
            .reads::<RigInstance>()
            .reads::<Skinned>()
            .reads::<Pose>()
            .after(ANIM_POSE)
            .run(move |view: &mut View<'_>, _: &SystemCtx<'_>| {
                give_rest_poses(&rest.current(), view);
            }),
    );
    let solve = rigs.clone();
    schedule.add_processor(
        processor(SOLVE, Phase::FrameEnd)
            .reads::<RigInstance>()
            .reads::<Skinned>()
            .reads::<Transform>()
            .reads::<AnimPlayer>()
            .reads::<AnimGraphPlayer>()
            .writes::<Pose>()
            .lod()
            .after(SAMPLE)
            .after(POSE)
            .before(ATTACH)
            .run(move |view: &mut View<'_>, ctx: &SystemCtx<'_>| {
                solve_all(&solve.current(), view, ctx);
            }),
    );
    let prepare = rigs.clone();
    schedule.add_in(
        Phase::Presentation,
        system(PREPARE, move |world: &mut World, _: &SystemCtx<'_>| {
            prepare_presented(&prepare.current(), world);
        })
        .before_if_present(PRESENT),
    );
    schedule.add_processor(
        processor(PRESENT, Phase::Presentation)
            .reads::<RigInstance>()
            .reads::<Skinned>()
            .reads::<Transform>()
            .reads::<Pose>()
            .writes_presentation::<PresentedPose>()
            .run(move |view: &mut View<'_>, ctx: &SystemCtx<'_>| {
                present_all(&rigs.current(), view, ctx);
            }),
    );
}

/// Queues a rest pose for each loaded Simulation rig that has none.
fn give_rest_poses(library: &RigLibrary, view: &mut View<'_>) {
    let mut poses = Vec::new();
    if let Ok(query) = view.query_filtered::<(&RigInstance, &Skinned), Without<Pose>>() {
        query.for_each(|id, (instance, skinned)| {
            if let Some(pose) = rest_pose_for(library, Some(instance), Some(skinned), true) {
                poses.push((id, pose));
            }
        });
    }
    if let Ok(commands) = view.commands() {
        for (id, pose) in poses {
            commands.insert(id, pose);
        }
    }
}

/// Entities in the view that have `T`, sorted.
fn ids_with<T: concordia_terra::Component>(view: &mut View<'_>) -> BTreeSet<EntityId> {
    let mut ids = BTreeSet::new();
    if let Ok(query) = view.query::<&T>() {
        query.for_each(|id, _| {
            ids.insert(id);
        });
    }
    ids
}

/// Solves every due Simulation rig into its `Pose`, in parallel. Characters no player animates
/// start from their rest pose each tick, so rigs never compound on their own output.
fn solve_all(library: &RigLibrary, view: &mut View<'_>, ctx: &SystemCtx<'_>) {
    let mut animated = ids_with::<AnimPlayer>(view);
    animated.extend(ids_with::<AnimGraphPlayer>(view));
    if let Ok(query) = view.query::<(&RigInstance, &Skinned, &Transform, &mut Pose)>() {
        query.par_for_each_due(
            ctx.jobs,
            CHUNK,
            |id, _, (instance, skinned, world, pose)| {
                if !instance.is_simulation() {
                    return;
                }
                let Some(bound) = library.get(&instance.rig, &skinned.skin) else {
                    return;
                };
                if !animated.contains(&id) {
                    bound.skeleton().reset(pose);
                }
                if let Ok(solved) = bound.solve(pose, world, instance, library.world()) {
                    *pose = solved;
                }
            },
        );
    }
}

/// Gives each loaded Presentation rig a `PresentedPose` and takes it from Simulation rigs.
fn prepare_presented(library: &RigLibrary, world: &mut World) {
    let mut add = Vec::new();
    let mut remove = Vec::new();
    for id in world.sorted_with::<RigInstance>() {
        let Some(instance) = world.get::<RigInstance>(id) else {
            continue;
        };
        let has = world.get::<PresentedPose>(id).is_some();
        if instance.is_simulation() {
            if has {
                remove.push(id);
            }
        } else if !has
            && let Some(pose) = rest_pose_for(library, Some(instance), world.get(id), false)
        {
            add.push((id, PresentedPose::from(pose)));
        }
    }
    for (id, pose) in add {
        let inserted = world.insert(id, pose);
        debug_assert!(inserted.is_ok(), "the entity was just listed");
    }
    for id in remove {
        let _ = world.remove::<PresentedPose>(id);
    }
}

/// Solves every Presentation rig into its `PresentedPose`, in parallel: over the entity's
/// `Pose` when it has one, else over the rest pose.
fn present_all(library: &RigLibrary, view: &mut View<'_>, ctx: &SystemCtx<'_>) {
    let present = |instance: &RigInstance,
                   skinned: &Skinned,
                   world: &Transform,
                   input: Option<&Pose>,
                   out: &mut PresentedPose| {
        if instance.is_simulation() {
            return;
        }
        let Some(bound) = library.get(&instance.rig, &skinned.skin) else {
            return;
        };
        let rest;
        let input = match input {
            Some(p) => p,
            None => {
                rest = bound.skeleton().rest_pose();
                &rest
            }
        };
        if let Ok(solved) = bound.solve(input, world, instance, library.world()) {
            out.bones = solved.bones;
        }
    };
    if let Ok(query) = view.query::<(
        &RigInstance,
        &Skinned,
        &Transform,
        &Pose,
        &mut PresentedPose,
    )>() {
        query.par_for_each(ctx.jobs, CHUNK, |_, (i, s, w, p, out)| {
            present(i, s, w, Some(p), out);
        });
    }
    if let Ok(query) = view
        .query_filtered::<(&RigInstance, &Skinned, &Transform, &mut PresentedPose), Without<Pose>>()
    {
        query.par_for_each(ctx.jobs, CHUNK, |_, (i, s, w, out)| {
            present(i, s, w, None, out);
        });
    }
}
