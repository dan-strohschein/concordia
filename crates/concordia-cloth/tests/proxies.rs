//! Body proxies (M8 8.9): spheres and (tapered) capsules on a skeleton's joints, generated from
//! the skinned mesh, editable as text, posed with the skin, and never passed through by cloth.

mod common;

use common::{ARM_END, ELBOW, HAND, arm_mesh, arm_palette, arm_radius, arm_skeleton};
use concordia_cloth::{
    BodyProxies, BodyProxy, Cloth, ClothState, ProxyShape, SolverSettings, Surroundings,
};
use concordia_core::math::{Mat4, Quat, Vec3};

const DT: f32 = 1.0 / 60.0;

/// The ends and radii of a round proxy (a sphere has both ends at its centre).
fn ends(shape: &ProxyShape) -> (Vec3, Vec3, f32, f32) {
    match *shape {
        ProxyShape::Sphere { centre, radius } => (centre, centre, radius, radius),
        ProxyShape::Capsule { a, b, radius } => (a, b, radius, radius),
        ProxyShape::TaperedCapsule {
            a,
            b,
            radius_a,
            radius_b,
        } => (a, b, radius_a, radius_b),
    }
}

#[test]
fn proxies_are_generated_from_the_skeleton_and_skinned_mesh() {
    let mesh = arm_mesh();
    let proxies = BodyProxies::generate(&arm_skeleton(), &mesh).unwrap();
    let joints: Vec<u32> = proxies.proxies.iter().map(|p| p.joint).collect();
    assert_eq!(joints, [0, 1, 2], "{proxies:?}");
    // The upper arm and forearm taper: each runs from its joint to the next.
    for (proxy, from, to) in [
        (&proxies.proxies[0], 0.0, ELBOW),
        (&proxies.proxies[1], ELBOW, HAND),
    ] {
        let ProxyShape::TaperedCapsule { a, b, .. } = proxy.shape else {
            panic!("a tapered capsule: {proxy:?}");
        };
        assert!(a.abs_diff_eq(Vec3::new(from, 0.0, 0.0), 1e-5), "{proxy:?}");
        assert!(b.abs_diff_eq(Vec3::new(to, 0.0, 0.0), 1e-5), "{proxy:?}");
    }
    // The hand is a leaf: a sphere among its vertices.
    let ProxyShape::Sphere { centre, .. } = proxies.proxies[2].shape else {
        panic!("a sphere: {:?}", proxies.proxies[2]);
    };
    let middle = Vec3::new((HAND + ARM_END) / 2.0, 0.0, 0.0);
    assert!(centre.abs_diff_eq(middle, 0.01), "{centre}");
    // Each bone's proxy hugs the vertices that bone holds most (within 2 mm of its surface).
    for (v, p) in mesh.positions.iter().enumerate() {
        let p = Vec3::from_array(*p);
        let joint = mesh.joints[v][0] as usize;
        if joint == 2 {
            continue;
        }
        let (a, b, ra, rb) = ends(&proxies.proxies[joint].shape);
        let gap = common::round_distance(p, a, b, ra, rb);
        assert!(
            gap.abs() < 2e-3,
            "vertex {v} at {p} is {gap} m from its proxy (tube radius {})",
            arm_radius(p.x)
        );
    }
}

#[test]
fn proxies_round_trip_canonically() {
    let proxies = BodyProxies {
        proxies: vec![
            BodyProxy {
                joint: 0,
                shape: ProxyShape::TaperedCapsule {
                    a: Vec3::ZERO,
                    b: Vec3::X,
                    radius_a: 0.1,
                    radius_b: 0.08,
                },
            },
            BodyProxy {
                joint: 1,
                shape: ProxyShape::Capsule {
                    a: Vec3::X,
                    b: Vec3::new(1.0, 0.5, 0.0),
                    radius: 0.05,
                },
            },
            BodyProxy {
                joint: 2,
                shape: ProxyShape::Sphere {
                    centre: Vec3::Y,
                    radius: 0.1,
                },
            },
        ],
    };
    let text = concordia_scene::write_document(&proxies).unwrap();
    let back: BodyProxies = concordia_scene::read_document(&text).unwrap();
    assert_eq!(back, proxies);
    assert_eq!(concordia_scene::write_document(&back).unwrap(), text);
    back.validate(3).unwrap();
}

