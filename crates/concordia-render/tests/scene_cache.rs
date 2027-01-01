//! Incremental extraction (M1 phase 1.9e): the scene cache sends only what changed, and what it
//! assembles always equals a full `RenderWorld::extract`.

use concordia_assets::{AssetRef, MeshRenderer};
use concordia_core::id::{DeterministicIdGen, EntityId};
use concordia_core::math::{Quat, Vec3};
use concordia_render::{
    Camera, LodBias, PointLight, RenderScene, RenderWorld, SceneCache, SceneDelta,
};
use concordia_scene::builtin::{Follow, Hidden, Parent, PresentedOffset, Transform};
use concordia_terra::World;
use proptest::prelude::*;

fn cube() -> MeshRenderer {
    MeshRenderer {
        mesh: "builtin:mesh/cube".parse::<AssetRef>().unwrap(),
        material: "builtin:material/default".parse().unwrap(),
        cast_shadows: true,
        ..Default::default()
    }
}

fn spawn(world: &mut World, ids: &mut DeterministicIdGen, x: f32) -> EntityId {
    let id = world.spawn(ids).unwrap();
    let transform = Transform {
        translation: Vec3::new(x, 0.0, 0.0),
        ..Transform::default()
    };
    world.insert(id, transform).unwrap();
    world.insert(id, cube()).unwrap();
    id
}

#[test]
fn an_unchanged_world_sends_an_empty_delta() {
    let (mut world, mut ids) = (World::new(), DeterministicIdGen::new(1));
    for i in 0..5 {
        spawn(&mut world, &mut ids, i as f32);
    }
    let mut cache = SceneCache::default();
    assert!(matches!(cache.update(&world), SceneDelta::Full(_)));
    match cache.update(&world) {
        changes @ SceneDelta::Changes { .. } => assert_eq!(changes, SceneDelta::none()),
        SceneDelta::Full(_) => panic!("a known world is updated incrementally"),
    }
}

#[test]
fn moving_a_parent_resends_it_and_its_descendants_only() {
    let (mut world, mut ids) = (World::new(), DeterministicIdGen::new(1));
    let root = spawn(&mut world, &mut ids, 0.0);
    let child = spawn(&mut world, &mut ids, 1.0);
    let other = spawn(&mut world, &mut ids, 5.0);
    world.insert(child, Parent(root)).unwrap();
    let mut cache = SceneCache::default();
    cache.update(&world);
    world.get_mut::<Transform>(root).unwrap().translation.x = 10.0;
    let SceneDelta::Changes { upserts, .. } = cache.update(&world) else {
        panic!("incremental")
    };
    let mut sent: Vec<_> = upserts.iter().map(|(id, _)| *id).collect();
    sent.sort();
    let mut expected = vec![root, child];
    expected.sort();
    assert_eq!(sent, expected, "{other} did not change");
}

#[derive(Debug, Clone)]
enum Op {
    Spawn(f32),
    Move(usize, f32),
    Despawn(usize),
    Reparent(usize, usize),
    Unparent(usize),
    Light(usize),
    Camera(usize),
    /// Every entity at once, as a crowd's processor writes.
    MoveAll(f32),
    Hide(usize),
    Show(usize),
    Offset(usize, f32),
    Follow(usize, usize),
    Bias(usize),
    BiasAll(f32),
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        (-5.0f32..5.0).prop_map(Op::Spawn),
        (0usize..16, -5.0f32..5.0).prop_map(|(i, x)| Op::Move(i, x)),
        (0usize..16).prop_map(Op::Despawn),
        (0usize..16, 0usize..16).prop_map(|(a, b)| Op::Reparent(a, b)),
        (0usize..16).prop_map(Op::Unparent),
        (0usize..16).prop_map(Op::Light),
        (0usize..16).prop_map(Op::Camera),
        (-5.0f32..5.0).prop_map(Op::MoveAll),
        (-5.0f32..5.0).prop_map(Op::MoveAll),
        (0usize..16).prop_map(Op::Hide),
        (0usize..16).prop_map(Op::Show),
        (0usize..16, -5.0f32..5.0).prop_map(|(i, x)| Op::Offset(i, x)),
        (0usize..16, 0usize..16).prop_map(|(a, b)| Op::Follow(a, b)),
        (0usize..16).prop_map(Op::Bias),
        (0.5f32..2.0).prop_map(Op::BiasAll),
    ]
}

