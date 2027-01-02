//! The play processors in `FrameEnd`: `anim.pose` gives new players and skinned entities with
//! an `InitialPose` their starting pose (that pose, else the rest; M21 21.98) and graph players
//! their starting state, and `anim.sample` advances each player by its elapsed scaled
//! time: graph players evaluate their graph, clip players sample their clip, into the entity's
//! pose, and the clip events they cross are raised as `AnimEvent` signals (2.4.4). `anim.sample`
//! is LOD-aware (2.4b.1, ADR-0076): a far character poses only when due, stepping over everything
//! since it last did. Players on entities without `Skinned` pose an empty skeleton, so only their
//! clips' property tracks play (ADR-0443).

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroUsize;
use std::sync::Arc;

use concordia_assets::{AssetRef, Skinned};
use concordia_core::id::EntityId;
use concordia_core::rng::SimRng;
use concordia_terra::{Phase, Schedule, SystemCtx, View, Without, World, processor};

use crate::events::{AnimEvent, AnimFinished, crossed_events};
use crate::graph::GraphSeed;
use crate::graph_player::{AnimGraphPlayer, AnimGraphState};
use crate::initial::{InitialPose, start_pose};
use crate::library::{AnimLibrary, unskinned};
use crate::montage::AnimMontage;
use crate::player::{AnimPlayer, advance, reaches_end};
use crate::pose::Pose;

/// Entities per parallel piece (fixed, so results never depend on the thread count).
pub const CHUNK: NonZeroUsize = NonZeroUsize::new(64).unwrap();

/// `anim.pose`: gives players a rest pose.
pub const POSE: &str = "anim.pose";
/// `anim.sample`: advances players, evaluating graphs and sampling clips.
pub const SAMPLE: &str = "anim.sample";

/// Gives every player entity with a known skeleton, and every skinned entity with an
/// `InitialPose`, its starting `Pose` (the initial pose, else the rest; an empty one without
/// `Skinned`), and every graph player with a known graph its starting `AnimGraphState`, where
/// missing.
pub fn insert_rest_poses(library: &AnimLibrary, world: &mut World) {
    let mut poses = Vec::new();
    let mut states = Vec::new();
    let initial: BTreeMap<EntityId, InitialPose> = world
        .iter::<InitialPose>()
        .map(|(id, p)| (id, p.clone()))
        .collect();
    let start = |id: EntityId, skinned: &Skinned| {
        let skeleton = library.skeleton(&skinned.skin)?;
        Some((id, start_pose(skeleton, initial.get(&id))))
    };
    if let Ok(mut query) = world.query::<(&AnimPlayer, &Skinned)>() {
        query.for_each(world, |id, (_, skinned)| poses.extend(start(id, skinned)));
    }
    if let Ok(mut query) = world.query::<(&AnimMontage, &Skinned)>() {
        query.for_each(world, |id, (_, skinned)| poses.extend(start(id, skinned)));
    }
    if let Ok(mut query) = world.query::<(&InitialPose, &Skinned)>() {
        query.for_each(world, |id, (_, skinned)| poses.extend(start(id, skinned)));
    }
    if let Ok(mut query) = world.query::<(&AnimGraphPlayer, &Skinned)>() {
        query.for_each(world, |id, (player, skinned)| {
            poses.extend(start(id, skinned));
            if let Some(graph) = library.graph(&player.graph, &skinned.skin) {
                states.push((id, graph.initial_state()));
            }
        });
    }
    let none = unskinned();
    if let Ok(mut query) = world.query_filtered::<&AnimPlayer, Without<Skinned>>() {
        query.for_each(world, |id, _| poses.push((id, Pose::default())));
    }
    if let Ok(mut query) = world.query_filtered::<&AnimGraphPlayer, Without<Skinned>>() {
        query.for_each(world, |id, player| {
            poses.push((id, Pose::default()));
            if let Some(graph) = library.graph(&player.graph, &none) {
                states.push((id, graph.initial_state()));
            }
        });
    }
    for (id, pose) in poses {
        if world.get::<Pose>(id).is_none() {
            let inserted = world.insert(id, pose);
            debug_assert!(inserted.is_ok(), "the entity was just queried");
        }
    }
    for (id, state) in states {
        if world.get::<AnimGraphState>(id).is_none() {
            let inserted = world.insert(id, state);
            debug_assert!(inserted.is_ok(), "the entity was just queried");
        }
    }
}