#[test]
fn posed_proxies_follow_their_joints() {
    let proxies = BodyProxies::generate(&arm_skeleton(), &arm_mesh()).unwrap();
    let shift = Vec3::new(0.0, 0.0, 2.0);
    let posed = proxies
        .pose(&arm_palette(std::f32::consts::FRAC_PI_2, shift))
        .unwrap();
    assert_eq!(posed.len(), 3);
    // The forearm points up from the elbow: its middle is inside it, the old middle isn't.
    let elbow = shift + Vec3::new(ELBOW, 0.0, 0.0);
    let up = elbow + Vec3::new(0.0, (HAND - ELBOW) / 2.0, 0.0);
    let was = elbow + Vec3::new((HAND - ELBOW) / 2.0, 0.0, 0.0);
    assert!(posed[1].distance(up) < -0.05, "{:?}", posed[1]);
    assert!(posed[1].distance(was) > 0.05, "{:?}", posed[1]);
    // The upper arm only moved.
    assert!(posed[0].distance(shift + Vec3::new(0.25, 0.0, 0.0)) < -0.05);
}

/// The arm's pose at `tick`: the elbow waving up and down, the shoulder swaying sideways.
fn arm_at(tick: u32) -> Vec<Mat4> {
    let t = tick as f32 * DT;
    arm_palette(
        0.6 * (2.0 * t).sin(),
        Vec3::new(0.0, 0.0, 0.2 * (3.0 * t).sin()),
    )
}

#[test]
fn cloth_never_penetrates_body_proxies_beyond_thickness() {
    let proxies = BodyProxies::generate(&arm_skeleton(), &arm_mesh()).unwrap();
    let settings = SolverSettings {
        thickness: 0.01,
        ..SolverSettings::default()
    };
    let s = common::free_sheet(11, 0.1, Vec3::new(0.6, 0.3, 0.0));
    let cloth = Cloth::from_sheet(&s.positions, &s.faces, &s.inv_masses, &settings, None).unwrap();
    let mut state: ClothState = cloth.rest_state();
    let skinned = cloth.rest().to_vec();
    let mut touching = 0;
    for tick in 0..180 {
        let mut closest = f32::INFINITY;
        let palette = arm_at(tick);
        let around = Surroundings {
            colliders: proxies.pose(&palette).unwrap(),
            ..Surroundings::default()
        };
        cloth
            .step_in(&mut state, &skinned, DT, &settings, &around)
            .unwrap();
        for proxy in &proxies.proxies {
            let m = palette[proxy.joint as usize];
            let (a, b, ra, rb) = ends(&proxy.shape);
            let (a, b) = (m.transform_point3(a), m.transform_point3(b));
            for (v, p) in state.positions.iter().enumerate() {
                let gap = common::round_distance(*p, a, b, ra, rb);
                closest = closest.min(gap);
                assert!(
                    gap >= 0.0,
                    "tick {tick}: vertex {v} is {} m inside proxy {} (thickness {})",
                    -gap,
                    proxy.joint,
                    settings.thickness
                );
            }
        }
        touching += u32::from(closest < 2.0 * settings.thickness);
    }
    // The free sheet lands on the arm, rests there, then the waving arm shakes it off.
    assert!(
        touching >= 30,
        "the sheet lies on the arm for {touching} ticks"
    );
}

/// A posed proxy's radius scales with its matrix (the mean of its axis lengths).
#[test]
fn posed_radius_scales_with_the_palette() {
    let proxies = BodyProxies {
        proxies: vec![BodyProxy {
            joint: 0,
            shape: ProxyShape::Sphere {
                centre: Vec3::ZERO,
                radius: 0.1,
            },
        }],
    };
    let m = Mat4::from_scale_rotation_translation(
        Vec3::splat(2.0),
        Quat::from_rotation_y(1.0),
        Vec3::X,
    );
    let posed = proxies.pose(&[m]).unwrap();
    assert!((posed[0].distance(Vec3::X) + 0.2).abs() < 1e-5);
}
