//! The CPU reference simulator (M11 11.6a): `reference::simulate` and the shared spawn rules in
//! `sim`, the oracle the GPU passes are checked against.

use std::collections::{BTreeMap, BTreeSet};

use concordia_sparx::engine::{EffectDuration, effect_duration, fixed_seed};
use concordia_sparx::format::{Effect, ParamValue, SpawnRule, Value};
use concordia_sparx::reference::random::{RandomKey, sparx_argument_random};
use concordia_sparx::reference::{ReferenceRun, ReferenceSim, simulate};
use concordia_sparx::sim::{SimError, SpawnInputs, StepWindow, instance_params, spawn_count};
use proptest::prelude::*;

/// One emitter `e` with `capacity`, spawn rules and stacks, as `.vfx.ron` text.
fn effect(capacity: u32, spawn: &str, spawn_stack: &str, update_stack: &str) -> Effect {
    effect_with_params("{}", capacity, spawn, spawn_stack, update_stack)
}

fn effect_with_params(
    params: &str,
    capacity: u32,
    spawn: &str,
    spawn_stack: &str,
    update_stack: &str,
) -> Effect {
    let text = format!(
        r#"Effect(version: 1, params: {params}, emitters: {{ "e": (capacity: {capacity},
           bounds: (min: (-1.0, -1.0, -1.0), max: (1.0, 1.0, 1.0)), spawn: [{spawn}],
           spawn_stack: [{spawn_stack}], update_stack: [{update_stack}]) }})"#
    );
    concordia_sparx::read_effect_with(&text, &concordia_sparx::NoAssetModules)
        .unwrap_or_else(|e| panic!("{e:?}\n{text}"))
}

fn module(name: &str, args: &str) -> String {
    format!(r#"(module: "builtin:vfx-module/{name}", args: {{ {args} }})"#)
}

fn f1(v: &Value) -> f32 {
    match v {
        Value::F32(x) => *x,
        other => panic!("{other:?}"),
    }
}

fn f3(v: &Value) -> [f32; 3] {
    match v {
        Value::Float3(x) => *x,
        other => panic!("{other:?}"),
    }
}

fn run(ticks: u32, dt: f32) -> ReferenceRun {
    ReferenceRun {
        dt,
        ..ReferenceRun::new(ticks)
    }
}

#[test]
fn reference_steps_particles_like_the_generated_glue() {
    // Age before the stack, the stack (gravity changes velocity), then position += velocity * dt.
    let e = effect(
        4,
        "Burst(at: 0.0, count: 1)",
        &module("spawn_point", "\"location\": Lit(Float3((1.0, 2.0, 3.0)))"),
        &module(
            "gravity",
            "\"acceleration\": Lit(Float3((0.0, -10.0, 0.0)))",
        ),
    );
    let dt = 0.1f32;
    let set = simulate(&e, &run(3, dt)).unwrap();
    let p = &set.emitters["e"].particles[0];
    let (mut age, mut vy, mut y) = (0.0f32, 0.0f32, 2.0f32);
    for _ in 0..3 {
        age += dt;
        vy += -10.0 * dt;
        y += vy * dt;
    }
    assert_eq!(f1(&p.attributes["age"]), age);
    assert_eq!(f3(&p.attributes["velocity"]), [0.0, vy, 0.0]);
    assert_eq!(f3(&p.attributes["position"]), [1.0, y, 3.0]);
    assert_eq!(p.id(), 0);
    assert_eq!(p.slot, 0);
}

#[test]
fn spawned_particles_update_on_their_spawn_tick() {
    let e = effect(4, "Burst(at: 0.0, count: 2)", "", "");
    let set = simulate(&e, &run(1, 0.25)).unwrap();
    let ages: Vec<f32> = set.emitters["e"]
        .particles
        .iter()
        .map(|p| f1(&p.attributes["age"]))
        .collect();
    assert_eq!(ages, vec![0.25, 0.25]);
}

#[test]
fn spawns_beyond_capacity_are_dropped_and_counted() {
    let e = effect(4, "Burst(at: 0.0, count: 10)", "", "");
    let c = simulate(&e, &run(2, 0.1)).unwrap().emitters["e"].counters;
    assert_eq!(
        (c.alive, c.dead, c.spawned, c.killed, c.dropped),
        (4, 0, 4, 0, 6)
    );
}

#[test]
fn ids_count_spawns_and_wrap_keeping_their_random_draws() {
    let e = effect(
        8,
        "Burst(at: 0.0, count: 5)",
        &module(
            "spawn_point",
            "\"location\": Random(min: Float3((0.0, 0.0, 0.0)), max: Float3((1.0, 1.0, 1.0)))",
        ),
        "",
    );
    let r = ReferenceRun {
        first_id: u32::MAX - 2,
        seed: 7,
        ..run(1, 0.1)
    };
    let set = simulate(&e, &r).unwrap();
    let particles = &set.emitters["e"].particles;
    let ids: Vec<u32> = particles.iter().map(|p| p.id()).collect();
    assert_eq!(ids, vec![u32::MAX - 2, u32::MAX - 1, u32::MAX, 0, 1]);
    assert_eq!(set.emitters["e"].counters.spawned, 2);
    for p in particles {
        let key = RandomKey {
            instance_seed: fixed_seed(7, "e"),
            id: p.id(),
            module: 0,
            tick: 0,
        };
        // `location` is spawn_point's only parameter (ordinal 0): streams 0, 1, 2.
        let x = sparx_argument_random(&key, 0);
        assert_eq!(f3(&p.attributes["position"])[0], x, "id {}", p.id());
    }
    let xs: BTreeSet<u32> = particles
        .iter()
        .map(|p| f3(&p.attributes["position"])[0].to_bits())
        .collect();
    assert_eq!(xs.len(), 5, "every id draws its own value across the wrap");
}

#[test]
fn random_arguments_are_drawn_once_per_particle() {
    let e = effect(
        4,
        "Burst(at: 0.0, count: 2)",
        "",
        &module(
            "gravity",
            "\"acceleration\": Random(min: Float3((0.0, -20.0, 0.0)), max: Float3((0.0, -1.0, 0.0)))",
        ),
    );
    let mut sim = ReferenceSim::new(&e, &run(0, 0.5)).unwrap();
    let mut velocities = Vec::new();
    for _ in 0..4 {
        sim.step(&BTreeMap::new()).unwrap();
        let set = sim.particles();
        velocities.push(
            set.emitters["e"]
                .particles
                .iter()
                .map(|p| f3(&p.attributes["velocity"])[1])
                .collect::<Vec<_>>(),
        );
    }
    for particle in 0..2 {
        let first = velocities[0][particle];
        for (tick, v) in velocities.iter().enumerate() {
            assert_eq!(v[particle], first * (tick + 1) as f32, "tick {tick}");
        }
    }
    assert_ne!(
        velocities[0][0], velocities[0][1],
        "two particles draw apart"
    );
}

#[test]
fn kills_return_slots_to_the_dead_list_and_are_counted() {
    let e = effect(
        4,
        "Burst(at: 0.0, count: 4), Burst(at: 0.45, count: 1)",
        &module(
            "init_lifetime",
            "\"shortest\": Lit(F32(0.3)), \"longest\": Lit(F32(0.3))",
        ),
        &module("kill_by_age", ""),
    );
    let mut sim = ReferenceSim::new(&e, &run(0, 0.1)).unwrap();
    for _ in 0..3 {
        sim.step(&BTreeMap::new()).unwrap();
    }
    let set = sim.particles();
    let em = &set.emitters["e"];
    assert_eq!(em.counters.alive, 0, "age reaches 0.3 on the third step");
    assert_eq!(em.counters.killed, 4);
    // Kills go on the dead stack in alive-list order, so the next spawn takes the last killed.
    assert_eq!(em.dead, vec![0, 1, 2, 3]);
    sim.step(&BTreeMap::new()).unwrap();
    sim.step(&BTreeMap::new()).unwrap();
    let set = sim.particles();
    assert_eq!(set.emitters["e"].particles[0].slot, 3);
    assert_eq!(set.emitters["e"].particles[0].id(), 4);
}

#[test]
fn bursts_join_the_rules_on_their_step() {
    let e = effect(16, "", "", "");
    let mut sim = ReferenceSim::new(&e, &run(0, 0.1)).unwrap();
    sim.step(&BTreeMap::from([("e".to_owned(), 3)])).unwrap();
    sim.step(&BTreeMap::new()).unwrap();
    assert_eq!(sim.particles().emitters["e"].counters.alive, 3);
}

#[test]
fn param_arguments_follow_instance_overrides() {
    let e = effect_with_params(
        r#"{ "origin": Float3((1.0, 1.0, 1.0)) }"#,
        4,
        "Burst(at: 0.0, count: 1)",
        &module(
            "spawn_point",
            "\"location\": Param(name: \"origin\", scale: 2.0)",
        ),
        "",
    );
    let at = |r: &ReferenceRun| {
        let set = simulate(&e, r).unwrap();
        f3(&set.emitters["e"].particles[0].attributes["position"])
    };
    assert_eq!(at(&run(1, 0.1)), [2.0, 2.0, 2.0]);
    let overridden = ReferenceRun {
        params: BTreeMap::from([(
            "origin".to_owned(),
            ParamValue::Lit(Value::Float3([0.0, 3.0, 0.0])),
        )]),
        ..run(1, 0.1)
    };
    assert_eq!(at(&overridden), [0.0, 6.0, 0.0]);
}

#[test]
fn two_reference_runs_are_identical_and_stepping_matches_simulate() {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/codegen/campfire.vfx.ron"
    ))
    .unwrap();
    // Structurally valid (its `rotate` reads an unwritten `rotation`, which starts at zero).
    let e = concordia_sparx::read_effect(&text).unwrap();
    let r = ReferenceRun {
        seed: 99,
        ..ReferenceRun::new(120)
    };
    let a = simulate(&e, &r).unwrap();
    assert_eq!(a, simulate(&e, &r).unwrap());
    let mut sim = ReferenceSim::new(&e, &r).unwrap();
    for _ in 0..120 {
        sim.step(&BTreeMap::new()).unwrap();
    }
    assert_eq!(sim.particles(), a);
    assert!(a.emitters["flames"].counters.alive > 0);
    assert!(a.emitters["embers"].counters.spawned == 40);
}

