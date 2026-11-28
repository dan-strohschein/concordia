//! Robustness (M8 8.9): teleports reset the cloth, the speed clamp, simulation LOD, and bad
//! input refused.

mod common;

use concordia_cloth::{
    BodyProxies, BodyProxy, Cloth, ClothState, Plane, Primitive, ProxyShape, Push, SolverSettings,
    Surroundings, Wind,
};
use concordia_core::math::{Mat4, Vec3};

const DT: f32 = 1.0 / 60.0;

fn fastest(state: &ClothState) -> f32 {
    state
        .velocities
        .iter()
        .map(|v| v.length())
        .fold(0.0, f32::max)
}

/// The furthest any vertex is from its skinned place.
fn off_skin(state: &ClothState, skinned: &[Vec3]) -> f32 {
    state
        .positions
        .iter()
        .zip(skinned)
        .map(|(p, s)| p.distance(*s))
        .fold(0.0, f32::max)
}

#[test]
fn teleport_resets_without_explosion() {
    let settings = SolverSettings::default();
    let (cloth, _) = common::cape_cloth(&settings);
    let mut state = cloth.rest_state();
    let jump = Vec3::new(100.0, 0.0, 30.0);
    let skin = |tick: u32| {
        let walked = common::walking(cloth.rest(), tick, DT);
        match tick >= 60 {
            true => walked.into_iter().map(|p| p + jump).collect(),
            false => walked,
        }
    };
    for tick in 0..60 {
        cloth.step(&mut state, &skin(tick), DT, &settings).unwrap();
    }
    let walking = off_skin(&state, &skin(59));
    assert!(
        walking > 1e-3,
        "a walk isn't a teleport: the cloth moves on its own ({walking})"
    );
    cloth.step(&mut state, &skin(60), DT, &settings).unwrap();
    let after = fastest(&state);
    assert!(
        after < 1.0,
        "the teleport leaves the cloth still, not flung ({after} m/s)"
    );
    let near = off_skin(&state, &skin(60));
    assert!(near < 0.05, "it lands on the skinned pose ({near} m off)");
    for tick in 61..180 {
        cloth.step(&mut state, &skin(tick), DT, &settings).unwrap();
        let speed = fastest(&state);
        assert!(
            speed < 5.0,
            "tick {tick}: no explosion afterwards ({speed} m/s)"
        );
    }
}

#[test]
fn the_speed_clamp_holds_under_a_huge_push() {
    let settings = SolverSettings {
        max_speed: 3.0,
        ..SolverSettings::default()
    };
    let s = common::sheet();
    let cloth = Cloth::from_sheet(&s.positions, &s.faces, &s.inv_masses, &settings, None).unwrap();
    let mut state = cloth.rest_state();
    let around = Surroundings {
        pushes: vec![
            Push {
                force: Vec3::new(1e6, 0.0, 0.0),
                impulse: Vec3::ZERO,
            };
            cloth.rest().len()
        ],
        ..Surroundings::default()
    };
    for _ in 0..10 {
        cloth
            .step_in(&mut state, cloth.rest(), DT, &settings, &around)
            .unwrap();
    }
    let moved = state.positions[cloth.rest().len() - 1].x - cloth.rest()[cloth.rest().len() - 1].x;
    assert!(moved > 0.01, "the push moves the sheet ({moved} m)");
    // Velocities come from moves after the constraints, so only the predicted speed is clamped;
    // no vertex can cover more than the clamp's distance in a substep before the constraints.
    assert!(
        moved < 3.0 * 10.0 * DT + 1e-3,
        "{moved} m in {} s",
        10.0 * DT
    );
}

#[test]
fn lod_falls_back_to_skinning_beyond_distance() {
    let settings = SolverSettings {
        lod_distance: Some(10.0),
        ..SolverSettings::default()
    };
    let (cloth, _) = common::cape_cloth(&settings);
    let mut state = cloth.rest_state();
    let far = Surroundings {
        viewer: Some(Vec3::new(40.0, 0.0, 0.0)),
        ..Surroundings::default()
    };
    for tick in 0..30 {
        let skinned = common::walking(cloth.rest(), tick, DT);
        cloth
            .step_in(&mut state, &skinned, DT, &settings, &far)
            .unwrap();
        assert_eq!(
            state.positions, skinned,
            "tick {tick}: beyond 10 m it is skinned exactly"
        );
        assert!(
            state.velocities.iter().all(|v| *v == Vec3::ZERO),
            "tick {tick}: still"
        );
    }
    let near = Surroundings {
        viewer: Some(Vec3::new(1.0, 0.0, 2.0)),
        ..Surroundings::default()
    };
    for tick in 30..90 {
        let skinned = common::walking(cloth.rest(), tick, DT);
        cloth
            .step_in(&mut state, &skinned, DT, &settings, &near)
            .unwrap();
        assert!(fastest(&state) < 5.0, "tick {tick}: it picks up calmly");
    }
    let skinned = common::walking(cloth.rest(), 89, DT);
    let moved = off_skin(&state, &skinned);
    assert!(
        moved > 1e-3,
        "within 10 m it is solved again ({moved} m off the skin)"
    );
    // No viewer: always solved.
    let mut alone = cloth.rest_state();
    cloth.step(&mut alone, cloth.rest(), DT, &settings).unwrap();
    assert_ne!(alone.positions, cloth.rest().to_vec());
}

