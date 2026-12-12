//! Gameplay traces and overlaps (M21 21.27): line, sphere, capsule and box traces, single and
//! multi; overlaps; layer filtering, ignore lists, sensors and characters; bad input; the same
//! answers at 1 and 8 threads.

mod common;

use common::Sim;
use concordia_core::id::EntityId;
use concordia_core::math::{Quat, Vec3};
use concordia_physics::{
    CharacterController, Collider, ColliderShape, LayerMask, PhysicsLayer, PhysicsSettings,
    QueryFilter, QueryShape, RayHit, RigidBody, Trace,
};
use concordia_scene::builtin::Transform;

/// Three unit cubes along -Z at 5, 10 and 15 m (the middle one on layer 3), a sensor at 2.5 m,
/// and a character at 20 m; all stepped once.
struct Lane {
    sim: Sim,
    near: EntityId,
    mid: EntityId,
    far: EntityId,
    sensor: EntityId,
    character: EntityId,
}

fn cube_at(sim: &mut Sim, z: f32, layer: u8) -> EntityId {
    let mut collider = Collider::new(ColliderShape::Box {
        half_extents: Vec3::splat(0.5),
    });
    collider.layer = PhysicsLayer::new(layer).unwrap();
    sim.spawn(Vec3::new(0.0, 0.0, z), RigidBody::fixed(), collider)
}

fn lane(threads: usize) -> Lane {
    let mut sim = Sim::with(PhysicsSettings::default(), threads);
    let near = cube_at(&mut sim, -5.0, 0);
    let mid = cube_at(&mut sim, -10.0, 3);
    let far = cube_at(&mut sim, -15.0, 0);
    let mut trigger = Collider::new(ColliderShape::Sphere { radius: 0.5 });
    trigger.is_sensor = true;
    let sensor = sim.spawn(Vec3::new(0.0, 0.0, -2.5), RigidBody::fixed(), trigger);
    let character = sim.ball(Vec3::ZERO, 0.1);
    sim.world.remove::<RigidBody>(character).unwrap();
    sim.world.remove::<Collider>(character).unwrap();
    sim.world
        .get_mut::<Transform>(character)
        .unwrap()
        .translation = Vec3::new(0.0, -0.9, -20.0);
    sim.world
        .insert(character, CharacterController::default())
        .unwrap();
    sim.step(1);
    Lane {
        sim,
        near,
        mid,
        far,
        sensor,
        character,
    }
}

fn trace(shape: QueryShape, multi: bool, filter: QueryFilter) -> Trace {
    Trace {
        shape,
        multi,
        filter,
        ..Trace::line(Vec3::ZERO, Vec3::new(0.0, 0.0, -30.0))
    }
}

fn run(l: &Lane, t: &Trace) -> Vec<RayHit> {
    l.sim.physics.trace(t).expect("a valid trace")
}

fn entities(hits: &[RayHit]) -> Vec<EntityId> {
    hits.iter().map(|h| h.entity).collect()
}

const SHAPES: [QueryShape; 4] = [
    QueryShape::Line,
    QueryShape::Sphere { radius: 0.25 },
    QueryShape::Capsule {
        half_height: 0.25,
        radius: 0.2,
    },
    QueryShape::Box {
        half_extents: Vec3::new(0.2, 0.2, 0.2),
    },
];

#[test]
fn every_trace_kind_hits_the_nearest_body_with_its_distance_and_normal() {
    let l = lane(1);
    for shape in SHAPES {
        let hits = run(&l, &trace(shape, false, QueryFilter::default()));
        assert_eq!(entities(&hits), vec![l.near], "{shape:?}");
        let h = hits[0];
        // The cube's face is at z = -4.5; a swept shape stops its own half-size earlier.
        let reach = match shape {
            QueryShape::Line => 0.0,
            QueryShape::Sphere { radius } => radius,
            QueryShape::Capsule { radius, .. } => radius,
            QueryShape::Box { half_extents } => half_extents.z,
        };
        assert!(
            (h.distance - (4.5 - reach)).abs() < 0.03,
            "{shape:?}: {h:?}"
        );
        assert!(h.normal.abs_diff_eq(Vec3::Z, 1e-2), "{shape:?}: {h:?}");
        assert!(
            (h.point.z + 4.5).abs() < 0.03,
            "{shape:?}: contact on the face {h:?}"
        );
    }
}

#[test]
fn multi_traces_return_every_body_by_distance_and_see_characters() {
    let l = lane(1);
    for shape in SHAPES {
        let hits = run(&l, &trace(shape, true, QueryFilter::default()));
        assert_eq!(
            entities(&hits),
            vec![l.near, l.mid, l.far, l.character],
            "{shape:?}"
        );
        assert!(
            hits.windows(2).all(|w| w[0].distance <= w[1].distance),
            "{shape:?}: {hits:?}"
        );
    }
}