#[test]
fn project_modules_are_refused_not_guessed() {
    let text = r#"Effect(version: 1, emitters: { "e": (capacity: 4,
        bounds: (min: (-1.0, -1.0, -1.0), max: (1.0, 1.0, 1.0)),
        update_stack: [(module: "asset:somewhere")]) })"#;
    let e = concordia_sparx::read_effect(text).unwrap();
    assert!(simulate(&e, &ReferenceRun::new(1)).is_err());
}

#[test]
fn puff_dies_out_by_its_computed_duration() {
    // 11.5's rule: every particle is dead once the step reaching `effect_duration` has run.
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/puff.vfx.ron"
    ))
    .unwrap();
    let puff = concordia_sparx::read_effect_with(&text, &concordia_sparx::NoAssetModules).unwrap();
    let EffectDuration::Finite(duration) = effect_duration(&puff, &BTreeMap::new()).unwrap() else {
        panic!("puff is finite");
    };
    for (dt, seed) in [(1.0 / 60.0, 1), (1.0 / 30.0, 2), (0.013, 3), (0.1, 4)] {
        let mut sim = ReferenceSim::new(&puff, &ReferenceRun { seed, ..run(0, dt) }).unwrap();
        let mut last_alive = 0.0;
        while sim.time() < duration {
            sim.step(&BTreeMap::new()).unwrap();
            if sim.particles().emitters["puff"].counters.alive > 0 {
                last_alive = sim.time();
            }
        }
        let counters = sim.particles().emitters["puff"].counters;
        assert_eq!(counters.alive, 0, "dt {dt}: alive at {}", sim.time());
        assert_eq!(counters.spawned, 48);
        assert!(last_alive > 1.2, "dt {dt}: the last died at {last_alive}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]
    #[test]
    fn reference_alive_plus_dead_is_capacity_and_no_slot_is_listed_twice(
        capacity in 1u32..64,
        rate in 0.0f32..400.0,
        lifetime in 0.01f32..1.0,
        ticks in 1u32..90,
    ) {
        let e = effect(
            capacity,
            &format!("Rate(per_second: Lit(F32({rate:?})))"),
            &module("init_lifetime", &format!("\"shortest\": Lit(F32({:?})), \"longest\": Lit(F32({lifetime:?}))", lifetime * 0.5)),
            &module("kill_by_age", ""),
        );
        let mut sim = ReferenceSim::new(&e, &run(0, 1.0 / 60.0)).unwrap();
        for _ in 0..ticks {
            sim.step(&BTreeMap::new()).unwrap();
            let set = sim.particles();
            let em = &set.emitters["e"];
            prop_assert_eq!(em.counters.alive + em.counters.dead, capacity);
            let mut slots: Vec<u32> = em.particles.iter().map(|p| p.slot).chain(em.dead.iter().copied()).collect();
            slots.sort_unstable();
            prop_assert_eq!(slots, (0..capacity).collect::<Vec<_>>());
            prop_assert_eq!(em.counters.spawned, em.counters.alive + em.counters.killed);
        }
    }
}

#[test]
fn rate_spawns_floor_of_rate_times_time_inside_the_duration() {
    let e = effect(64, "Rate(per_second: Lit(F32(30.0)))", "", "");
    let mut emitter = e.emitters["e"].clone();
    emitter.duration = Some(1.0);
    let dt = 1.0 / 60.0;
    let mut t = 0.0f64;
    let mut counts = Vec::new();
    for _ in 0..120 {
        let window = StepWindow {
            start: t,
            end: t + f64::from(dt as f32),
        };
        counts.push(
            spawn_count(
                &emitter,
                &SpawnInputs {
                    window,
                    ..SpawnInputs::default()
                },
            )
            .unwrap(),
        );
        t = window.end;
    }
    assert_eq!(counts.iter().sum::<u32>(), 30, "30/s for the 1 s window");
    assert!(counts[..60].iter().all(|&c| c <= 1));
    assert!(counts[61..].iter().all(|&c| c == 0));
}

#[test]
fn bursts_fire_once_on_the_step_holding_their_time() {
    let mut emitter = effect(64, "Burst(at: 0.5, count: 7)", "", "").emitters["e"].clone();
    let count = |start: f64, end: f64, emitter: &concordia_sparx::Emitter| {
        spawn_count(
            emitter,
            &SpawnInputs {
                window: StepWindow { start, end },
                ..SpawnInputs::default()
            },
        )
        .unwrap()
    };
    assert_eq!(count(0.4, 0.5, &emitter), 0);
    assert_eq!(count(0.5, 0.6, &emitter), 7);
    assert_eq!(count(0.45, 0.55, &emitter), 7);
    emitter.duration = Some(0.25);
    assert_eq!(count(0.5, 0.6, &emitter), 0, "after the emitter's duration");
}

/// M21 21.22: a delay shifts every rule; times and the duration count from it.
#[test]
fn a_delay_holds_every_rule_back_and_shifts_their_times() {
    let mut emitter = effect(
        64,
        "Burst(at: 0.0, count: 3), Rate(per_second: Lit(F32(10.0)))",
        "",
        "",
    )
    .emitters["e"]
        .clone();
    emitter.delay = Some(0.5);
    emitter.duration = Some(1.0);
    let count = |start: f64, end: f64| {
        spawn_count(
            &emitter,
            &SpawnInputs {
                window: StepWindow { start, end },
                ..SpawnInputs::default()
            },
        )
        .unwrap()
    };
    assert_eq!(count(0.0, 0.5), 0, "nothing before the delay");
    assert_eq!(count(0.5, 0.55), 3, "the burst at its shifted time");
    assert_eq!(
        count(0.55, 1.0),
        5,
        "the rate counts from the delay: floor(10 × 0.5)"
    );
    assert_eq!(count(0.5, 1.5), 3 + 10, "a duration of 1 s from the delay");
    assert_eq!(count(1.5, 3.0), 0, "after the shifted duration");
    let mut distance = emitter.clone();
    distance.spawn = vec![SpawnRule::PerDistance {
        per_metre: ParamValue::Lit(Value::F32(4.0)),
    }];
    let moved = |start: f64, end: f64| SpawnInputs {
        window: StepWindow { start, end },
        travelled: StepWindow {
            start: 0.0,
            end: 1.0,
        },
        ..SpawnInputs::default()
    };
    assert_eq!(spawn_count(&distance, &moved(0.0, 0.1)), Ok(0), "held back");
    assert_eq!(spawn_count(&distance, &moved(0.5, 0.6)), Ok(4), "started");
}

#[test]
fn per_distance_spawns_by_metres_travelled() {
    let mut emitter = effect(64, "", "", "").emitters["e"].clone();
    emitter.spawn = vec![SpawnRule::PerDistance {
        per_metre: ParamValue::Lit(Value::F32(4.0)),
    }];
    let inputs = SpawnInputs {
        window: StepWindow {
            start: 0.0,
            end: 0.1,
        },
        travelled: StepWindow {
            start: 0.9,
            end: 2.0,
        },
        ..SpawnInputs::default()
    };
    assert_eq!(spawn_count(&emitter, &inputs), Ok(8 - 3));
}

#[test]
fn rates_from_parameters_and_random_draws() {
    let e = effect_with_params(
        r#"{ "intensity": F32(2.0) }"#,
        64,
        "Rate(per_second: Param(name: \"intensity\", scale: 10.0)), Rate(per_second: Random(min: F32(10.0), max: F32(20.0)))",
        "",
        "",
    );
    let params = instance_params(&e, &BTreeMap::new()).unwrap();
    let inputs = |seed| SpawnInputs {
        params: Some(&params),
        instance_seed: seed,
        window: StepWindow {
            start: 0.0,
            end: 1.0,
        },
        travelled: StepWindow::default(),
    };
    let n = spawn_count(&e.emitters["e"], &inputs(5)).unwrap();
    assert!((30..=40).contains(&n), "{n}");
    assert_eq!(n, spawn_count(&e.emitters["e"], &inputs(5)).unwrap());
}

#[test]
fn instance_params_take_literal_overrides_of_their_type() {
    let e = effect_with_params(r#"{ "size": F32(1.0) }"#, 4, "", "", "");
    let lit = |v| BTreeMap::from([("size".to_owned(), ParamValue::Lit(v))]);
    assert_eq!(
        instance_params(&e, &lit(Value::F32(3.0))).unwrap()["size"],
        Value::F32(3.0)
    );
    assert!(matches!(
        instance_params(&e, &lit(Value::U32(3))),
        Err(SimError::Override { .. })
    ));
    let unknown = BTreeMap::from([("sise".to_owned(), ParamValue::Lit(Value::F32(1.0)))]);
    assert!(matches!(
        instance_params(&e, &unknown),
        Err(SimError::UnknownParam { .. })
    ));
}

/// 11.10b: the reference gives modules and arguments the data interfaces' CPU mirrors over the
/// run's inputs, and `PerDistance` spawns over the instance's movement each step.
#[test]
fn reference_mirrors_interfaces_and_spawns_over_distance() {
    use concordia_core::math::{Mat4, Vec3};
    use concordia_sparx::interface::InstanceInputs;
    let e = effect(
        64,
        "PerDistance(per_metre: Lit(F32(10.0)))",
        &[
            module(
                "init_lifetime",
                "\"shortest\": Lit(F32(9.0)), \"longest\": Lit(F32(9.0))",
            ),
            module("inherit_velocity", "\"factor\": Lit(F32(0.5))"),
        ]
        .join(", "),
        &module(
            "color_over_life",
            "\"end\": Curve(\"0.0: (1.0, 1.0, 1.0, 1.0), 1.0: (0.0, 0.0, 0.0, 0.0)\")",
        ),
    );
    // 0.05 m a tick along x: velocity 3 m/s, 0.5 particles a tick.
    let run = ReferenceRun {
        instance: InstanceInputs {
            world: Mat4::from_translation(Vec3::new(0.05, 0.0, 0.0)),
            previous_world: Mat4::IDENTITY,
            tick_dt: 1.0 / 60.0,
            ..InstanceInputs::default()
        },
        ..ReferenceRun::new(10)
    };
    let set = simulate(&e, &run).unwrap();
    let e = &set.emitters["e"];
    assert_eq!(e.counters.spawned, 5, "floor(10 × 0.05 × 10)");
    for p in &e.particles {
        let Value::Float3(v) = p.attributes["velocity"] else {
            panic!("velocity");
        };
        assert!((v[0] - 1.5).abs() < 1e-4, "half the entity's 3 m/s: {v:?}");
        let (age, life) = (f1(&p.attributes["age"]), f1(&p.attributes["lifetime"]));
        let Value::Float4(c) = p.attributes["color"] else {
            panic!("color");
        };
        // The curve (white to black over life) sampled at the particle's age, lerped from white.
        assert!(
            c[0] < 1.0 && c[0] > 0.9 - age / life,
            "{c:?} at {age}/{life}"
        );
    }
}

/// `PerDistance` from a moving `World` emitter spaces a trail's points evenly (11.9): an entity
/// moving along x at a changing speed (several points in some steps, none in others) leaves one
/// point every 1/7 m, each at its own metre mark along the movement, not bunched at the step's end.
#[test]
fn per_distance_spawn_spaces_points_evenly() {
    use concordia_core::math::{Mat4, Vec3};
    use concordia_sparx::interface::InstanceInputs;
    let e = effect(
        256,
        "PerDistance(per_metre: Lit(F32(7.0)))",
        &[
            module("spawn_point", ""),
            module(
                "init_lifetime",
                "\"shortest\": Lit(F32(100.0)), \"longest\": Lit(F32(100.0))",
            ),
        ]
        .join(", "),
        "",
    );
    let mut sim = ReferenceSim::new(&e, &ReferenceRun::new(0)).unwrap();
    let speeds = [0.05f32, 0.4, 0.13, 0.0, 0.71, 0.02, 0.3, 0.3, 0.09, 0.5];
    let mut x = 0.0f32;
    for step in 0..40 {
        let from = x;
        x += speeds[step % speeds.len()];
        let at = |x: f32| Mat4::from_translation(Vec3::new(x, 1.0, 0.0));
        sim.set_instance(InstanceInputs {
            world: at(x),
            previous_world: at(from),
            tick_dt: 1.0 / 60.0,
            ..InstanceInputs::default()
        })
        .unwrap();
        sim.step(&BTreeMap::new()).unwrap();
    }
    let set = sim.particles();
    let mut points: Vec<(u32, [f32; 3])> = set.emitters["e"]
        .particles
        .iter()
        .map(|p| (p.id(), f3(&p.attributes["position"])))
        .collect();
    points.sort_by_key(|p| p.0);
    assert_eq!(
        points.len(),
        (x * 7.0).floor() as usize,
        "one point a 1/7 m"
    );
    for (k, (id, p)) in points.iter().enumerate() {
        let expected = (k + 1) as f32 / 7.0;
        assert!(
            (p[0] - expected).abs() < 1e-4 && (p[1] - 1.0).abs() < 1e-6,
            "point {id} at {p:?}, expected x = {expected}"
        );
    }
}

/// M11 11.8b follow-up: a burst whose effect binds `inherit_motion` to parameters (a debris
/// burst's piece velocity) spawns the same particles as a still one, each faster by exactly the
/// body's velocity at its spawn point, `linear + angular × position`: no random draw moves.
#[test]
fn a_burst_inherits_the_motion_its_parameters_pass() {
    let params = r#"{ "linear": Float3((0.0, 0.0, 0.0)), "angular": Float3((0.0, 0.0, 0.0)),
        "blow": Float3((0.0, 1.0, 0.0)) }"#;
    let spawn = [
        module("spawn_sphere", "\"radius\": Lit(F32(0.2))"),
        module(
            "init_velocity_cone",
            "\"direction\": Param(name: \"blow\", scale: 1.0), \"angle\": Lit(F32(1.2))",
        ),
        module(
            "inherit_motion",
            "\"linear\": Param(name: \"linear\", scale: 1.0), \
             \"angular\": Param(name: \"angular\", scale: 1.0)",
        ),
    ]
    .join(", ");
    let e = effect_with_params(params, 64, "", &spawn, "");
    let burst = BTreeMap::from([("e".to_owned(), 40u32)]);
    let first = |overrides: BTreeMap<String, ParamValue>| {
        let run = ReferenceRun {
            params: overrides,
            ..ReferenceRun::new(1)
        };
        let mut sim = ReferenceSim::new(&e, &run).unwrap();
        sim.step(&burst).unwrap();
        sim.particles().emitters["e"].particles.clone()
    };
    let (linear, angular, blow) = ([3.0, -1.0, 0.5], [0.0, 2.0, 0.0], [0.0, 0.0, -1.0]);
    let lit3 = |v: [f32; 3]| ParamValue::Lit(Value::Float3(v));
    let still = first(BTreeMap::from([("blow".to_owned(), lit3(blow))]));
    let moving = first(BTreeMap::from([
        ("blow".to_owned(), lit3(blow)),
        ("linear".to_owned(), lit3(linear)),
        ("angular".to_owned(), lit3(angular)),
    ]));
    assert_eq!(still.len(), 40);
    assert_eq!(moving.len(), 40);
    for (s, m) in still.iter().zip(&moving) {
        assert_eq!(s.id(), m.id());
        // The update glue moved each by one step of its velocity: undo it for the spawn point.
        let v = f3(&s.attributes["velocity"]);
        let at = f3(&s.attributes["position"]);
        let spawned: [f32; 3] = std::array::from_fn(|i| at[i] - v[i] / 60.0);
        let spin = [
            angular[1] * spawned[2] - angular[2] * spawned[1],
            angular[2] * spawned[0] - angular[0] * spawned[2],
            angular[0] * spawned[1] - angular[1] * spawned[0],
        ];
        let got = f3(&m.attributes["velocity"]);
        for i in 0..3 {
            let want = v[i] + linear[i] + spin[i];
            assert!(
                (got[i] - want).abs() <= 1e-5,
                "particle {}: {got:?} against {v:?} + {linear:?} + {spin:?}",
                s.id()
            );
        }
        // The blow biases the cone: every still particle leaves along -z (within 1.2 rad).
        assert!(v[2] < 0.0, "along the blow: {v:?}");
    }
}

/// M21 21.47: a repeating burst fires at `at` and every period after, inside the duration
/// (Niagara's looping burst); an emitter repeating one with no duration never ends.
#[test]
fn a_repeating_burst_fires_every_period_inside_the_duration() {
    let mut emitter =
        effect(64, "Burst(at: 0.5, count: 2, every: Some(1.0))", "", "").emitters["e"].clone();
    let count = |start: f64, end: f64, emitter: &concordia_sparx::Emitter| {
        spawn_count(
            emitter,
            &SpawnInputs {
                window: StepWindow { start, end },
                ..SpawnInputs::default()
            },
        )
        .unwrap()
    };
    assert_eq!(count(0.4, 0.5, &emitter), 0);
    assert_eq!(count(0.5, 0.6, &emitter), 2);
    assert_eq!(count(0.6, 1.5, &emitter), 0, "the next is at 1.5");
    assert_eq!(count(1.45, 1.55, &emitter), 2);
    assert_eq!(count(0.0, 3.0, &emitter), 6, "0.5, 1.5 and 2.5");
    let life = module(
        "init_lifetime",
        r#""shortest": Lit(F32(0.5)), "longest": Lit(F32(0.5))"#,
    );
    let kill = module("kill_by_age", "");
    let mut endless = effect(
        64,
        "Burst(at: 0.5, count: 2, every: Some(1.0))",
        &life,
        &kill,
    );
    assert!(matches!(
        effect_duration(&endless, &BTreeMap::new()),
        Ok(EffectDuration::Endless { .. })
    ));
    emitter.duration = Some(2.0);
    assert_eq!(count(0.0, 3.0, &emitter), 4, "2.5 is past the duration");
    endless.emitters.get_mut("e").unwrap().duration = Some(2.0);
    assert_eq!(
        effect_duration(&endless, &BTreeMap::new()),
        Ok(EffectDuration::Finite(2.0)),
        "the last burst at 1.5 plus its 0.5 s life"
    );
}

/// M21 21.47: a warmup runs in 1/30 s steps (at most 300, longer then), and the reference
/// simulates them before the first step, so the effect starts that far in.
#[test]
fn a_warmup_starts_the_effect_its_seconds_in() {
    use concordia_sparx::format::{MAX_WARMUP_STEPS, warmup_steps};
    assert_eq!(warmup_steps(None), None);
    assert_eq!(warmup_steps(Some(0.0)), None);
    let (n, dt) = warmup_steps(Some(0.5)).unwrap();
    assert_eq!(n, 15);
    assert!((dt - 0.5 / 15.0).abs() < 1e-7);
    let (n, dt) = warmup_steps(Some(20.0)).unwrap();
    assert_eq!(n, MAX_WARMUP_STEPS);
    assert!((dt - 20.0 / 300.0).abs() < 1e-6);

    let mut warm = effect(64, "Rate(per_second: Lit(F32(10.0)))", "", "");
    warm.warmup = Some(1.0);
    assert!((concordia_sparx::engine::warmup_seconds(&warm) - 1.0).abs() < 1e-6);
    let mut sim = ReferenceSim::new(&warm, &run(1, 1.0 / 60.0)).unwrap();
    sim.warm_up().unwrap();
    assert!((sim.time() - 1.0).abs() < 1e-5, "{}", sim.time());
    assert_eq!(sim.particles().emitters["e"].counters.alive, 10);
    // Without a warmup it does nothing.
    let cold = effect(64, "Rate(per_second: Lit(F32(10.0)))", "", "");
    let mut sim = ReferenceSim::new(&cold, &run(1, 1.0 / 60.0)).unwrap();
    sim.warm_up().unwrap();
    assert_eq!(sim.time(), 0.0);
    assert_eq!(sim.particles().emitters["e"].counters.alive, 0);
}

/// The particles one step of `e` asks for at emitter time `[start, end)` with `seed`.
fn requested(e: &Effect, seed: u64, start: f64, end: f64) -> u32 {
    spawn_count(
        &e.emitters["e"],
        &SpawnInputs {
            params: None,
            instance_seed: seed,
            window: StepWindow { start, end },
            travelled: StepWindow::default(),
        },
    )
    .unwrap()
}

#[test]
fn random_burst_counts_draw_per_firing_inside_their_range_by_seed() {
    // Niagara's Spawn Burst Instantaneous with a random count: each firing draws 2..=9.
    let e = effect(
        64,
        "Burst(at: 0.0, count: 2, every: Some(0.5), most: Some(9))",
        "",
        "",
    );
    let firings = |seed: u64| -> Vec<u32> {
        (0..64)
            .map(|k| requested(&e, seed, f64::from(k) * 0.5, f64::from(k) * 0.5 + 0.1))
            .collect()
    };
    let a = firings(7);
    assert!(a.iter().all(|n| (2..=9).contains(n)), "{a:?}");
    let distinct: BTreeSet<u32> = a.iter().copied().collect();
    assert!(distinct.len() >= 5, "counts vary between firings: {a:?}");
    assert_eq!(a, firings(7), "the same seed draws the same counts");
    assert_ne!(a, firings(8), "another instance draws its own");
    // Two firings in one step draw both counts; between firings nothing spawns.
    let both = requested(&e, 7, 0.0, 0.6);
    assert_eq!(both, a[0] + a[1]);
    assert_eq!(requested(&e, 7, 0.1, 0.4), 0);
    // A range of one is the fixed count.
    let fixed = effect(64, "Burst(at: 0.0, count: 4, most: Some(4))", "", "");
    assert_eq!(requested(&fixed, 3, 0.0, 0.1), 4);
    // The reference spawns what the rule asks for.
    let set = simulate(
        &e,
        &ReferenceRun {
            seed: 11,
            ..run(1, 0.1)
        },
    )
    .unwrap();
    let seed = fixed_seed(11, "e");
    assert_eq!(
        set.emitters["e"].counters.spawned,
        requested(&e, seed, 0.0, 0.1)
    );
}

#[test]
fn a_time_scale_runs_the_emitters_clock_faster() {
    // Godot's speed_scale 2: the emitter's rules, ages and motion run twice as fast.
    let text = r#"Effect(version: 1, emitters: { "e": (capacity: 64, time_scale: Some(2.0),
        bounds: (min: (-1.0, -1.0, -1.0), max: (1.0, 1.0, 1.0)),
        spawn: [Rate(per_second: Lit(F32(10.0)))], duration: Some(1.0),
        spawn_stack: [(module: "builtin:vfx-module/init_velocity_box", args: {
            "low": Lit(Float3((1.0, 0.0, 0.0))), "high": Lit(Float3((1.0, 0.0, 0.0))) })]) })"#;
    let e = concordia_sparx::read_effect_with(text, &concordia_sparx::NoAssetModules).unwrap();
    let dt = 1.0 / 60.0;
    // Half a second of play is a second of the emitter's time: its 10 particles.
    let set = simulate(&e, &run(30, dt)).unwrap();
    let em = &set.emitters["e"];
    assert_eq!(em.counters.spawned, 10);
    let first = &em.particles[0];
    let age = f1(&first.attributes["age"]);
    let steps = age / (2.0 * dt);
    assert!(
        (steps - steps.round()).abs() < 1e-3,
        "it ages 2 dt a step: {age}"
    );
    assert!(age > 30.0 * dt, "older than half a second of play: {age}");
    let x = f3(&first.attributes["position"])[0];
    assert!(
        (x - age).abs() < 1e-4,
        "it moved at 1 m/s of its own time: {x} vs {age}"
    );
}

