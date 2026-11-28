//! Fields on cloth (M8 8.9): force and impulse fields push garments through `ClothPushes`.

use concordia_cloth::{Cloth, ForceSource, SolverSettings, Surroundings};
use concordia_core::id::DeterministicIdGen;
use concordia_core::math::{Quat, Vec3};
use concordia_destruction::{ClothPushes, Falloff, Field, FieldAge, FieldEffect, FieldShape};
use concordia_scene::builtin::Transform;
use concordia_terra::World;

fn field(shape: FieldShape, effect: FieldEffect, magnitude: f32) -> Field {
    Field {
        shape,
        falloff: Falloff::None,
        effect,
        magnitude,
        duration: 0.0,
    }
}

fn at(p: Vec3) -> Transform {
    Transform {
        translation: p,
        ..Transform::default()
    }
}

#[test]
fn force_fields_push_cloth_away_from_their_centre() {
    let ball = field(FieldShape::Sphere { radius: 2.0 }, FieldEffect::Force, 3.0);
    let tilted = Transform {
        rotation: Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
        ..at(Vec3::new(0.0, 10.0, 0.0))
    };
    let wall = field(
        FieldShape::Plane { normal: Vec3::Y },
        FieldEffect::Force,
        1.0,
    );
    let strain = field(FieldShape::Everywhere, FieldEffect::Strain, 100.0);
    let pushes = ClothPushes::new(vec![
        (ball, at(Vec3::ZERO), false),
        (wall, tilted, false),
        (strain, at(Vec3::ZERO), true),
    ]);
    let inside = pushes.push_at(Vec3::new(1.0, 0.0, 0.0));
    // The ball pushes along +x with 3 N; the tilted plane's normal is -x, and the point is on
    // its back side, so it pushes 1 N along -x. Strain doesn't push.
    assert!(
        inside.force.abs_diff_eq(Vec3::new(2.0, 0.0, 0.0), 1e-5),
        "{inside:?}"
    );
    assert_eq!(inside.impulse, Vec3::ZERO);
    let beyond = pushes.push_at(Vec3::new(-3.0, 0.0, 0.0));
    assert!(
        beyond.force.abs_diff_eq(Vec3::ZERO, 1e-6),
        "only the plane, which is behind: {beyond:?}"
    );

    // On a hanging sheet: a field behind it blows it forward (+z).
    let n = 5;
    let mut positions = Vec::new();
    let mut inv_masses = Vec::new();
    for row in 0..n {
        for col in 0..n {
            positions.push(Vec3::new(col as f32 * 0.1, -(row as f32) * 0.1, 0.0));
            inv_masses.push(if row == 0 { 0.0 } else { 1.0 });
        }
    }
    let mut faces = Vec::new();
    for row in 0..n - 1 {
        for col in 0..n - 1 {
            let i = (row * n + col) as u32;
            let n = n as u32;
            faces.push([i, i + n, i + 1]);
            faces.push([i + 1, i + n, i + n + 1]);
        }
    }
    let settings = SolverSettings::default();
    let cloth = Cloth::from_sheet(&positions, &faces, &inv_masses, &settings, None).unwrap();
    let behind = ClothPushes::new(vec![(
        field(FieldShape::Sphere { radius: 5.0 }, FieldEffect::Force, 5.0),
        at(Vec3::new(0.2, -0.2, -1.0)),
        false,
    )]);
    let sources: [&dyn ForceSource; 1] = [&behind];
    let mut state = cloth.rest_state();
    for _ in 0..30 {
        let around = Surroundings {
            pushes: concordia_cloth::pushes(&sources, &state.positions),
            ..Surroundings::default()
        };
        cloth
            .step_in(&mut state, cloth.rest(), 1.0 / 60.0, &settings, &around)
            .unwrap();
    }
    let bottom = state.positions[n * n - 1];
    assert!(
        bottom.z > 0.05,
        "the field blows the sheet forward: {bottom}"
    );
}

#[test]
fn impulse_fields_kick_cloth_only_on_their_first_tick() {
    let kick = field(FieldShape::Everywhere, FieldEffect::Impulse, 2.0);
    let first = ClothPushes::new(vec![(kick.clone(), at(Vec3::ZERO), true)]);
    let later = ClothPushes::new(vec![(kick, at(Vec3::ZERO), false)]);
    let p = Vec3::new(0.0, 0.0, 4.0);
    let push = first.push_at(p);
    assert!(
        push.impulse.abs_diff_eq(Vec3::new(0.0, 0.0, 2.0), 1e-6),
        "{push:?}"
    );
    assert_eq!(push.force, Vec3::ZERO);
    assert_eq!(later.push_at(p).impulse, Vec3::ZERO, "only once");
}

#[test]
fn cloth_pushes_read_the_worlds_fields() {
    let mut world = World::new();
    let mut ids = DeterministicIdGen::new(5);
    let new = world.spawn(&mut ids).unwrap();
    world.insert(new, at(Vec3::ZERO)).unwrap();
    let kick = field(FieldShape::Everywhere, FieldEffect::Impulse, 1.0);
    world.insert(new, kick.clone()).unwrap();
    let old = world.spawn(&mut ids).unwrap();
    world.insert(old, at(Vec3::ZERO)).unwrap();
    world.insert(old, kick).unwrap();
    world.insert(old, FieldAge { seconds: 0.5 }).unwrap();
    let push = ClothPushes::of(&world).push_at(Vec3::X);
    assert!(
        push.impulse.abs_diff_eq(Vec3::X, 1e-6),
        "only the new field kicks: {push:?}"
    );
}