#[test]
fn channels_ignore_lists_sensors_and_characters_filter_hits() {
    let l = lane(1);
    let without_3 = QueryFilter {
        layers: LayerMask::ALL.without(PhysicsLayer::new(3).unwrap()),
        ..QueryFilter::default()
    };
    let ignoring = QueryFilter {
        ignore: vec![l.near, l.far],
        ..QueryFilter::default()
    };
    let sensors = QueryFilter {
        sensors: true,
        ..QueryFilter::default()
    };
    let no_characters = QueryFilter {
        characters: false,
        ..QueryFilter::default()
    };
    let only_sensors = QueryFilter {
        solids: false,
        sensors: true,
        characters: false,
        ..QueryFilter::default()
    };
    for shape in SHAPES {
        let multi = |f: &QueryFilter| entities(&run(&l, &trace(shape, true, f.clone())));
        assert_eq!(
            multi(&without_3),
            vec![l.near, l.far, l.character],
            "{shape:?}"
        );
        assert_eq!(multi(&ignoring), vec![l.mid, l.character], "{shape:?}");
        assert_eq!(
            multi(&sensors)[0],
            l.sensor,
            "{shape:?}: sensors when asked"
        );
        assert_eq!(
            multi(&no_characters),
            vec![l.near, l.mid, l.far],
            "{shape:?}"
        );
        assert_eq!(multi(&only_sensors), vec![l.sensor], "{shape:?}");
        let single = entities(&run(&l, &trace(shape, false, ignoring.clone())));
        assert_eq!(single, vec![l.mid], "{shape:?}: the nearest not ignored");
    }
}

#[test]
fn a_trace_starting_inside_a_body_hits_it_at_distance_zero() {
    let l = lane(1);
    let t = Trace {
        shape: QueryShape::Sphere { radius: 0.3 },
        ..Trace::line(Vec3::new(0.0, 0.0, -5.0), Vec3::new(0.0, 0.0, -7.0))
    };
    let hits = run(&l, &t);
    assert_eq!(entities(&hits), vec![l.near]);
    assert!(hits[0].distance.abs() < 1e-4, "{hits:?}");
}

#[test]
fn rotated_boxes_sweep_with_their_rotation() {
    let mut sim = Sim::new();
    // A thin wall across the lane, and a long flat box swept towards it: turned 90 degrees about
    // Y its long side leads, so it touches the wall sooner.
    let wall = sim.spawn(
        Vec3::new(0.0, 0.0, -5.0),
        RigidBody::fixed(),
        Collider::new(ColliderShape::Box {
            half_extents: Vec3::new(5.0, 5.0, 0.1),
        }),
    );
    sim.step(1);
    let sweep = |rotation: Quat| {
        let t = Trace {
            shape: QueryShape::Box {
                half_extents: Vec3::new(0.1, 0.1, 2.0),
            },
            rotation,
            ..Trace::line(Vec3::ZERO, Vec3::new(0.0, 0.0, -10.0))
        };
        sim.physics.trace(&t).unwrap()[0]
    };
    let lengthwise = sweep(Quat::IDENTITY);
    let across = sweep(Quat::from_rotation_y(std::f32::consts::FRAC_PI_2));
    assert_eq!(lengthwise.entity, wall);
    assert!((lengthwise.distance - 2.9).abs() < 0.03, "{lengthwise:?}");
    assert!((across.distance - 4.8).abs() < 0.03, "{across:?}");
}

#[test]
fn overlaps_list_the_bodies_a_shape_touches_in_entity_order() {
    let l = lane(1);
    let all = QueryFilter {
        sensors: true,
        ..QueryFilter::default()
    };
    let at = |z: f32, shape: QueryShape, f: &QueryFilter| {
        l.sim
            .physics
            .overlap(shape, Vec3::new(0.0, 0.0, z), Quat::IDENTITY, f)
            .unwrap()
    };
    let big = QueryShape::Box {
        half_extents: Vec3::new(1.0, 1.0, 6.0),
    };
    let mut expected = vec![l.near, l.mid, l.sensor];
    expected.sort();
    assert_eq!(at(-6.0, big, &all), expected);
    assert_eq!(at(-6.0, big, &QueryFilter::default()), {
        let mut v = vec![l.near, l.mid];
        v.sort();
        v
    });
    let ignoring = QueryFilter {
        ignore: vec![l.mid],
        ..QueryFilter::default()
    };
    assert_eq!(at(-6.0, big, &ignoring), vec![l.near]);
    for shape in &SHAPES[1..] {
        assert_eq!(at(-5.0, *shape, &all), vec![l.near], "{shape:?}");
        assert!(
            at(-7.5, *shape, &all).is_empty(),
            "{shape:?}: between cubes"
        );
    }
    let capsule = QueryShape::Capsule {
        half_height: 0.5,
        radius: 0.3,
    };
    assert_eq!(at(-20.0, capsule, &all), vec![l.character]);
    let no_characters = QueryFilter {
        characters: false,
        ..QueryFilter::default()
    };
    assert!(at(-20.0, capsule, &no_characters).is_empty());
}