#[test]
fn time_scaled_and_sourced_emitters_end_by_their_own_clocks() {
    let text = r#"Effect(version: 1, emitters: {
        "src": (capacity: 8, time_scale: Some(2.0), bounds: (min: (-1.0, -1.0, -1.0), max: (1.0, 1.0, 1.0)),
            spawn: [Burst(at: 1.0, count: 2)],
            spawn_stack: [(module: "builtin:vfx-module/init_lifetime", args: { "shortest": Lit(F32(1.0)), "longest": Lit(F32(1.0)) })],
            update_stack: [(module: "builtin:vfx-module/kill_by_age", args: {})]),
        "trail": (capacity: 64, bounds: (min: (-1.0, -1.0, -1.0), max: (1.0, 1.0, 1.0)),
            spawn: [FromParticles(emitter: "src", count: 1)],
            spawn_stack: [(module: "builtin:vfx-module/init_lifetime", args: { "shortest": Lit(F32(0.5)), "longest": Lit(F32(0.5)) })],
            update_stack: [(module: "builtin:vfx-module/kill_by_age", args: {})]),
    })"#;
    let e = concordia_sparx::read_effect_with(text, &concordia_sparx::NoAssetModules).unwrap();
    // The source bursts at its 1 s (0.5 s of play) and its particles live its 1 s (0.5 s); the
    // trail spawns while they live and its own last lives 0.5 s more.
    let EffectDuration::Finite(d) = effect_duration(&e, &BTreeMap::new()).unwrap() else {
        panic!("finite");
    };
    assert!((d - 1.5).abs() < 1e-9, "{d}");
}

