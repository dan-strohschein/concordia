//! Incremental extraction (M1 phase 1.9e): the scene cache sends only what changed, and what it
//! assembles always equals a full `RenderWorld::extract`.

use concordia_assets::{AssetRef, MeshRenderer};
use concordia_core::id::{DeterministicIdGen, EntityId};
use concordia_core::math::Vec3;
use concordia_render::{Camera, PointLight, RenderScene, RenderWorld, SceneCache, SceneDelta};
use concordia_scene::builtin::{Parent, Transform};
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
        SceneDelta::Changes { upserts, removed } => {
            assert!(upserts.is_empty() && removed.is_empty())
        }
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
    let half = mirror.world_at(0.5);
    assert!(
        (x_of(&half, moving) - 1.0).abs() < 1e-5,
        "halfway between ticks"
    );
    assert!(
        (x_of(&half, still) - 5.0).abs() < 1e-5,
        "unmoved entities stay put"
    );
    assert!((x_of(&mirror.world_at(0.0), moving)).abs() < 1e-5);
    assert!((x_of(&mirror.world_at(1.0), moving) - 2.0).abs() < 1e-5);
    assert_eq!(
        mirror.world_at(1.0),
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
