//! The CPU reference solver (M8 8.8a, ADR-0182): XPBD with small steps (many substeps, one
//! iteration each) over stretch, bending, tethers and max distance, checked against Jolt's soft
//! body on a hanging sheet.

mod common;

use common::{N, level_sheet, sheet};
use concordia_cloth::{Cloth, ClothState, SolverSettings, TetherMode};
use concordia_core::math::Vec3;
use concordia_physics::SoftReference;

const DT: f32 = 1.0 / 60.0;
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
    // Settled: by 600 ticks the shape has stopped creeping (8.8b: in colour order it still moves
    // a few micrometres at 300, while its kinetic energy is already near zero).
    let mut state = run(&c, 600, &settings);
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
    let settings = stiff();
    let (c, max_distance) = common::cape_cloth(&settings);
    let mut state = c.rest_state();
    for tick in 0..120 {
        let skinned = common::walking(c.rest(), tick, DT);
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

/// A closed box 0.14 × 0.43 × 0.14 m (the fixture mannequin's thigh), its top at y = 0.95:
/// corners 0–3 on top, 4–7 below them; 12 triangles.
fn closed_box() -> (Vec<Vec3>, Vec<[u32; 3]>) {
    let (lo, hi) = (Vec3::new(0.03, 0.52, -0.07), Vec3::new(0.17, 0.95, 0.07));
    let corner = |x: f32, y: f32, z: f32| Vec3::new(x, y, z);
    let mut positions = Vec::new();
    for y in [hi.y, lo.y] {
        positions.extend([
            corner(lo.x, y, lo.z),
            corner(hi.x, y, lo.z),
            corner(hi.x, y, hi.z),
            corner(lo.x, y, hi.z),
        ]);
    }
    let quads = [
        [0, 1, 2, 3],
        [7, 6, 5, 4],
        [0, 4, 5, 1],
        [1, 5, 6, 2],
        [2, 6, 7, 3],
        [3, 7, 4, 0],
    ];
    let faces = quads
        .iter()
        .flat_map(|&[a, b, c, d]| [[a, b, c], [a, c, d]])
        .collect();
    (positions, faces)
}

/// How far the box's farthest vertex has moved after `ticks` with `pinned` corners skinned.
fn box_swing(pinned: &[usize], ticks: u32) -> f32 {
    let settings = SolverSettings::default();
    let (positions, faces) = closed_box();
    let inv_masses: Vec<f32> = (0..positions.len())
        .map(|v| if pinned.contains(&v) { 0.0 } else { 100.0 })
        .collect();
    let c = Cloth::from_sheet(
        &positions,
        &faces,
        &inv_masses,
        &settings,
        Some(TetherMode::Geodesic),
    )
    .unwrap();
    let mut state = c.rest_state();
    for _ in 0..ticks {
        c.step(&mut state, &positions, DT, &settings).unwrap();
    }
    state
        .positions
        .iter()
        .zip(&positions)
        .map(|(p, q)| p.distance(*q))
        .fold(0.0, f32::max)
}

/// A closed mesh is rigid under inextensible links: hung from its top face's diagonal (which
/// passes over its centre) a box is balanced and stays put, as the garment-paint e2e's mirrored
/// stroke pins the mannequin's thighs; hung from one corner it swings. Garments that should drape
/// need an open mesh or a pin off the balance line.
#[test]
fn a_closed_box_hangs_still_from_its_diagonal_and_swings_from_a_corner() {
    let balanced = box_swing(&[0, 2], 120);
    assert!(balanced < 0.002, "balanced on its diagonal: {balanced} m");
    let swung = box_swing(&[0], 120);
    assert!(swung > 0.01, "hung from a corner it swings: {swung} m");
}