#[test]
fn sourced_emitters_spawn_at_each_source_particle_with_its_id_as_their_ribbon() {
    // Niagara's location events feeding a ribbon emitter: one trail per source particle.
    let text = r#"Effect(version: 1, emitters: {
        "src": (capacity: 8, bounds: (min: (-9.0, -9.0, -9.0), max: (9.0, 9.0, 9.0)),
            spawn: [Burst(at: 0.0, count: 3)],
            spawn_stack: [
                (module: "builtin:vfx-module/spawn_sphere", args: { "radius": Lit(F32(1.0)) }),
                (module: "builtin:vfx-module/init_velocity_box", args: {
                    "low": Lit(Float3((-2.0, -2.0, -2.0))), "high": Lit(Float3((2.0, 2.0, 2.0))) }),
            ]),
        "trail": (capacity: 64, bounds: (min: (-9.0, -9.0, -9.0), max: (9.0, 9.0, 9.0)),
            spawn: [FromParticles(emitter: "src", count: 2)],
            renderers: [Ribbon(material: "asset:0193c1d4-0000-7000-8000-000000000001",
                blend: PremultipliedAlpha, lighting: Unlit, uv: Stretch, facing: Camera,
                max_segments: 64, max_gap: 10.0)]),
    })"#;
    let e = concordia_sparx::read_effect_with(text, &concordia_sparx::NoAssetModules).unwrap();
    let mut sim = ReferenceSim::new(&e, &run(0, 0.1)).unwrap();
    let u32_of = |v: &Value| match v {
        Value::U32(x) => *x,
        other => panic!("{other:?}"),
    };
    for step in 1..=4u32 {
        sim.step(&BTreeMap::new()).unwrap();
        let set = sim.particles();
        let (src, trail) = (&set.emitters["src"], &set.emitters["trail"]);
        assert_eq!(
            trail.counters.spawned,
            2 * 3 * step,
            "two per source particle per step"
        );
        // This step's trail points sit on the source particles (after the source's step), two
        // each, in the source's alive-list order, each ribbon named by its source's Id.
        let newest = &trail.particles[trail.particles.len() - 6..];
        for (k, p) in newest.iter().enumerate() {
            let s = &src.particles[k / 2];
            assert_eq!(u32_of(&p.attributes["ribbon_id"]), s.id());
            assert_eq!(f3(&p.attributes["position"]), f3(&s.attributes["position"]));
        }
    }
    let ribbons: BTreeSet<u32> = sim.particles().emitters["trail"]
        .particles
        .iter()
        .map(|p| u32_of(&p.attributes["ribbon_id"]))
        .collect();
    assert_eq!(ribbons, (0..3).collect(), "one trail per source particle");
}

