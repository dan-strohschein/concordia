//! The GPU solver (M8 8.8b, ADR-0183): the CPU reference's math in coloured compute passes. It
//! matches the CPU within a tolerance and, in its deterministic mode (fixed colours, fixed
//! dispatch sizes, no float atomics), repeats bit for bit on one device.

mod common;

use concordia_cloth::{Backend, Cloth, ClothState, SolverSettings, TetherMode};
use concordia_core::math::Vec3;

const DT: f32 = 1.0 / 60.0;

/// GPU vs CPU, per vertex. Both run the same operations in the same order (colour by colour), so
/// they differ only by rounding: Metal compiles with fast math (approximate division and square
/// root, fused multiply-adds), an ulp or so per operation. 1 mm is far below what anyone sees on a
/// garment and far above that rounding, so a wrong order, a missed constraint or a race shows.
const TOLERANCE: f32 = 1e-3;
/// Moving cloth amplifies rounding: the CPU nudged by one ulp drifts from itself by centimetres
/// within seconds. Past [`TOLERANCE`], the GPU may differ by at most this many times as much.
const CHAOS: f32 = 4.0;

fn settings() -> SolverSettings {
    SolverSettings {
        substeps: 8,
        stretch_compliance: 0.0,
        bend_compliance: Some(1e-3),
        ..SolverSettings::default()
    }
}

/// A case: a cloth, and its skinned pose at each tick.
struct Case {
    name: &'static str,
    cloth: Cloth,
    skin: fn(&[Vec3], u32) -> Vec<Vec3>,
}

/// The level sheet swinging down from its pinned row, and the cape on a turning, walking wearer.
fn cases() -> Vec<Case> {
    let s = common::level_sheet();
    let sheet = Cloth::from_sheet(
        &s.positions,
        &s.faces,
        &s.inv_masses,
        &settings(),
        Some(TetherMode::Euclidean),
    )
    .unwrap();
    vec![
        Case {
            name: "sheet",
            cloth: sheet,
            skin: |rest, _| rest.to_vec(),
        },
        Case {
            name: "cape",
            cloth: common::cape_cloth(&settings()).0,
            skin: |rest, tick| common::walking(rest, tick, DT),
        },
    ]
}

/// Every tick's state, `ticks` ticks of `case` on `backend`.
fn run(backend: &Backend, case: &Case, ticks: u32) -> Vec<ClothState> {
    run_from(backend, case, case.cloth.rest_state(), ticks)
}

/// [`run`] from `state`.
fn run_from(backend: &Backend, case: &Case, mut state: ClothState, ticks: u32) -> Vec<ClothState> {
    let sim = backend.prepare(case.cloth.clone()).unwrap();
    assert_eq!(sim.on_gpu(), matches!(backend, Backend::Gpu(_)));
    (0..ticks)
        .map(|tick| {
            let skinned = (case.skin)(case.cloth.rest(), tick);
            sim.step(&mut state, &skinned, DT, &settings()).unwrap();
            state.clone()
        })
        .collect()
}

/// The furthest any vertex is from where it started.
fn travel(cloth: &Cloth, state: &ClothState) -> f32 {
    state
        .positions
        .iter()
        .zip(cloth.rest())
        .map(|(a, b)| a.distance(*b))
        .fold(0.0, f32::max)
}

/// The rest state with every free vertex one ulp along x.
fn nudged(cloth: &Cloth) -> ClothState {
    let mut state = cloth.rest_state();
    for (p, w) in state.positions.iter_mut().zip(cloth.inv_masses()) {
        if *w > 0.0 {
            p.x = p.x.next_up();
        }
    }
    state
}

/// The furthest apart two runs' vertices are at each tick.
fn gaps(a: &[ClothState], b: &[ClothState]) -> Vec<f32> {
    a.iter()
        .zip(b)
        .map(|(a, b)| {
            a.positions
                .iter()
                .zip(&b.positions)
                .map(|(p, q)| p.distance(*q))
                .fold(0.0, f32::max)
        })
        .collect()
}

#[test]
fn gpu_matches_cpu_reference_within_tolerance() {
    let Some(gpu) = common::gpu() else { return };
    for case in cases() {
        let cpu_run = run(&Backend::Cpu, &case, 300);
        let gpu_gaps = gaps(&cpu_run, &run(&gpu, &case, 300));
        let chaos = gaps(
            &cpu_run,
            &run_from(&Backend::Cpu, &case, nudged(&case.cloth), 300),
        );
        let moved = travel(&case.cloth, cpu_run.last().unwrap());
        assert!(moved > 0.1, "{}: the cloth moves ({moved} m)", case.name);
        let (mut gpu_worst, mut chaos_worst, mut ratio) = (0.0f32, 0.0f32, 0.0f32);
        for (tick, (&g, &c)) in gpu_gaps.iter().zip(&chaos).enumerate() {
            gpu_worst = gpu_worst.max(g);
            chaos_worst = chaos_worst.max(c);
            let bound = TOLERANCE.max(CHAOS * chaos_worst);
            ratio = ratio.max(gpu_worst / bound);
            assert!(
                gpu_worst <= bound,
                "{}: tick {tick}: the GPU is {gpu_worst} m from the CPU (bound {bound} m; \
                 a one-ulp nudge moves the CPU {chaos_worst} m)",
                case.name
            );
        }
        let first_second = gpu_gaps[..60].iter().copied().fold(0.0, f32::max);
        eprintln!(
            "{}: GPU vs CPU worst {gpu_worst} m ({first_second} m in the first second); \
             a one-ulp nudge moves the CPU {chaos_worst} m; worst use of the bound {ratio}",
            case.name
        );
    }
}

/// The exact bits of every position and velocity.
fn bits(state: &ClothState) -> Vec<[u32; 3]> {
    state
        .positions
        .iter()
        .chain(&state.velocities)
        .map(|p| p.to_array().map(f32::to_bits))
        .collect()
}

#[test]
fn deterministic_mode_is_bitwise_repeatable_on_one_device() {
    let Some(gpu) = common::gpu() else { return };
    for case in cases() {
        let first = run(&gpu, &case, 120);
        let second = run(&gpu, &case, 120);
        let moved = travel(&case.cloth, first.last().unwrap());
        assert!(moved > 0.1, "{}: the cloth moves ({moved} m)", case.name);
        for (tick, (a, b)) in first.iter().zip(&second).enumerate() {
            assert!(
                bits(a) == bits(b),
                "{}: tick {tick} differs between two runs",
                case.name
            );
        }
    }
}
