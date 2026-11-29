//! Forces (M8 8.9): wind, and pushes from force sources such as 8.4's fields.

mod common;

use concordia_cloth::{Cloth, ClothState, ForceSource, Push, SolverSettings, Surroundings, Wind};
use concordia_core::math::Vec3;

const DT: f32 = 1.0 / 60.0;

fn hanging() -> Cloth {
    let s = common::sheet();
    Cloth::from_sheet(
        &s.positions,
        &s.faces,
        &s.inv_masses,
        &SolverSettings::default(),
        None,
    )
    .unwrap()
}

/// The mean move of the sheet's vertices after a second among `around`.
fn drift(cloth: &Cloth, around: &Surroundings) -> Vec3 {
    let settings = SolverSettings::default();
    let mut state: ClothState = cloth.rest_state();
    for _ in 0..60 {
        cloth
            .step_in(&mut state, cloth.rest(), DT, &settings, around)
            .unwrap();
    }
    let n = state.positions.len() as f32;
    state
        .positions
        .iter()
        .zip(cloth.rest())
        .map(|(p, r)| *p - *r)
        .sum::<Vec3>()
        / n
}

#[test]
fn wind_field_moves_cloth_in_its_direction() {
    let cloth = hanging();
    let blow = |velocity: Vec3| Surroundings {
        wind: Wind {
            velocity,
            drag: 2.0,
        },
        ..Surroundings::default()
    };
    let still = drift(&cloth, &Surroundings::default());
    let ahead = drift(&cloth, &blow(Vec3::new(0.0, 0.0, 5.0)));
    let back = drift(&cloth, &blow(Vec3::new(0.0, 0.0, -5.0)));
    assert!(still.z.abs() < 1e-4, "no wind, no drift: {still}");
    assert!(ahead.z > 0.1, "the wind blows the sheet along +z: {ahead}");
    assert!(back.z < -0.1, "and along -z when it turns: {back}");
    assert!((ahead.x - still.x).abs() < 0.01, "not sideways: {ahead}");
}

/// A push away from a point, like a spherical force field.
struct Blast {
    at: Vec3,
    force: f32,
    impulse: f32,
}

impl ForceSource for Blast {
    fn push_at(&self, p: Vec3) -> Push {
        let away = (p - self.at).normalize_or_zero();
        Push {
            force: away * self.force,
            impulse: away * self.impulse,
        }
    }
}

#[test]
fn pushes_from_force_sources_move_cloth() {
    let cloth = hanging();
    let blast = Blast {
        at: Vec3::new(0.5, 4.5, -1.0),
        force: 6.0,
        impulse: 0.0,
    };
    let kick = Blast {
        at: Vec3::new(0.5, 4.5, -1.0),
        force: 0.0,
        impulse: 0.5,
    };
    let sources: [&dyn ForceSource; 2] = [&blast, &kick];
    let pushes = concordia_cloth::pushes(&sources, cloth.rest());
    assert_eq!(pushes.len(), cloth.rest().len());
    let p = cloth.rest()[60];
    let both = blast.push_at(p);
    assert_eq!(pushes[60].force, both.force, "forces sum");
    assert_eq!(pushes[60].impulse, kick.push_at(p).impulse, "impulses sum");
    let pushed = drift(
        &cloth,
        &Surroundings {
            pushes,
            ..Surroundings::default()
        },
    );
    assert!(
        pushed.z > 0.1,
        "pushed away from the blast, along +z: {pushed}"
    );
    let none: [&dyn ForceSource; 0] = [];
    assert!(
        concordia_cloth::pushes(&none, cloth.rest())
            .iter()
            .all(|p| *p == Push::default())
    );
}

#[test]
fn a_steady_force_alone_pushes_cloth_away_from_its_source() {
    // No impulse: only the force's acceleration (force × inverse mass, each substep) moves it.
    let cloth = hanging();
    let blast = Blast {
        at: Vec3::new(0.5, 4.5, -1.0),
        force: 6.0,
        impulse: 0.0,
    };
    let sources: [&dyn ForceSource; 1] = [&blast];
    let pushes = concordia_cloth::pushes(&sources, cloth.rest());
    assert!(pushes.iter().all(|p| p.impulse == Vec3::ZERO));
    let pushed = drift(
        &cloth,
        &Surroundings {
            pushes,
            ..Surroundings::default()
        },
    );
    assert!(
        pushed.z > 0.05,
        "pushed away from the force, along +z: {pushed}"
    );
}