#[test]
fn death_events_spawn_once_at_each_killed_particle() {
    // Niagara's death event handler (Godot's SUB_EMITTER_AT_END): four sparks fly along +x and
    // die at 0.1 s; each death spawns three pops where it died, once.
    let text = r#"Effect(version: 1, emitters: {
        "src": (capacity: 8, bounds: (min: (-1.0, -1.0, -1.0), max: (1.0, 1.0, 1.0)),
            spawn: [Burst(at: 0.0, count: 4)],
            spawn_stack: [(module: "builtin:vfx-module/init_lifetime", args: { "shortest": Lit(F32(0.1)), "longest": Lit(F32(0.1)) }),
                (module: "builtin:vfx-module/init_velocity_box", args: { "low": Lit(Float3((1.0, 0.0, 0.0))), "high": Lit(Float3((1.0, 0.0, 0.0))) })],
            update_stack: [(module: "builtin:vfx-module/kill_by_age", args: {})]),
        "pop": (capacity: 64, bounds: (min: (-1.0, -1.0, -1.0), max: (1.0, 1.0, 1.0)),
            spawn: [FromParticles(emitter: "src", count: 3, on: Death)], spawn_stack: []),
    })"#;
    let e = concordia_sparx::read_effect_with(text, &concordia_sparx::NoAssetModules).unwrap();
    assert_eq!(
        e.emitters["pop"].source_event(),
        concordia_sparx::format::SourceEvent::Death
    );
    let mut sim = ReferenceSim::new(&e, &run(30, 1.0 / 60.0)).unwrap();
    let mut first_pop = None;
    for tick in 1..=30 {
        sim.step(&BTreeMap::new()).unwrap();
        let set = sim.particles();
        if first_pop.is_none() && set.emitters["pop"].counters.spawned > 0 {
            first_pop = Some(tick);
            assert_eq!(set.emitters["src"].counters.killed, 4, "pops follow deaths");
        }
    }
    let set = sim.particles();
    assert_eq!(set.emitters["src"].counters.killed, 4);
    assert_eq!(
        set.emitters["pop"].counters.spawned, 12,
        "three per death, once"
    );
    assert!(first_pop.is_some_and(|t| t >= 6), "{first_pop:?}");
    for p in &set.emitters["pop"].particles {
        let x = f3(&p.attributes["position"])[0];
        assert!(
            (0.09..0.13).contains(&x),
            "a pop is where its spark died: {x}"
        );
    }
    // Location events (the default) spawn at the live sparks every step instead.
    let live = text.replace(", on: Death", "");
    let e = concordia_sparx::read_effect_with(&live, &concordia_sparx::NoAssetModules).unwrap();
    let set = simulate(&e, &run(30, 1.0 / 60.0)).unwrap();
    assert!(set.emitters["pop"].counters.spawned > 12);
}