/// Adds `anim.pose`, `anim.move_speed`, `anim.sample`, `anim.montage` and then `anim.attach` to `FrameEnd`.
pub fn add_processors(schedule: &mut Schedule, library: Arc<AnimLibrary>) {
    let rest = library.clone();
    schedule.add_processor(
        processor(POSE, Phase::FrameEnd)
            .reads::<AnimPlayer>()
            .reads::<AnimGraphPlayer>()
            .reads::<AnimGraphState>()
            .reads::<AnimMontage>()
            .reads::<Skinned>()
            .reads::<Pose>()
            .reads::<InitialPose>()
            .run(move |view: &mut View<'_>, _: &SystemCtx<'_>| give_rest_poses(&rest, view)),
    );
    crate::move_speed::add_move_speed(schedule);
    schedule.add_processor(
        processor(SAMPLE, Phase::FrameEnd)
            .writes::<AnimPlayer>()
            .writes::<AnimGraphPlayer>()
            .writes::<AnimGraphState>()
            .writes::<Pose>()
            .reads::<Skinned>()
            .reads_resource::<SimRng>()
            .lod()
            .after(POSE)
            .run({
                let library = library.clone();
                move |view: &mut View<'_>, ctx: &SystemCtx<'_>| sample_all(&library, view, ctx)
            }),
    );
    crate::montage::add_montages(schedule, library.clone());
    crate::attach::add_attach(schedule, library);
}

/// Queues a rest pose for each player that has a known skeleton and no pose yet, and a starting
/// state for each graph player that has a known graph and none.
fn give_rest_poses(library: &AnimLibrary, view: &mut View<'_>) {
    let posed = ids_with::<Pose>(view);
    let stated = ids_with::<AnimGraphState>(view);
    let mut poses: BTreeMap<EntityId, Pose> = BTreeMap::new();
    let mut states: Vec<(EntityId, AnimGraphState)> = Vec::new();
    let mut initial: BTreeMap<EntityId, InitialPose> = BTreeMap::new();
    if let Ok(query) = view.query::<&InitialPose>() {
        query.for_each(|id, p| {
            initial.insert(id, p.clone());
        });
    }
    let mut want_pose = |id: EntityId, skinned: &Skinned| {
        let skeleton = library.skeleton(&skinned.skin);
        if let (false, Some(skeleton)) = (posed.contains(&id), skeleton) {
            poses.insert(id, start_pose(skeleton, initial.get(&id)));
        }
    };
    if let Ok(query) = view.query::<(&InitialPose, &Skinned)>() {
        query.for_each(|id, (_, skinned)| want_pose(id, skinned));
    }
    if let Ok(query) = view.query::<(&AnimPlayer, &Skinned)>() {
        query.for_each(|id, (_, skinned)| want_pose(id, skinned));
    }
    if let Ok(query) = view.query::<(&AnimMontage, &Skinned)>() {
        query.for_each(|id, (_, skinned)| want_pose(id, skinned));
    }
    if let Ok(query) = view.query::<(&AnimGraphPlayer, &Skinned)>() {
        query.for_each(|id, (player, skinned)| {
            want_pose(id, skinned);
            let graph = library.graph(&player.graph, &skinned.skin);
            if let (false, Some(graph)) = (stated.contains(&id), graph) {
                states.push((id, graph.initial_state()));
            }
        });
    }
    let none = unskinned();
    if let Ok(query) = view.query_filtered::<&AnimPlayer, Without<Skinned>>() {
        query.for_each(|id, _| {
            if !posed.contains(&id) {
                poses.insert(id, Pose::default());
            }
        });
    }
    if let Ok(query) = view.query_filtered::<&AnimGraphPlayer, Without<Skinned>>() {
        query.for_each(|id, player| {
            if !posed.contains(&id) {
                poses.insert(id, Pose::default());
            }
            let graph = library.graph(&player.graph, &none);
            if let (false, Some(graph)) = (stated.contains(&id), graph) {
                states.push((id, graph.initial_state()));
            }
        });
    }
    if let Ok(commands) = view.commands() {
        for (id, pose) in poses {
            commands.insert(id, pose);
        }
        for (id, state) in states {
            commands.insert(id, state);
        }
    }
}

/// Entities in the view that have `T`, sorted.
pub(crate) fn ids_with<T: concordia_terra::Component>(view: &mut View<'_>) -> BTreeSet<EntityId> {
    let mut ids = BTreeSet::new();
    if let Ok(query) = view.query::<&T>() {
        query.for_each(|id, _| {
            ids.insert(id);
        });
    }
    ids
}