fn apply(world: &mut World, ids: &mut DeterministicIdGen, live: &mut Vec<EntityId>, op: &Op) {
    let pick = |i: usize| (!live.is_empty()).then(|| live[i % live.len()]);
    match *op {
        Op::Spawn(x) => live.push(spawn(world, ids, x)),
        Op::Move(i, x) => {
            if let Some(id) = pick(i) {
                world.get_mut::<Transform>(id).unwrap().translation.y = x;
            }
        }
        Op::Despawn(i) => {
            if let Some(id) = pick(i) {
                world.despawn(id).unwrap();
                live.retain(|e| *e != id);
            }
        }
        Op::Reparent(a, b) => {
            // Only parent to an older entity (earlier in `live`), so there are no cycles; cycles are
            // reported errors whose resolution depends on traversal order.
            if !live.is_empty() {
                let (x, y) = (a % live.len(), b % live.len());
                if x != y {
                    world
                        .insert(live[x.max(y)], Parent(live[x.min(y)]))
                        .unwrap();
                }
            }
        }
        Op::Unparent(i) => {
            if let Some(id) = pick(i) {
                world.remove::<Parent>(id).unwrap();
            }
        }
        Op::Light(i) => {
            if let Some(id) = pick(i) {
                world.insert(id, PointLight::default()).unwrap();
            }
        }
        Op::Camera(i) => {
            if let Some(id) = pick(i) {
                world.insert(id, Camera::reference()).unwrap();
            }
        }
        Op::MoveAll(x) => {
            let mut all = world.query::<&mut Transform>().unwrap();
            all.for_each(world, |_, t| {
                t.translation.x += x;
                t.rotation = Quat::from_rotation_y(x);
            });
        }
        Op::Hide(i) => {
            if let Some(id) = pick(i) {
                world.insert(id, Hidden {}).unwrap();
            }
        }
        Op::Show(i) => {
            if let Some(id) = pick(i) {
                world.remove::<Hidden>(id).unwrap();
            }
        }
        Op::Offset(i, y) => {
            if let Some(id) = pick(i) {
                let offset = PresentedOffset {
                    translation: Vec3::new(0.0, y, 0.0),
                    ..PresentedOffset::default()
                };
                world.insert(id, offset).unwrap();
            }
        }
        Op::Follow(a, b) => {
            if let (Some(id), Some(target)) = (pick(a), pick(b)) {
                let follow = Follow {
                    target: (id != target).then_some(target),
                    offset: Vec3::ZERO,
                };
                world.insert(id, follow).unwrap();
            }
        }
        Op::Bias(i) => {
            if let Some(id) = pick(i) {
                world.insert(id, LodBias { bias: 1.5 }).unwrap();
            }
        }
        Op::BiasAll(bias) => {
            let mut all = world.query::<&mut LodBias>().unwrap();
            all.for_each(world, |_, b| b.bias = bias);
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]
    #[test]
    fn incremental_updates_match_a_full_extract(batches in prop::collection::vec(prop::collection::vec(op(), 0..6), 1..12)) {
        let (mut world, mut ids) = (World::new(), DeterministicIdGen::new(3));
        let mut live = Vec::new();
        let (mut cache, mut mirror) = (SceneCache::default(), RenderScene::default());
        for batch in &batches {
            for op in batch {
                apply(&mut world, &mut ids, &mut live, op);
            }
            mirror.apply(cache.update(&world));
            prop_assert_eq!(mirror.world(), &RenderWorld::extract(&world));
        }
    }

    /// The same, drawing each tick between the two before it is over (M7 7.7).
    #[test]
    fn moving_crowd_extraction_matches_full_extraction(batches in prop::collection::vec((prop::collection::vec(op(), 0..4), 0.0f32..1.0), 1..12)) {
        let (mut world, mut ids) = (World::new(), DeterministicIdGen::new(3));
        let mut live = Vec::new();
        let (mut cache, mut mirror) = (SceneCache::default(), RenderScene::default());
        for (batch, alpha) in &batches {
            for op in batch {
                apply(&mut world, &mut ids, &mut live, op);
            }
            mirror.apply_tick(cache.update(&world));
            mirror.world_at(*alpha);
            prop_assert_eq!(mirror.world(), &RenderWorld::extract(&world));
        }
    }
}

#[test]
fn play_scenes_blend_between_the_last_two_ticks() {
    let (mut world, mut ids) = (World::new(), DeterministicIdGen::new(1));
    let moving = spawn(&mut world, &mut ids, 0.0);
    let still = spawn(&mut world, &mut ids, 5.0);
    let (mut cache, mut mirror) = (SceneCache::default(), RenderScene::default());
    mirror.apply_tick(cache.update(&world));
    world.get_mut::<Transform>(moving).unwrap().translation.x = 2.0;
    mirror.apply_tick(cache.update(&world));
    let x_of = |w: &RenderWorld, id| {
        w.draws
            .iter()
            .find(|d| d.entity == id)
            .unwrap()
            .world
            .transform_point3(Vec3::ZERO)
            .x
    };
    let half = mirror.world_at(0.5).clone();
    assert!(
        (x_of(&half, moving) - 1.0).abs() < 1e-5,
        "halfway between ticks"
    );
    assert!(
        (x_of(&half, still) - 5.0).abs() < 1e-5,
        "unmoved entities stay put"
    );
    assert!((x_of(mirror.world_at(0.0), moving)).abs() < 1e-5);
    assert!((x_of(mirror.world_at(1.0), moving) - 2.0).abs() < 1e-5);
    assert_eq!(
        mirror.world_at(1.0).clone(),
        *mirror.world(),
        "alpha 1 is the latest tick"
    );
}

/// An environment has no position: an entity with only `Environment` still lights the scene, in
/// full extraction and through the scene cache alike.
#[test]
fn an_environment_needs_no_transform() {
    let (mut world, mut ids) = (World::new(), DeterministicIdGen::new(3));
    spawn(&mut world, &mut ids, 0.0);
    let sky = world.spawn(&mut ids).unwrap();
    let environment = concordia_render::Environment {
        map: "asset:01900000-0000-7000-8000-000000000001"
            .parse()
            .unwrap(),
        intensity: 2.0,
        skybox: true,
        material: None,
        background: None,
        ambient: Default::default(),
    };
    world.insert(sky, environment.clone()).unwrap();
    assert_eq!(
        RenderWorld::extract(&world).environment,
        Some(environment.clone())
    );
    let mut cache = SceneCache::default();
    let mut scene = RenderScene::default();
    scene.apply(cache.update(&world));
    assert_eq!(scene.world().environment, Some(environment));
}

/// M11 11.5: an effect's `VfxEffect` and `VfxRuntime` reach the renderer as one
/// `EffectInstance`, resent each tick its runtime changes; the edit world has none.
#[test]
fn effect_instances_reach_the_renderer_through_the_scene_cache() {
    use concordia_sparx::engine::{EffectCull, VfxEffect, VfxSettings, play_setup};
    let (mut world, mut ids) = (World::new(), DeterministicIdGen::new(1));
    let id = world.spawn(&mut ids).unwrap();
    world.insert(id, Transform::default()).unwrap();
    world
        .insert(
            id,
            VfxEffect {
                effect: "builtin:vfx/embers".parse().unwrap(),
                playing: true,
                params: Default::default(),
                seed: None,
                cull: EffectCull::Simulate,
                finish: Default::default(),
                prewarm: true,
            },
        )
        .unwrap();
    assert!(
        RenderWorld::extract(&world).effects.is_empty(),
        "the edit world never simulates particles"
    );
    let setup = play_setup(&VfxSettings::default(), 7, &mut world);
    let mut sim = concordia_terra::SimLoop::new(
        concordia_core::time::TickRate::HZ_60,
        setup.schedule,
        &mut world,
    )
    .unwrap();
    let jobs = concordia_core::jobs::JobSystem::new(std::num::NonZeroUsize::MIN).unwrap();
    let (mut cache, mut scene) = (SceneCache::default(), RenderScene::default());
    sim.step(&mut world, &jobs, 1);
    scene.apply_tick(cache.update(&world));
    sim.step(&mut world, &jobs, 1);
    let SceneDelta::Changes { upserts, .. } = cache.update(&world) else {
        panic!("incremental")
    };
    assert_eq!(upserts.len(), 1, "the runtime changed");
    scene.apply_tick(SceneDelta::Changes {
        upserts,
        moved: vec![],
        removed: vec![],
    });
    let effects = &scene.world().effects;
    assert_eq!(effects.len(), 1);
    assert_eq!(effects[0].entity, id);
    assert!((effects[0].runtime.local_time - 2.0 / 60.0).abs() < 1e-6);
    // The clock's time travels beside the delta, as the render thread's updates carry it.
    let extracted = RenderWorld::extract(&world);
    assert!(extracted.time > 0.0, "the play world's clock ran");
    scene.set_time(extracted.time);
    assert_eq!(*scene.world(), extracted);
}

#[test]
fn a_presented_offset_moves_what_is_drawn_and_its_children() {
    use concordia_scene::builtin::{PresentedOffset, world_transform};
    let (mut world, mut ids) = (World::new(), DeterministicIdGen::new(1));
    let root = spawn(&mut world, &mut ids, 1.0);
    let child = spawn(&mut world, &mut ids, 2.0);
    world.insert(child, Parent(root)).unwrap();
    let mut cache = SceneCache::default();
    let mut scene = RenderScene::default();
    scene.apply(cache.update(&world));
    let offset = PresentedOffset {
        translation: Vec3::new(0.0, 4.0, 0.0),
        ..PresentedOffset::default()
    };
    let drawn_at = |rw: &RenderWorld, id: EntityId| {
        let draw = rw.draws.iter().find(|d| d.entity == id).unwrap();
        draw.world.w_axis.truncate()
    };
    world.insert(root, offset).unwrap();
    let full = RenderWorld::extract(&world);
    assert_eq!(drawn_at(&full, root), Vec3::new(1.0, 4.0, 0.0));
    assert_eq!(drawn_at(&full, child), Vec3::new(3.0, 4.0, 0.0));
    scene.apply(cache.update(&world));
    assert_eq!(scene.world().draws, full.draws, "sent as a change too");
    let simulated = world_transform(&world, child).unwrap().w_axis.truncate();
    assert_eq!(simulated, Vec3::new(3.0, 0.0, 0.0), "the simulation stays");
    world.remove::<PresentedOffset>(root).unwrap();
    scene.apply(cache.update(&world));
    assert_eq!(drawn_at(scene.world(), child), Vec3::new(3.0, 0.0, 0.0));
}

/// A crowd that only moved sends its places, and nothing at all once it stands still (M7 7.7).
#[test]
fn unchanged_entities_are_not_reextracted() {
    let (mut world, mut ids) = (World::new(), DeterministicIdGen::new(1));
    let mover = spawn(&mut world, &mut ids, 0.0);
    spawn(&mut world, &mut ids, 1.0);
    let unseen = world.spawn(&mut ids).unwrap();
    world.insert(unseen, Transform::default()).unwrap();
    let (mut cache, mut scene) = (SceneCache::default(), RenderScene::default());
    scene.apply_tick(cache.update(&world));
    let mut all = world.query::<&mut Transform>().unwrap();
    all.for_each(&mut world, |_, t| t.translation.x += 1.0);
    let delta = cache.update(&world);
    let SceneDelta::Changes {
        upserts,
        moved,
        removed,
    } = &delta
    else {
        panic!("incremental")
    };
    assert!(upserts.is_empty() && removed.is_empty(), "{delta:?}");
    assert_eq!(moved.len(), 2, "what draws nothing sends nothing");
    assert_eq!((moved[0].0, moved[0].1.translation.x), (mover, 1.0));
    scene.apply_tick(delta);
    let shared = |w: &RenderWorld| std::sync::Arc::ptr_eq(&w.draws[0].kind, &w.draws[1].kind);
    assert!(shared(scene.world()), "one kind for a crowd's members");
    assert_eq!(cache.update(&world), SceneDelta::none());
    // Standing still, it is drawn where it ended whatever was shown last.
    scene.world_at(0.25);
    scene.apply_tick(SceneDelta::none());
    assert_eq!(*scene.world_at(0.25), RenderWorld::extract(&world));
}

/// Simulation LOD's per-tick bookkeeping sends nothing; a new level, which the `lod` view mode
/// draws, sends its entity (M7 7.0d).
#[test]
fn only_a_new_simulation_lod_level_is_sent() {
    use concordia_core::jobs::JobSystem;
    use concordia_core::time::TickRate;
    use concordia_terra::{LodProfile, LodViewer, Phase, Schedule, SimLod, SimLoop, lod_system};
    let (mut world, mut ids) = (World::new(), DeterministicIdGen::new(1));
    let viewer = world.spawn(&mut ids).unwrap();
    world.insert(viewer, Transform::default()).unwrap();
    world.insert(viewer, LodViewer).unwrap();
    let near = spawn(&mut world, &mut ids, 1.0);
    world.insert(near, LodProfile::default()).unwrap();
    let mut schedule = Schedule::new();
    let position = |w: &World, id| w.get::<Transform>(id).map(|t| t.translation.to_array());
    schedule.add_in(Phase::PrePhysics, lod_system(position));
    let mut sim = SimLoop::new(TickRate::HZ_60, schedule, &mut world).unwrap();
    let jobs = JobSystem::new(std::num::NonZeroUsize::new(2).unwrap()).unwrap();
    sim.step(&mut world, &jobs, 2);
    let mut cache = SceneCache::default();
    cache.update(&world);
    sim.step(&mut world, &jobs, 1);
    assert_eq!(cache.update(&world), SceneDelta::none());
    let mut viewers = world.query::<(&LodViewer, &mut Transform)>().unwrap();
    viewers.for_each(&mut world, |_, (_, t)| t.translation.x = 5000.0);
    sim.step(&mut world, &jobs, 1);
    let level = world.get::<SimLod>(near).unwrap().level;
    assert!(level > 0);
    let SceneDelta::Changes { upserts, .. } = cache.update(&world) else {
        panic!("incremental")
    };
    let sent = upserts.iter().find(|(id, _)| *id == near);
    let draw = sent.and_then(|(_, items)| items.draw.as_ref());
    assert_eq!(draw.and_then(|d| d.sim_lod), Some(level));
}