#[test]
fn collision_events_spawn_at_each_particle_that_touched_a_collider() {
    // Niagara's collision event handler (Godot's SUB_EMITTER_AT_COLLISION): four sparks fall onto
    // a plane at y = -0.2; each contact spawns two pops where it touched.
    let text = r#"Effect(version: 1, emitters: {
        "src": (capacity: 8, bounds: (min: (-1.0, -1.0, -1.0), max: (1.0, 1.0, 1.0)),
            spawn: [Burst(at: 0.0, count: 4)],
            spawn_stack: [(module: "builtin:vfx-module/init_lifetime", args: { "shortest": Lit(F32(2.0)), "longest": Lit(F32(2.0)) }),
                (module: "builtin:vfx-module/init_velocity_box", args: { "low": Lit(Float3((0.0, -1.0, 0.0))), "high": Lit(Float3((0.0, -1.0, 0.0))) })],
            update_stack: [(module: "builtin:vfx-module/collide_plane", args: { "origin": Lit(Float3((0.0, -0.2, 0.0))), "restitution": Lit(F32(0.0)), "kill": Lit(U32(1)) }),
                (module: "builtin:vfx-module/kill_by_age", args: {})]),
        "pop": (capacity: 64, bounds: (min: (-1.0, -1.0, -1.0), max: (1.0, 1.0, 1.0)),
            spawn: [FromParticles(emitter: "src", count: 2, on: Collision)], spawn_stack: []),
    })"#;
    let e = concordia_sparx::read_effect_with(text, &concordia_sparx::NoAssetModules).unwrap();
    assert!(e.collision_source("src") && !e.collision_source("pop"));
    let set = simulate(&e, &run(60, 1.0 / 60.0)).unwrap();
    // Killed on contact: each spark touches once, so two pops each.
    assert_eq!(set.emitters["src"].counters.killed, 4);
    assert_eq!(set.emitters["pop"].counters.spawned, 8, "two per contact");
    for p in &set.emitters["pop"].particles {
        let y = f3(&p.attributes["position"])[1];
        assert!(
            (-0.3..-0.15).contains(&y),
            "a pop is where its spark touched: {y}"
        );
    }
    // Bounced (no kill, no restitution) under gravity: a spark resting on the plane touches it
    // every step, so pops keep coming while it lives.
    let resting = text.replace(r#", "kill": Lit(U32(1))"#, "").replace(
        "update_stack: [",
        r#"update_stack: [(module: "builtin:vfx-module/gravity", args: { "acceleration": Lit(Float3((0.0, -9.8, 0.0))) }), "#,
    );
    let e = concordia_sparx::read_effect_with(&resting, &concordia_sparx::NoAssetModules).unwrap();
    let set = simulate(&e, &run(60, 1.0 / 60.0)).unwrap();
    assert_eq!(set.emitters["src"].counters.killed, 0);
    let pops = &set.emitters["pop"].counters;
    assert!(pops.spawned + pops.dropped > 8 * 10, "{pops:?}");
    // A source with no collider raises no collision events.
    let none = text.replace("collide_plane", "drag").replace(
        r#"args: { "origin": Lit(Float3((0.0, -0.2, 0.0))), "restitution": Lit(F32(0.0)), "kill": Lit(U32(1)) }"#,
        r#"args: {}"#,
    );
    let e = concordia_sparx::read_effect_with(&none, &concordia_sparx::NoAssetModules).unwrap();
    let set = simulate(&e, &run(60, 1.0 / 60.0)).unwrap();
    assert_eq!(set.emitters["pop"].counters.spawned, 0);
}

