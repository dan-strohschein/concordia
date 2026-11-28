//! The CPU reference solver (M8 8.8a, ADR-0182): XPBD with small steps (many substeps, one
//! iteration each) over stretch, bending, tethers and max distance, checked against Jolt's soft
//! body on a hanging sheet.

mod common;

use concordia_cloth::{Cloth, ClothState, SolverSettings, TetherMode};
use concordia_core::math::Vec3;
use concordia_physics::{SoftReference, SoftSheet};

const DT: f32 = 1.0 / 60.0;
const N: usize = 11;
const SPACING: f32 = 0.1;

/// An n × n sheet hanging in the XY plane from its top row (the oracle's own fixture).
fn sheet() -> SoftSheet {
    let mut s = SoftSheet::default();
    for row in 0..N {
        for col in 0..N {
            s.positions.push(Vec3::new(
                col as f32 * SPACING,
                5.0 - row as f32 * SPACING,
                0.0,
            ));
            s.inv_masses.push(if row == 0 { 0.0 } else { 1.0 });
        }
    }
    for row in 0..N - 1 {
        for col in 0..N - 1 {
            let i = (row * N + col) as u32;
            let n = N as u32;
            s.faces.push([i, i + n, i + 1]);
            s.faces.push([i + 1, i + n, i + n + 1]);
        }
    }
    s
}

fn cloth(settings: &SolverSettings, tethers: Option<TetherMode>) -> Cloth {
    let s = sheet();
    Cloth::from_sheet(&s.positions, &s.faces, &s.inv_masses, settings, tethers).unwrap()
}

/// Runs `cloth` for `ticks`; the pinned top row stays where it was (it is its own skinned pose).
fn run(cloth: &Cloth, ticks: u32, settings: &SolverSettings) -> ClothState {
    let mut state = cloth.rest_state();
    let skinned = cloth.rest().to_vec();
    for _ in 0..ticks {
        cloth.step(&mut state, &skinned, DT, settings).unwrap();
    }
    state
}

fn stiff() -> SolverSettings {
    SolverSettings {
        substeps: 8,
        stretch_compliance: 0.0,
        bend_compliance: Some(1e-3),
        ..SolverSettings::default()
    }
}

/// The same sheet held out level (in the XZ plane) from its pinned first row, to swing down.
fn level_sheet() -> SoftSheet {
    let mut s = sheet();
    for (v, p) in s.positions.iter_mut().enumerate() {
        let (row, col) = (v / N, v % N);
        *p = Vec3::new(col as f32 * SPACING, 5.0, row as f32 * SPACING);
    }
    s
}

#[test]
fn cpu_solver_matches_jolt_soft_body_on_a_hanging_sheet() {
    let s = level_sheet();
    // Jolt's sheet has no bending constraints.
    let settings = SolverSettings {
        bend_compliance: None,
        ..stiff()
    };
    let c = Cloth::from_sheet(&s.positions, &s.faces, &s.inv_masses, &settings, None).unwrap();
    let mut reference = SoftReference::new(&s).unwrap();
    let mut state = c.rest_state();
    let mut ticks = 0;
    for at in [15, 30, 60] {
        reference.step(at - ticks, DT).unwrap();
        for _ in ticks..at {
            c.step(&mut state, c.rest(), DT, &settings).unwrap();
        }
        ticks = at;
        let want = reference.positions();
        let fell = want[N * N - 1].y < 4.8;
        assert!(fell, "tick {at}: Jolt's sheet swings down");
        let worst = state
            .positions
            .iter()
            .zip(&want)
            .map(|(a, b)| a.distance(*b))
            .fold(0.0f32, f32::max);
        assert!(
            worst < 0.05,
            "tick {at}: the furthest vertex is {worst} m from Jolt's"
        );
    }
}

/// Kinetic plus gravitational energy (unit masses for free vertices).
fn energy(cloth: &Cloth, state: &ClothState, settings: &SolverSettings) -> f64 {
    state
        .positions
        .iter()
        .zip(&state.velocities)
        .zip(cloth.inv_masses())
        .filter(|(_, w)| **w > 0.0)
        .map(|((x, v), w)| {
            let m = f64::from(1.0 / w);
            0.5 * m * f64::from(v.length_squared()) - m * f64::from(settings.gravity.dot(*x))
        })
        .sum()
}

#[test]
fn energy_does_not_grow_on_a_resting_sheet() {
    let settings = stiff();
    let c = cloth(&settings, None);
    let mut state = run(&c, 300, &settings);
    let skinned = c.rest().to_vec();
    let start = energy(&c, &state, &settings);
    for tick in 0..300 {
        c.step(&mut state, &skinned, DT, &settings).unwrap();
        let now = energy(&c, &state, &settings);
        assert!(
            now <= start + start.abs() * 1e-6,
            "tick {tick}: energy grew from {start} to {now}"
        );
    }
}

