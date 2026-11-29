//! The push an anchor absorbed (M8 8.11c2): an anchored breakable is one static body until it
//! splits, so a blow's momentum goes into the anchor. The parts the blow frees get it back,
//! along the impact's normal, nearer parts faster, never more in all than the blow delivered.
//! A moving breakable's parts keep inheriting the whole's motion, with no push on top.
//!
//! The slab is 2 × 1 × 1 m in four 0.5 m slices along x (500 kg each), at [`START`], in no
//! gravity. Cell 0 is anchored.

mod common;

use common::*;
use concordia_core::id::EntityId;
use concordia_core::math::Vec3;
use concordia_physics::{BodyKind, Collider, ColliderShape, Impulse, RigidBody};
use concordia_scene::builtin::{Transform, Velocity};
use concordia_terra::World;

/// The ball: its mass (kg), radius (m) and speed (m/s, along −z).
const BALL: (f32, f32, f32) = (20.0, 0.25, 20.0);

fn ball_id() -> EntityId {
    "0193a1c2-7e40-7000-8000-0000000000b1".parse().unwrap()
}

/// A ball in front of the slab's slice 1 (x = 0.75 in mesh space, half way up), flying at it.
fn ball(world: &mut World) {
    let id = ball_id();
    world.spawn_with_id(id).unwrap();
    let at = START + Vec3::new(0.75, 0.5, 1.6);
    let t = Transform {
        translation: at,
        ..Transform::default()
    };
    world.insert(id, t).unwrap();
    let body = RigidBody {
        mass: Some(BALL.0),
        restitution: 0.5,
        linear_damping: 0.0,
        ..RigidBody::dynamic()
    };
    world.insert(id, body).unwrap();
    let shape = ColliderShape::Sphere { radius: BALL.1 };
    world.insert(id, Collider::new(shape)).unwrap();
    let velocity = Velocity {
        linear: Vec3::new(0.0, 0.0, -BALL.2),
        angular: Vec3::ZERO,
    };
    world.insert(id, velocity).unwrap();
}

/// The anchored slab with the ball flying at it; every bond is within reach of the impact.
fn shot() -> Run {
    Run {
        anchors: vec![0],
        radius: 3.0,
        setup: Some(ball),
        ..Run::default()
    }
}

/// Each part's pieces, kind, mass and velocity.
fn parts(world: &mut World) -> Vec<(Vec<u32>, BodyKind, f32, Velocity, Vec3)> {
    fragments(world)
        .into_iter()
        .map(|(pieces, id)| {
            let body = world.get::<RigidBody>(id).unwrap();
            let v = world.get::<Velocity>(id).copied().unwrap_or_default();
            let at = world.get::<Transform>(id).unwrap().translation;
            (pieces, body.kind, body.mass.unwrap(), v, at)
        })
        .collect()
}

/// The first tick the slab is in more than one part.
fn split_tick(r: &Run) -> u32 {
    (1..40)
        .find(|&t| fragments(&mut run(r, t)).len() > 1)
        .expect("the ball breaks the slab")
}

#[test]
fn a_ball_on_an_anchored_slab_throws_the_freed_parts_along_the_impact() {
    let r = shot();
    let split = split_tick(&r);
    // The pushes act on the next physics step; read the parts a few ticks on.
    let mut world = run(&r, split + 3);
    let parts = parts(&mut world);
    let pieces: Vec<&Vec<u32>> = parts.iter().map(|p| &p.0).collect();
    assert_eq!(
        pieces,
        [&vec![0], &vec![1], &vec![2], &vec![3]],
        "every bond broke"
    );
    let (anchored, loose) = parts.split_first().unwrap();
    assert_eq!(anchored.1, BodyKind::Static, "slice 0 is anchored");
    assert_eq!(anchored.4, START, "and never moved");
    let mut momentum = Vec3::ZERO;
    let mut speeds = Vec::new();
    for (pieces, kind, mass, v, _) in loose {
        assert_eq!(*kind, BodyKind::Dynamic, "{pieces:?}");
        let speed = v.linear.length();
        assert!(speed > 0.05, "{pieces:?} was thrown: {v:?}");
        assert!(
            v.linear.normalize().dot(Vec3::NEG_Z) > 0.99,
            "{pieces:?} flies along the impact (−z): {v:?}"
        );
        momentum += v.linear * *mass;
        speeds.push(speed);
    }
    assert!(
        speeds.windows(2).all(|w| w[0] > w[1]),
        "nearer parts faster (slices 1, 2, 3): {speeds:?}"
    );
    // The blow's strength is the ball's closing speed times the reduced mass, which against a
    // static body is the ball's mass: at most its momentum. The parts it frees get all of it.
    let delivered = BALL.0 * BALL.2;
    assert!(
        momentum.length() <= delivered,
        "the parts carry {momentum} kg·m/s, the ball brought {delivered}"
    );
    assert!(
        momentum.length() > 0.9 * delivered,
        "the anchor kept little: the parts carry {momentum} kg·m/s of {delivered}"
    );
    println!("speeds {speeds:?}; momentum {momentum} of at most {delivered}");
}