#[test]
fn follow_emitter_pulls_particles_to_the_emitter_by_its_strength() {
    // The addon's follow_emitter (M21 21.56): strength 1 reaches the offset in one step; 0.5 moves
    // half way from the particle's own velocity to the reaching one.
    let spawn_stack = module(
        "init_velocity_box",
        "\"low\": Lit(Float3((3.0, 0.0, 0.0))), \"high\": Lit(Float3((3.0, 0.0, 0.0)))",
    );
    let follow = |strength: f32, world: u32| {
        module(
            "follow_emitter",
            &format!(
                "\"strength\": Lit(F32({strength:?})), \"offset\": Lit(Float3((0.0, 1.0, 0.0))), \
                 \"follow\": Lit(U32({world}))"
            ),
        )
    };
    let dt = 0.1;
    let one = |e: &Effect, run: ReferenceRun| {
        let set = simulate(e, &run).unwrap();
        f3(&set.emitters["e"].particles[0].attributes["position"])
    };
    let e = effect(4, "Burst(at: 0.0, count: 1)", &spawn_stack, &follow(1.0, 0));
    let at = one(&e, run(1, dt));
    assert!((at[0]).abs() < 1e-5 && (at[1] - 1.0).abs() < 1e-5, "{at:?}");
    let e = effect(4, "Burst(at: 0.0, count: 1)", &spawn_stack, &follow(0.5, 0));
    let at = one(&e, run(1, dt));
    // Velocity (3, 0, 0) half way to (0, 10, 0): (1.5, 5, 0), for 0.1 s.
    assert!(
        (at[0] - 0.15).abs() < 1e-5 && (at[1] - 0.5).abs() < 1e-5,
        "{at:?}"
    );
    // World particles follow the offset through the emitter's transform.
    let world = effect(4, "Burst(at: 0.0, count: 1)", &spawn_stack, &follow(1.0, 1));
    let mut world = world.clone();
    world.emitters.get_mut("e").unwrap().sim_space = concordia_sparx::format::SimSpace::World;
    let moved = concordia_core::math::Mat4::from_translation(concordia_core::math::Vec3::new(
        5.0, 0.0, 0.0,
    ));
    let mut r = run(2, dt);
    r.instance.world = moved;
    r.instance.previous_world = moved;
    let at = one(&world, r);
    assert!(
        (at[0] - 5.0).abs() < 1e-4 && (at[1] - 1.0).abs() < 1e-4,
        "{at:?}"
    );
}

