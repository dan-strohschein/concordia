//! The GPU solver (M8 8.8b, ADR-0183): the CPU reference's math in coloured compute passes. It
//! matches the CPU within a tolerance and, in its deterministic mode (fixed colours, fixed
//! dispatch sizes, no float atomics), repeats bit for bit on one device.

mod common;

use concordia_cloth::{
    Backend, Cloth, ClothState, Primitive, Push, SolverSettings, Surroundings, TetherMode, Wind,
};
use concordia_core::math::{Quat, Vec3};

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
fn run_from(backend: &Backend, case: &Case, state: ClothState, ticks: u32) -> Vec<ClothState> {
    let world = World {
        case,
        around: |_, _| Surroundings::default(),
        settings: settings(),
    };
    run_in(backend, &world, state, ticks)
}

/// A case among surroundings (8.9): what is around the cloth at each tick, given its rest pose.
struct World<'a> {
    case: &'a Case,
    around: fn(&[Vec3], u32) -> Surroundings,
    settings: SolverSettings,
}

/// Every tick's state, `ticks` ticks of `world` on `backend` from `state`.
fn run_in(backend: &Backend, world: &World, mut state: ClothState, ticks: u32) -> Vec<ClothState> {
    let case = world.case;
    let sim = backend.prepare(case.cloth.clone()).unwrap();
    assert_eq!(sim.on_gpu(), matches!(backend, Backend::Gpu(_)));
    (0..ticks)
        .map(|tick| {
            let skinned = (case.skin)(case.cloth.rest(), tick);
            let around = (world.around)(case.cloth.rest(), tick);
            sim.step_in(&mut state, &skinned, DT, &world.settings, &around)
                .unwrap();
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
        let gpu_run = run(&gpu, &case, 300);
        let chaos_run = run_from(&Backend::Cpu, &case, nudged(&case.cloth), 300);
        within_tolerance(case.name, &case.cloth, &cpu_run, &gpu_run, &chaos_run);
    }
}

/// Asserts the GPU run stays within the bound of the CPU run: 1 mm, or [`CHAOS`] times how far
/// the CPU nudged by one ulp drifts from itself, whichever is larger (8.8b).
fn within_tolerance(
    name: &str,
    cloth: &Cloth,
    cpu_run: &[ClothState],
    gpu_run: &[ClothState],
    chaos_run: &[ClothState],
) {
    {
        let gpu_gaps = gaps(cpu_run, gpu_run);
        let chaos = gaps(cpu_run, chaos_run);
        let moved = travel(cloth, cpu_run.last().unwrap());
        assert!(moved > 0.1, "{name}: the cloth moves ({moved} m)");
        let (mut gpu_worst, mut chaos_worst, mut ratio) = (0.0f32, 0.0f32, 0.0f32);
        for (tick, (&g, &c)) in gpu_gaps.iter().zip(&chaos).enumerate() {
            gpu_worst = gpu_worst.max(g);
            chaos_worst = chaos_worst.max(c);
            let bound = TOLERANCE.max(CHAOS * chaos_worst);
            ratio = ratio.max(gpu_worst / bound);
            assert!(
                gpu_worst <= bound,
                "{name}: tick {tick}: the GPU is {gpu_worst} m from the CPU (bound {bound} m; \
                 a one-ulp nudge moves the CPU {chaos_worst} m)"
            );
        }
        let first_second = gpu_gaps[..60].iter().copied().fold(0.0, f32::max);
        eprintln!(
            "{name}: GPU vs CPU worst {gpu_worst} m ({first_second} m in the first second); \
             a one-ulp nudge moves the CPU {chaos_worst} m; worst use of the bound {ratio}"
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

/// 8.9's settings: the defaults' collision thickness and friction, plus a wind-blown, pushed sheet.
fn collision_settings() -> SolverSettings {
    SolverSettings {
        friction: 0.4,
        ..settings()
    }
}

/// The level sheet swings down onto a sphere, a tilted box and a floor, in wind, pushed away from
/// a point; the cape on its walking wearer is held off a tapered capsule (a body proxy) that
/// walks with it.
fn surrounded<'a>(cases: &'a [Case]) -> Vec<World<'a>> {
    vec![
        World {
            case: &cases[0],
            around: |rest, _| {
                let tilt = Quat::from_rotation_z(0.4) * Quat::from_rotation_x(0.3);
                let box_planes = [
                    Vec3::X,
                    Vec3::NEG_X,
                    Vec3::Y,
                    Vec3::NEG_Y,
                    Vec3::Z,
                    Vec3::NEG_Z,
                ]
                .map(|n| {
                    let n = tilt * n;
                    concordia_cloth::Plane::through(Vec3::new(0.2, 4.3, 0.4) + n * 0.15, n).unwrap()
                })
                .to_vec();
                Surroundings {
                    colliders: vec![
                        Primitive::sphere(Vec3::new(0.6, 4.55, 0.5), 0.18).unwrap(),
                        Primitive::convex(box_planes).unwrap(),
                        Primitive::half_space(Vec3::new(0.0, 4.25, 0.0), Vec3::Y).unwrap(),
                    ],
                    wind: Wind {
                        velocity: Vec3::new(1.5, 0.0, 0.5),
                        drag: 0.8,
                    },
                    pushes: rest
                        .iter()
                        .map(|p| Push {
                            force: (*p - Vec3::new(0.5, 5.5, 0.5)).normalize() * 2.0,
                            impulse: Vec3::ZERO,
                        })
                        .collect(),
                    viewer: None,
                }
            },
            settings: collision_settings(),
        },
        World {
            case: &cases[1],
            around: |_, tick| {
                let t = tick as f32 * DT;
                let walk = |p: Vec3| Quat::from_rotation_y(t) * p + Vec3::new(t, 0.0, 0.0);
                let (a, b) = (Vec3::new(0.5, -0.2, -0.04), Vec3::new(0.5, -0.9, -0.02));
                Surroundings {
                    colliders: vec![
                        Primitive::tapered_capsule(walk(a), walk(b), 0.06, 0.045).unwrap(),
                    ],
                    ..Surroundings::default()
                }
            },
            settings: collision_settings(),
        },
    ]
}

#[test]
fn gpu_matches_cpu_among_colliders_wind_and_pushes() {
    let Some(gpu) = common::gpu() else { return };
    let cases = cases();
    for world in surrounded(&cases) {
        let cloth = &world.case.cloth;
        let cpu_run = run_in(&Backend::Cpu, &world, cloth.rest_state(), 300);
        let gpu_run = run_in(&gpu, &world, cloth.rest_state(), 300);
        let chaos_run = run_in(&Backend::Cpu, &world, nudged(cloth), 300);
        let plain = run(&Backend::Cpu, world.case, 300);
        let differs = gaps(&cpu_run, &plain).into_iter().fold(0.0, f32::max);
        assert!(
            differs > 0.02,
            "{}: the surroundings matter ({differs} m)",
            world.case.name
        );
        within_tolerance(world.case.name, cloth, &cpu_run, &gpu_run, &chaos_run);
    }
}

#[test]
fn gpu_honours_teleport_and_lod() {
    let Some(gpu) = common::gpu() else { return };
    let cases = cases();
    let world = World {
        case: &cases[1],
        around: |_, tick| Surroundings {
            viewer: Some(match tick < 20 {
                true => Vec3::new(50.0, 0.0, 0.0),
                false => Vec3::ZERO,
            }),
            ..Surroundings::default()
        },
        settings: SolverSettings {
            lod_distance: Some(10.0),
            ..settings()
        },
    };
    let jumped = Case {
        name: "cape, teleported",
        cloth: cases[1].cloth.clone(),
        skin: |rest, tick| {
            let jump = if tick >= 40 {
                Vec3::new(80.0, 0.0, 0.0)
            } else {
                Vec3::ZERO
            };
            common::walking(rest, tick, DT)
                .into_iter()
                .map(|p| p + jump)
                .collect()
        },
    };
    let world = World {
        case: &jumped,
        ..world
    };
    let cloth = &jumped.cloth;
    let gpu_run = run_in(&gpu, &world, cloth.rest_state(), 120);
    for (tick, state) in gpu_run.iter().enumerate().take(20) {
        let skinned = (jumped.skin)(cloth.rest(), tick as u32);
        assert_eq!(
            state.positions, skinned,
            "tick {tick}: beyond 10 m the GPU only skins"
        );
    }
    let speed = gpu_run[40]
        .velocities
        .iter()
        .map(|v| v.length())
        .fold(0.0, f32::max);
    assert!(
        speed < 1.0,
        "the teleport leaves the cloth still ({speed} m/s)"
    );
    let cpu_run = run_in(&Backend::Cpu, &world, cloth.rest_state(), 120);
    // LOD and the teleport both reset the cloth, erasing a nudge: nudge again after each.
    let chaos_run = run_nudged(&world, &[20, 40], 120);
    within_tolerance(jumped.name, cloth, &cpu_run, &gpu_run, &chaos_run);
}

/// [`run_in`] on the CPU, every free vertex nudged one ulp along x after the steps of `ticks`.
fn run_nudged(world: &World, ticks: &[u32], count: u32) -> Vec<ClothState> {
    let cloth = &world.case.cloth;
    let mut state = cloth.rest_state();
    (0..count)
        .map(|tick| {
            let skinned = (world.case.skin)(cloth.rest(), tick);
            let around = (world.around)(cloth.rest(), tick);
            cloth
                .step_in(&mut state, &skinned, DT, &world.settings, &around)
                .unwrap();
            if ticks.contains(&tick) {
                for (p, w) in state.positions.iter_mut().zip(cloth.inv_masses()) {
                    if *w > 0.0 {
                        p.x = p.x.next_up();
                    }
                }
            }
            state.clone()
        })
        .collect()
}

#[test]
fn gpu_refuses_self_collision_for_now() {
    let Some(gpu) = common::gpu() else { return };
    let case = &cases()[0];
    let sim = gpu.prepare(case.cloth.clone()).unwrap();
    let mut state = case.cloth.rest_state();
    let settings = SolverSettings {
        self_collision: Some(0.01),
        ..settings()
    };
    let refused = sim.step(&mut state, case.cloth.rest(), DT, &settings);
    let message = refused.unwrap_err().to_string();
    assert!(message.contains("self-collision"), "{message}");
    assert_eq!(state, case.cloth.rest_state(), "nothing changed");
}

/// Each GPU step is timed on the GPU (`Device::submit_timed`), so play can report the solver's
/// cost per garment (8.11c); the CPU reference reports none.
#[test]
fn gpu_steps_report_their_gpu_time() {
    let Some(gpu) = common::gpu() else { return };
    let case = &cases()[1];
    for (backend, on_gpu) in [(&gpu, true), (&Backend::Cpu, false)] {
        let sim = backend.prepare(case.cloth.clone()).unwrap();
        assert_eq!(sim.gpu_ms(), None, "nothing measured before a step");
        let mut state = case.cloth.rest_state();
        let skinned = (case.skin)(case.cloth.rest(), 1);
        sim.step(&mut state, &skinned, DT, &settings()).unwrap();
        match on_gpu {
            true => {
                let ms = sim.gpu_ms().expect("a timed GPU step");
                assert!(ms > 0.0 && ms < 1000.0, "{ms} ms");
            }
            false => assert_eq!(sim.gpu_ms(), None, "the CPU has no GPU time"),
        }
    }
}

/// Gravity partly along -z, behind the cape's skin (its normal is +z), so the backstop holds.
fn painted_settings() -> SolverSettings {
    SolverSettings {
        gravity: Vec3::new(0.0, -9.81, -6.0),
        loose_compliance: 1e-2,
        ..settings()
    }
}

#[test]
fn gpu_matches_cpu_with_painted_backstop_stiffness_and_damping() {
    let Some(gpu) = common::gpu() else { return };
    let case = Case {
        name: "painted cape",
        cloth: common::painted_cape(&painted_settings()),
        skin: |rest, tick| common::walking(rest, tick, DT),
    };
    let world = World {
        case: &case,
        around: |_, _| Surroundings::default(),
        settings: painted_settings(),
    };
    let cpu_run = run_in(&Backend::Cpu, &world, case.cloth.rest_state(), 300);
    let gpu_run = run_in(&gpu, &world, case.cloth.rest_state(), 300);
    let chaos_run = run_in(&Backend::Cpu, &world, nudged(&case.cloth), 300);
    within_tolerance(case.name, &case.cloth, &cpu_run, &gpu_run, &chaos_run);
    // The painted maps are in force: unpainted, the same cape ends elsewhere.
    let plain = Case {
        name: "plain cape",
        cloth: common::cape_cloth(&painted_settings()).0,
        skin: case.skin,
    };
    let plain_world = World {
        case: &plain,
        ..world
    };
    let unpainted = run_in(&Backend::Cpu, &plain_world, plain.cloth.rest_state(), 300);
    let apart = gaps(&cpu_run, &unpainted).into_iter().fold(0.0, f32::max);
    assert!(apart > 0.01, "the maps change the drape ({apart} m)");
}