#[test]
fn parts_beyond_the_impact_radius_get_no_push() {
    // Within 0.65 m of the impact are slice 1's centre (0.5 m) and the bonds either side of it
    // (0.56 m); slices 0, 2 and 3 are 0.71 m or more away.
    let blow = Blow {
        tick: 5,
        local: Vec3::new(0.75, 0.5, 1.0),
        strength: 1000.0,
        normal: Vec3::NEG_Z,
    };
    let r = Run {
        anchors: vec![0],
        radius: 0.65,
        blows: vec![blow],
        ..Run::default()
    };
    let mut world = run(&r, 10);
    let parts = parts(&mut world);
    let pieces: Vec<&Vec<u32>> = parts.iter().map(|p| &p.0).collect();
    assert_eq!(
        pieces,
        [&vec![0], &vec![1], &vec![2, 3]],
        "slice 1 broke out"
    );
    let (near, far) = (&parts[1], &parts[2]);
    assert_eq!(far.1, BodyKind::Dynamic);
    // Out of reach: only contact with slice 1 as it leaves nudges them (under a µm/s).
    assert!(
        far.3.linear.length() < 1e-4,
        "slices 2 and 3 are out of reach: {:?}",
        far.3
    );
    // Slice 1 is the only piece in reach, so its share is the whole blow: 1000 N·s on 500 kg.
    let expected = Vec3::new(0.0, 0.0, -2.0);
    assert!(
        (near.3.linear - expected).length() < 1e-3,
        "{:?} against {expected}",
        near.3
    );
}

#[test]
fn parts_freed_on_later_ticks_by_the_break_budget_still_get_their_share() {
    // Anchored at the far slice, one break a tick: slices 0, 1 and 2 come off the anchored
    // remainder one tick apart, after the blow's tick.
    let blow = Blow {
        tick: 5,
        local: Vec3::new(0.75, 0.5, 1.0),
        strength: 1000.0,
        normal: Vec3::NEG_Z,
    };
    let r = Run {
        anchors: vec![3],
        radius: 3.0,
        breaks_per_tick: 1,
        blows: vec![blow],
        ..Run::default()
    };
    let mut world = run(&r, 12);
    let parts = parts(&mut world);
    let pieces: Vec<&Vec<u32>> = parts.iter().map(|p| &p.0).collect();
    assert_eq!(
        pieces,
        [&vec![0], &vec![1], &vec![2], &vec![3]],
        "every bond broke"
    );
    // Each slice is owed speed × its reach, where speed = strength / Σ mass × reach over the
    // slices the blow frees (0, 1 and 2): the whole blow goes into them.
    let centres = [0.25f32, 0.75, 1.25, 1.75].map(|x| Vec3::new(x, 0.5, 0.5));
    let reach = centres.map(|c| 1.0 - (c - blow.local).length() / 3.0);
    let speed = 1000.0 / (500.0 * reach[..3].iter().sum::<f32>());
    for (i, (pieces, kind, _, v, _)) in parts.iter().take(3).enumerate() {
        assert_eq!(*kind, BodyKind::Dynamic, "{pieces:?}");
        let expected = Vec3::NEG_Z * speed * reach[i];
        assert!(
            (v.linear - expected).length() < 1e-2 * expected.length(),
            "{pieces:?}: {v:?} against {expected}"
        );
    }
    assert_eq!(parts[3].1, BodyKind::Static);
    let remainder = fragments(&mut world)[&vec![3]];
    assert!(
        world
            .get::<concordia_destruction::Absorbed>(remainder)
            .is_none(),
        "the anchored remainder lets the blow go once nothing more is due"
    );
}

#[test]
fn a_moving_breakables_parts_keep_the_wholes_motion_and_no_push() {
    let (v, w) = (Vec3::new(1.0, 0.5, 0.0), Vec3::new(0.0, 0.0, 2.0));
    let r = Run {
        velocity: Velocity {
            linear: v,
            angular: w,
        },
        blows: vec![Blow {
            normal: Vec3::NEG_Z,
            ..middle(5)
        }],
        ..Run::default()
    };
    let split = (6..20)
        .find(|&t| fragments(&mut run(&r, t)).len() == 2)
        .expect("the split");
    let mut world = run(&r, split);
    let all = fragments(&mut world);
    let rotation = world.get::<Transform>(all[&vec![0, 1]]).unwrap().rotation;
    for (pieces, id) in &all {
        assert!(
            world.get::<Impulse>(*id).is_none(),
            "{pieces:?}: no push on a moving breakable's parts"
        );
        let vel = *world.get::<Velocity>(*id).unwrap();
        let dx = if pieces[0] == 0 { -0.5 } else { 0.5 };
        let expected = v + w.cross(rotation * Vec3::new(dx, 0.0, 0.0));
        assert!(
            (vel.linear - expected).length() < 1e-3,
            "{pieces:?}: {vel:?} vs {expected}"
        );
    }
    // And a tick later, nothing else pushed them: the parts' momentum is still the whole's.
    let mut world = run(&r, split + 1);
    let momentum: Vec3 = fragments(&mut world)
        .values()
        .map(|id| {
            let m = world.get::<RigidBody>(*id).unwrap().mass.unwrap();
            world.get::<Velocity>(*id).unwrap().linear * m
        })
        .sum();
    assert!((momentum - v * 2000.0).length() < 1e-1, "{momentum}");
}