/// Spawn times by `spawn_count` over fine steps: the time of the step each particle spawns in.
fn spawn_times(spawn: &str, seed: u64, seconds: f64) -> Vec<f64> {
    let emitter = effect(4096, spawn, "", "").emitters["e"].clone();
    let dt = 1e-4;
    let mut times = Vec::new();
    let steps = (seconds / dt) as u32;
    for i in 0..steps {
        let window = StepWindow {
            start: f64::from(i) * dt,
            end: f64::from(i + 1) * dt,
        };
        let n = spawn_count(
            &emitter,
            &SpawnInputs {
                window,
                instance_seed: seed,
                ..SpawnInputs::default()
            },
        )
        .unwrap();
        times.extend(std::iter::repeat_n(window.start, n as usize));
    }
    times
}

/// M21 21.94 fidelity check (Godot's `GPUParticles3D.randomness`: "adds some randomness to the
/// particle emission timing"; 0 spaces particles evenly, 1 "makes the interval completely
/// random"). Expected at 10/s: particle n inside its slot [n/10, (n+1)/10), slipping by
/// randomness × U(0, 1) of the interval, the rate kept. Before: every slip 0. After: the mean
/// slip is half the randomness (0.5 → 0.25, 1 → 0.5 of the interval), each within its slot.
#[test]
fn rate_jitter_slips_each_spawn_within_its_slot_by_the_randomness() {
    let slips = |jitter: f32, seed: u64| -> Vec<f64> {
        let spawn = format!("Rate(per_second: Lit(F32(10.0)), jitter: {jitter:?})");
        let times = spawn_times(&spawn, seed, 100.0);
        assert!(
            (999..=1000).contains(&times.len()),
            "rate kept: {}",
            times.len()
        );
        times
            .iter()
            .enumerate()
            .map(|(k, t)| t * 10.0 - (k + 1) as f64)
            .collect()
    };
    let mean = |s: &[f64]| s.iter().sum::<f64>() / s.len() as f64;
    let even = slips(0.0, 1);
    assert!(even.iter().all(|s| s.abs() < 2e-3), "evenly spaced at 0");
    for (jitter, want) in [(0.5f32, 0.25), (1.0, 0.5)] {
        let s = slips(jitter, 7);
        let (lo, hi) = s
            .iter()
            .fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
        assert!(
            lo > -2e-3 && hi < f64::from(jitter) + 2e-3,
            "{jitter}: in [{lo}, {hi}]"
        );
        let m = mean(&s);
        eprintln!("jitter {jitter}: mean slip {m:.4} of the interval (want {want})");
        assert!((m - want).abs() < 0.03, "{jitter}: mean slip {m}");
    }
    assert_ne!(
        slips(1.0, 7),
        slips(1.0, 8),
        "each instance seed draws its own slips"
    );
    assert_eq!(slips(1.0, 7), slips(1.0, 7), "and the same seed the same");
}
