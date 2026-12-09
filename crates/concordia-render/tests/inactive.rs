//! The inactive state in extraction (M21 21.6, ADR-0442): hidden and inactive entities, and
//! their subtrees, draw nothing; a hidden camera still views; incremental extraction agrees.

use std::time::Instant;

use concordia_assets::{AssetRef, MeshRenderer};
use concordia_core::id::{DeterministicIdGen, EntityId};
use concordia_core::math::Vec3;
use concordia_render::{Camera, PointLight, RenderScene, RenderWorld, SceneCache};
use concordia_scene::builtin::{Hidden, Inactive, Parent, Transform};
use concordia_terra::World;

fn cube() -> MeshRenderer {
    MeshRenderer {
        mesh: "builtin:mesh/cube".parse::<AssetRef>().unwrap(),
        material: "builtin:material/default".parse().unwrap(),
        cast_shadows: true,
        ..Default::default()
    }
}

fn mesh(world: &mut World, ids: &mut DeterministicIdGen, parent: Option<EntityId>) -> EntityId {
    let id = world.spawn(ids).unwrap();
    world.insert(id, Transform::default()).unwrap();
    world.insert(id, cube()).unwrap();
    if let Some(p) = parent {
        world.insert(id, Parent(p)).unwrap();
    }
    id
}

fn drawn(rw: &RenderWorld) -> Vec<EntityId> {
    rw.draws.iter().map(|d| d.entity).collect()
}

#[test]
fn hidden_subtrees_draw_nothing_and_come_back_exactly() {
    let (mut world, mut ids) = (World::new(), DeterministicIdGen::new(1));
    let root = mesh(&mut world, &mut ids, None);
    let child = mesh(&mut world, &mut ids, Some(root));
    let other = mesh(&mut world, &mut ids, None);
    world.insert(child, PointLight::default()).unwrap();
    let before = RenderWorld::extract(&world);
    assert_eq!(before.draws.len(), 3);
    world.insert(root, Hidden {}).unwrap();
    let hidden = RenderWorld::extract(&world);
    assert_eq!(drawn(&hidden), [other]);
    assert!(hidden.punctual.is_empty(), "a hidden light doesn't shine");
    world.remove::<Hidden>(root).unwrap();
    assert_eq!(
        RenderWorld::extract(&world),
        before,
        "toggling off restores exactly"
    );
    world.insert(child, Inactive {}).unwrap();
    let inactive = RenderWorld::extract(&world);
    let mut want = vec![root, other];
    want.sort();
    assert_eq!(drawn(&inactive), want);
}

#[test]
fn a_hidden_camera_still_views_but_an_inactive_one_does_not() {
    let (mut world, mut ids) = (World::new(), DeterministicIdGen::new(1));
    let cam = world.spawn(&mut ids).unwrap();
    world.insert(cam, Transform::default()).unwrap();
    world.insert(cam, Camera::reference()).unwrap();
    world.insert(cam, Hidden {}).unwrap();
    assert_eq!(
        RenderWorld::extract(&world).camera(None).unwrap().entity,
        cam
    );
    world.insert(cam, Inactive {}).unwrap();
    assert!(RenderWorld::extract(&world).cameras.is_empty());
}

#[test]
fn incremental_extraction_follows_toggles() {
    let (mut world, mut ids) = (World::new(), DeterministicIdGen::new(3));
    let root = mesh(&mut world, &mut ids, None);
    let child = mesh(&mut world, &mut ids, Some(root));
    let grandchild = mesh(&mut world, &mut ids, Some(child));
    mesh(&mut world, &mut ids, None);
    let (mut cache, mut scene) = (SceneCache::default(), RenderScene::default());
    scene.apply(cache.update(&world));
    let steps: [&dyn Fn(&mut World); 5] = [
        &|w| {
            w.insert(root, Hidden {}).unwrap();
        },
        &|w| {
            w.insert(child, Inactive {}).unwrap();
        },
        &|w| {
            w.remove::<Hidden>(root).unwrap();
        },
        &|w| {
            w.remove::<Inactive>(child).unwrap();
        },
        &|w| {
            w.insert(grandchild, Hidden {}).unwrap();
        },
    ];
    for step in steps {
        step(&mut world);
        scene.apply(cache.update(&world));
        assert_eq!(*scene.world(), RenderWorld::extract(&world));
    }
}

/// Extracting 100k entities: marking one hidden adds one hierarchy pass, a small share.
#[test]
fn extraction_over_100k_entities_stays_cheap() {
    let (mut world, mut ids) = (World::new(), DeterministicIdGen::new(9));
    let mut last = None;
    for i in 0..100_000 {
        let id = world.spawn(&mut ids).unwrap();
        let t = Transform {
            translation: Vec3::new(i as f32, 0.0, 0.0),
            ..Transform::default()
        };
        world.insert(id, t).unwrap();
        world.insert(id, cube()).unwrap();
        if i % 100 != 0 {
            continue;
        }
        if let Some(p) = last {
            world.insert(id, Parent(p)).unwrap();
        }
        last = Some(id);
    }
    let time = |world: &World| {
        let start = Instant::now();
        let n = RenderWorld::extract(world).draws.len();
        (start.elapsed(), n)
    };
    let (base, all) = time(&world);
    let (base, _) = (base.min(time(&world).0), all);
    let first = world.entity_ids_sorted()[0];
    world.insert(first, Hidden {}).unwrap();
    let (marked, n) = time(&world);
    let marked = marked.min(time(&world).0);
    assert!(n < all);
    eprintln!("extract 100k: {base:?} unmarked, {marked:?} with a hidden entity");
    assert!(
        marked.as_secs_f64() <= base.as_secs_f64() * 1.25 + 0.05,
        "{marked:?} vs {base:?}"
    );
}