#[test]
fn bad_collision_and_force_input_is_refused() {
    let p = Vec3::ZERO;
    for bad in [
        Primitive::sphere(p, -0.1),
        Primitive::sphere(p, f32::NAN),
        Primitive::sphere(Vec3::splat(f32::INFINITY), 0.1),
        Primitive::tapered_capsule(p, Vec3::X, 0.1, -0.2),
        Primitive::convex(Vec::new()),
        Primitive::half_space(p, Vec3::ZERO),
    ] {
        assert!(bad.is_err(), "{bad:?}");
    }
    assert!(Plane::new(Vec3::new(f32::NAN, 1.0, 0.0), 0.0).is_err());
    assert!(Plane::new(Vec3::Y, f32::INFINITY).is_err());
    let unit = Plane::new(Vec3::new(0.0, 3.0, 0.0), 1.0).unwrap();
    assert_eq!(unit.normal(), Vec3::Y, "normals are normalized");

    let ok = SolverSettings::default();
    for bad in [
        SolverSettings {
            thickness: -0.01,
            ..ok
        },
        SolverSettings {
            friction: f32::NAN,
            ..ok
        },
        SolverSettings {
            self_collision: Some(0.0),
            ..ok
        },
        SolverSettings {
            teleport_distance: 0.0,
            ..ok
        },
        SolverSettings {
            lod_distance: Some(-1.0),
            ..ok
        },
    ] {
        assert!(bad.validate().is_err(), "{bad:?}");
    }

    let (cloth, _) = common::cape_cloth(&ok);
    let n = cloth.rest().len();
    for (what, around) in [
        (
            "pushes for every vertex",
            Surroundings {
                pushes: vec![Push::default(); n - 1],
                ..Surroundings::default()
            },
        ),
        (
            "a finite push",
            Surroundings {
                pushes: vec![
                    Push {
                        force: Vec3::NAN,
                        impulse: Vec3::ZERO
                    };
                    n
                ],
                ..Surroundings::default()
            },
        ),
        (
            "a finite wind",
            Surroundings {
                wind: Wind {
                    velocity: Vec3::INFINITY,
                    drag: 1.0,
                },
                ..Surroundings::default()
            },
        ),
        (
            "a drag of 0 or more",
            Surroundings {
                wind: Wind {
                    velocity: Vec3::X,
                    drag: -1.0,
                },
                ..Surroundings::default()
            },
        ),
        (
            "a finite viewer",
            Surroundings {
                viewer: Some(Vec3::NAN),
                ..Surroundings::default()
            },
        ),
    ] {
        let mut state = cloth.rest_state();
        let refused = cloth.step_in(&mut state, cloth.rest(), DT, &ok, &around);
        assert!(refused.is_err(), "{what}");
        assert_eq!(state, cloth.rest_state(), "{what}: nothing changed");
    }

    let wrong_joint = BodyProxies {
        proxies: vec![BodyProxy {
            joint: 3,
            shape: ProxyShape::Sphere {
                centre: p,
                radius: 0.1,
            },
        }],
    };
    assert!(
        wrong_joint.validate(3).is_err(),
        "a joint past the skeleton's"
    );
    assert!(
        wrong_joint.pose(&[Mat4::IDENTITY; 3]).is_err(),
        "a matrix per joint"
    );
    let bad_radius = BodyProxies {
        proxies: vec![BodyProxy {
            joint: 0,
            shape: ProxyShape::Capsule {
                a: p,
                b: Vec3::X,
                radius: -1.0,
            },
        }],
    };
    assert!(bad_radius.validate(1).is_err(), "radii 0 or more");
    let mut unskinned = common::arm_mesh();
    unskinned.joints.clear();
    unskinned.weights.clear();
    let refused = BodyProxies::generate(&common::arm_skeleton(), &unskinned);
    assert!(refused.is_err(), "a skinned mesh");
    let mut stray = common::arm_mesh();
    stray.joints[0] = [7, 0, 0, 0];
    assert!(
        BodyProxies::generate(&common::arm_skeleton(), &stray).is_err(),
        "joints in range"
    );
}