/// Advances every due posed player by its elapsed scaled time, in parallel: graph players
/// evaluate their graph, then clip players without a graph sample their clip.
fn sample_all(library: &AnimLibrary, view: &mut View<'_>, ctx: &SystemCtx<'_>) {
    // Graphs draw from the world's seed, never its stream, so order and threads don't matter.
    let sim = view
        .resource::<SimRng>()
        .map(SimRng::seed)
        .unwrap_or_default();
    if let Ok(query) = view.query::<(
        &mut AnimGraphPlayer,
        &mut AnimGraphState,
        &Skinned,
        &mut Pose,
    )>() {
        query.par_for_each_deferred_due(
            ctx.jobs,
            CHUNK,
            |commands, id, due, (player, state, skinned, pose)| {
                let seed = GraphSeed::new(sim, id);
                let events =
                    evaluate_one(library, due.dt, &seed, player, state, &skinned.skin, pose);
                events.into_iter().for_each(|e| commands.signal(id, e));
            },
        );
    }
    let none = unskinned();
    if let Ok(query) = view
        .query_filtered::<(&mut AnimGraphPlayer, &mut AnimGraphState, &mut Pose), Without<Skinned>>(
        )
    {
        query.par_for_each_deferred_due(
            ctx.jobs,
            CHUNK,
            |commands, id, due, (player, state, pose)| {
                let seed = GraphSeed::new(sim, id);
                let events = evaluate_one(library, due.dt, &seed, player, state, &none, pose);
                events.into_iter().for_each(|e| commands.signal(id, e));
            },
        );
    }
    let graphs = ids_with::<AnimGraphPlayer>(view);
    if let Ok(query) = view.query::<(&mut AnimPlayer, &Skinned, &mut Pose)>() {
        query.par_for_each_deferred_due(
            ctx.jobs,
            CHUNK,
            |commands, id, due, (player, skinned, pose)| {
                if !graphs.contains(&id) {
                    sample_one(library, due.dt, player, &skinned.skin, pose).raise(commands, id);
                }
            },
        );
    }
    if let Ok(query) = view.query_filtered::<(&mut AnimPlayer, &mut Pose), Without<Skinned>>() {
        query.par_for_each_deferred_due(ctx.jobs, CHUNK, |commands, id, due, (player, pose)| {
            if !graphs.contains(&id) {
                sample_one(library, due.dt, player, &none, pose).raise(commands, id);
            }
        });
    }
}

/// One graph player, returning the events it crossed: unknown skeletons or graphs hold the pose
/// (reported at play start).
fn evaluate_one(
    library: &AnimLibrary,
    dt: f32,
    seed: &GraphSeed,
    player: &mut AnimGraphPlayer,
    state: &mut AnimGraphState,
    skin: &AssetRef,
    pose: &mut Pose,
) -> Vec<AnimEvent> {
    let (Some(skeleton), Some(graph)) =
        (library.skeleton(skin), library.graph(&player.graph, skin))
    else {
        return Vec::new();
    };
    let evaluated = graph.evaluate(dt, seed, player, state, skeleton, pose);
    debug_assert!(evaluated.is_ok(), "graphs bound to this skeleton");
    evaluated.unwrap_or_default()
}

/// What one clip player's step raised: the clip events it crossed and, when its clip ended,
/// the end.
#[derive(Default)]
struct Stepped {
    events: Vec<AnimEvent>,
    finished: Option<AnimFinished>,
}

impl Stepped {
    /// Raises the step's signals on `id`.
    fn raise(self, commands: &mut concordia_terra::CommandBuffer, id: EntityId) {
        self.events.into_iter().for_each(|e| commands.signal(id, e));
        if let Some(f) = self.finished {
            commands.signal(id, f);
        }
    }
}

/// One player: unknown skeletons or clips hold the pose (the library reported them at play
/// start). A clip that doesn't loop and reaches its end raises `AnimFinished`, then the queue's
/// next clip (if bound) starts; with nothing queued the player is marked `ended`.
fn sample_one(
    library: &AnimLibrary,
    dt: f32,
    player: &mut AnimPlayer,
    skin: &AssetRef,
    pose: &mut Pose,
) -> Stepped {
    let (Some(skeleton), Some(clip)) = (library.skeleton(skin), library.clip(&player.clip, skin))
    else {
        return Stepped::default();
    };
    let delta = dt * player.speed;
    let ends = !player.looping && reaches_end(player.time, delta, clip.duration());
    let events = crossed_events(
        clip.events(),
        clip.duration(),
        player.looping,
        player.time,
        delta,
    )
    .into_iter()
    .filter_map(|c| clip.events().get(c.event))
    .map(|e| AnimEvent {
        name: e.name.clone(),
        clip: player.clip.clone(),
        node: None,
        time: e.time,
        weight: 1.0,
    })
    .collect();
    player.time = advance(player.time, delta, clip.duration(), player.looping);
    let finished = ends.then(|| AnimFinished {
        clip: player.clip.clone(),
    });
    let next = match ends {
        true => next_queued(library, player, skin),
        false => None,
    };
    let clip = match next {
        Some(next) => next,
        None => {
            player.ended |= ends;
            clip
        }
    };
    skeleton.reset(pose);
    let sampled = clip.sample(player.time, pose);
    debug_assert!(sampled.is_ok(), "the rest pose fits its skeleton");
    Stepped { events, finished }
}

/// Starts the first queued clip bound to `skin` (unbound ones are dropped), from its start (its
/// end when playing backward).
fn next_queued<'l>(
    library: &'l AnimLibrary,
    player: &mut AnimPlayer,
    skin: &AssetRef,
) -> Option<&'l crate::clip::BoundClip> {
    while !player.queue.is_empty() {
        let queued = player.queue.remove(0);
        if let Some(clip) = library.clip(&queued.clip, skin) {
            player.clip = queued.clip;
            player.looping = queued.looping;
            player.ended = false;
            player.time = match player.speed < 0.0 {
                true => clip.duration(),
                false => 0.0,
            };
            return Some(clip);
        }
    }
    None
}