/// How far each free vertex is from the nearest pinned one, at most, relative to rest.
fn worst_stretch(cloth: &Cloth, state: &ClothState) -> f32 {
    let pinned: Vec<usize> = (0..N).collect();
    (N..N * N)
        .map(|v| {
            let rest = pinned
                .iter()
                .map(|&a| cloth.rest()[v].distance(cloth.rest()[a]))
                .fold(f32::INFINITY, f32::min);
            let now = pinned
                .iter()
                .map(|&a| state.positions[v].distance(state.positions[a]))
                .fold(f32::INFINITY, f32::min);
            now / rest
        })
        .fold(0.0, f32::max)
}

#[test]
fn tethers_bound_stretch_under_gravity() {
    // Stretchy cloth: without tethers it sags well past its length.
    let settings = SolverSettings {
        substeps: 4,
        stretch_compliance: 1e-2,
        ..SolverSettings::default()
    };
    let loose = worst_stretch(
        &cloth(&settings, None),
        &run(&cloth(&settings, None), 180, &settings),
    );
    let tethered_cloth = cloth(&settings, Some(TetherMode::Euclidean));
    let tethered = worst_stretch(&tethered_cloth, &run(&tethered_cloth, 180, &settings));
    assert!(loose > 1.2, "untethered it stretches: {loose}");
    assert!(
        tethered <= 1.0 + 1e-3,
        "tethered it never passes its rest distance: {tethered}"
    );
}

#[test]
fn max_distance_is_never_exceeded() {
    let render = common::cape(16);
    let sim = concordia_cloth::sim_mesh(&render, &common::spec()).unwrap();
    // The top row is skinned; the rest may move 5 cm from where the skin puts it.
    let max_distance: Vec<f32> = sim
        .positions
        .iter()
        .map(|p| if p[1] > -1e-4 { 0.0 } else { 0.05 })
        .collect();
    let settings = stiff();
    let mass = vec![1.0; sim.positions.len()];
    let c = Cloth::from_sim(
        &sim,
        &max_distance,
        &mass,
        &settings,
        Some(TetherMode::Geodesic),
    )
    .unwrap();
    let mut state = c.rest_state();
    // The wearer turns and walks: the skinned pose moves every tick.
    for tick in 0..120 {
        let t = tick as f32 * DT;
        let skinned: Vec<Vec3> = c
            .rest()
            .iter()
            .map(|p| concordia_core::math::Quat::from_rotation_y(t) * *p + Vec3::new(t, 0.0, 0.0))
            .collect();
        c.step(&mut state, &skinned, DT, &settings).unwrap();
        for (v, (x, s)) in state.positions.iter().zip(&skinned).enumerate() {
            let gap = x.distance(*s);
            assert!(
                gap <= max_distance[v] + 1e-5,
                "tick {tick} vertex {v}: {gap} m from its skin"
            );
        }
    }
}

#[test]
fn deterministic_mode_is_bitwise_repeatable() {
    let settings = stiff();
    let bits = |s: ClothState| -> Vec<[u32; 3]> {
        s.positions
            .iter()
            .map(|p| p.to_array().map(f32::to_bits))
            .collect()
    };
    let a = bits(run(
        &cloth(&settings, Some(TetherMode::Geodesic)),
        120,
        &settings,
    ));
    let b = bits(run(
        &cloth(&settings, Some(TetherMode::Geodesic)),
        120,
        &settings,
    ));
    assert_eq!(a, b);
}

#[test]
fn substep_count_trades_stiffness_monotonically() {
    let stretch: Vec<f32> = [1, 2, 4, 8, 16]
        .map(|substeps| {
            let settings = SolverSettings {
                substeps,
                stretch_compliance: 0.0,
                ..SolverSettings::default()
            };
            let c = cloth(&settings, None);
            worst_stretch(&c, &run(&c, 120, &settings))
        })
        .to_vec();
    for pair in stretch.windows(2) {
        assert!(pair[1] < pair[0], "more substeps, stiffer: {stretch:?}");
    }
}

#[test]
fn bad_settings_and_inputs_are_errors() {
    let ok = SolverSettings::default();
    for bad in [
        SolverSettings { substeps: 0, ..ok },
        SolverSettings {
            stretch_compliance: -1.0,
            ..ok
        },
        SolverSettings {
            damping: f32::NAN,
            ..ok
        },
    ] {
        assert!(bad.validate().is_err(), "{bad:?}");
    }
    let s = sheet();
    assert!(Cloth::from_sheet(&s.positions, &s.faces, &s.inv_masses[1..], &ok, None).is_err());
    let c = cloth(&ok, None);
    let mut state = c.rest_state();
    assert!(
        c.step(&mut state, &c.rest()[1..], DT, &ok).is_err(),
        "a skinned pose per vertex"
    );
    assert!(
        c.step(&mut state, c.rest(), 0.0, &ok).is_err(),
        "a positive step"
    );
}