#[test]
fn bad_queries_are_errors_not_panics() {
    let l = lane(1);
    let bad = [
        Trace::line(Vec3::ZERO, Vec3::ZERO),
        Trace::line(Vec3::splat(f32::NAN), Vec3::ONE),
        Trace::line(Vec3::ZERO, Vec3::splat(f32::INFINITY)),
        Trace {
            shape: QueryShape::Sphere { radius: -1.0 },
            ..Trace::line(Vec3::ZERO, Vec3::ONE)
        },
        Trace {
            shape: QueryShape::Box {
                half_extents: Vec3::new(1.0, 0.0, 1.0),
            },
            ..Trace::line(Vec3::ZERO, Vec3::ONE)
        },
        Trace {
            shape: QueryShape::Capsule {
                half_height: 1.0,
                radius: f32::NAN,
            },
            ..Trace::line(Vec3::ZERO, Vec3::ONE)
        },
        Trace {
            shape: QueryShape::Sphere { radius: 1.0 },
            rotation: Quat::from_xyzw(0.0, 0.0, 0.0, 0.0),
            ..Trace::line(Vec3::ZERO, Vec3::ONE)
        },
    ];
    for t in &bad {
        assert!(l.sim.physics.trace(t).is_err(), "{t:?}");
    }
    let f = QueryFilter::default();
    assert!(
        l.sim
            .physics
            .overlap(QueryShape::Line, Vec3::ZERO, Quat::IDENTITY, &f)
            .is_err(),
        "a line has no volume"
    );
    assert!(
        l.sim
            .physics
            .overlap(
                QueryShape::Sphere { radius: 1.0 },
                Vec3::splat(f32::NAN),
                Quat::IDENTITY,
                &f
            )
            .is_err()
    );
}

#[test]
fn raycast_keeps_its_old_meaning_through_trace() {
    let l = lane(1);
    let ray = concordia_core::math::Ray::new(Vec3::ZERO, Vec3::NEG_Z).unwrap();
    let hit = l.sim.physics.raycast(&ray, 100.0, LayerMask::ALL).unwrap();
    assert_eq!(hit.entity, l.near, "no sensors");
    let past = l.sim.physics.raycast(
        &concordia_core::math::Ray::new(Vec3::new(0.0, 0.0, -17.0), Vec3::NEG_Z).unwrap(),
        100.0,
        LayerMask::ALL,
    );
    assert!(past.is_none(), "no characters: {past:?}");
}

/// Every query's answers, as bits, after the bodies have moved for a while.
fn answers(threads: usize) -> Vec<u32> {
    let mut l = lane(threads);
    for i in 0..6 {
        l.sim.ball(
            Vec3::new(0.3 * i as f32, 3.0 + i as f32, -5.0 - 2.0 * i as f32),
            0.4,
        );
    }
    l.sim.ground();
    l.sim.step(90);
    let mut out = Vec::new();
    let all = QueryFilter {
        sensors: true,
        ..QueryFilter::default()
    };
    for shape in SHAPES {
        for from in [Vec3::new(0.0, 4.0, 0.0), Vec3::new(1.0, 0.5, 2.0)] {
            let t = Trace {
                shape,
                multi: true,
                filter: all.clone(),
                ..Trace::line(from, Vec3::new(0.5, -0.5, -25.0))
            };
            for h in l.sim.physics.trace(&t).unwrap() {
                out.extend(h.entity.as_uuid().as_bytes().iter().map(|b| u32::from(*b)));
                out.extend(h.point.to_array().map(f32::to_bits));
                out.extend(h.normal.to_array().map(f32::to_bits));
                out.push(h.distance.to_bits());
            }
        }
    }
    let ids = l
        .sim
        .physics
        .overlap(
            QueryShape::Box {
                half_extents: Vec3::new(3.0, 3.0, 12.0),
            },
            Vec3::new(0.0, 1.0, -10.0),
            Quat::IDENTITY,
            &all,
        )
        .unwrap();
    out.extend(
        ids.iter()
            .flat_map(|e| e.as_uuid().as_bytes().map(u32::from)),
    );
    out
}

#[test]
fn traces_and_overlaps_are_the_same_at_1_and_8_threads() {
    let one = answers(1);
    assert!(one.len() > 100, "the queries hit things");
    assert_eq!(one, answers(1), "repeatable");
    assert_eq!(one, answers(8));
}
