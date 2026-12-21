//! M11 11.5: the `VfxEffect` component, `VfxBurst`, `VfxRuntime`, the particle clock, seeds,
//! durations and extraction, headless (no GPU).

use std::collections::BTreeMap;
use std::num::{NonZeroU32, NonZeroUsize};

use concordia_core::id::EntityId;
use concordia_core::jobs::JobSystem;
use concordia_core::math::Mat4;
use concordia_core::time::TickRate;
use concordia_reflect::TypeRegistry;
use concordia_sparx::engine::{
    EffectCull, EffectDuration, EffectInstance, PendingBurst, VfxBurst, VfxEffect, VfxPlay,
    VfxRuntime, VfxSettings, effect_duration, instance_seed, play_setup, register_types,
};
use concordia_sparx::format::{
    Bounds, Effect as EffectFile, Emitter, ModuleUse, ParamValue, SpawnRule, Value,
};
use concordia_sparx::reference::random::RandomKey;
use concordia_terra::{
    Phase, Schedule, ScheduleError, SimClock, SimLoop, TimeScale, World, processor,
    set_inactive_in_hierarchy,
};

const SESSION: u64 = 0x5eed;
const DT: f64 = 1.0 / 60.0;

fn id(n: u8) -> EntityId {
    format!("0193c1d2-0000-7000-8000-0000000000{n:02x}")
        .parse()
        .unwrap()
}

fn effect(asset: &str) -> VfxEffect {
    VfxEffect {
        effect: asset.parse().unwrap(),
        playing: true,
        params: BTreeMap::new(),
        seed: None,
        cull: EffectCull::Simulate,
        finish: Default::default(),
        prewarm: true,
    }
}

/// A play world with `effects` on entities 1.., the vfx play setup, and a loop running it.
struct Play {
    world: World,
    sim: SimLoop,
    play: VfxPlay,
    jobs: JobSystem,
    ids: Vec<EntityId>,
}

impl Play {
    fn new(effects: Vec<VfxEffect>, settings: VfxSettings, threads: usize) -> Self {
        Self::with(effects, settings, threads, Schedule::new()).unwrap()
    }

    fn with(
        effects: Vec<VfxEffect>,
        settings: VfxSettings,
        threads: usize,
        extra: Schedule,
    ) -> Result<Self, ScheduleError> {
        let mut world = World::new();
        let mut ids = Vec::new();
        for (i, e) in effects.into_iter().enumerate() {
            let entity = id(i as u8 + 1);
            world.spawn_with_id(entity).unwrap();
            world.insert(entity, e).unwrap();
            ids.push(entity);
        }
        let setup = play_setup(&settings, SESSION, &mut world);
        let play = setup
            .state
            .as_ref()
            .and_then(|s| s.downcast_ref::<VfxPlay>())
            .expect("the play state is a VfxPlay")
            .clone();
        let mut schedule = setup.schedule;
        schedule.append(extra);
        let sim = SimLoop::new(TickRate::HZ_60, schedule, &mut world)?;
        let jobs = JobSystem::new(NonZeroUsize::new(threads).unwrap()).unwrap();
        Ok(Self {
            world,
            sim,
            play,
            jobs,
            ids,
        })
    }

    fn step(&mut self, ticks: u32) {
        self.sim.step(&mut self.world, &self.jobs, ticks);
    }

    fn runtime(&self, n: usize) -> VfxRuntime {
        self.world
            .get::<VfxRuntime>(self.ids[n])
            .cloned()
            .expect("the effect has a runtime in play")
    }

    fn time_scale(&mut self, scale: f32) {
        self.world.resource_mut::<SimClock>().unwrap().time_scale = TimeScale::new(scale).unwrap();
    }
}

fn settings(max_catch_up_ticks: u32) -> VfxSettings {
    VfxSettings {
        max_catch_up_ticks: NonZeroU32::new(max_catch_up_ticks).unwrap(),
    }
}

#[test]
fn effect_runtime_is_presentation_only() {
    let mut p = Play::new(vec![effect("builtin:vfx/a")], settings(4), 1);
    p.step(3);
    assert!(p.world.is_presentation("VfxRuntime"));
    assert!(
        p.runtime(0).local_time > 0.0,
        "the runtime is written in play"
    );
    let digest = p.world.state_digest().unwrap();
    assert!(
        digest.parts.contains_key("VfxEffect"),
        "{:?}",
        digest.parts.keys()
    );
    assert!(
        !digest.parts.contains_key("VfxRuntime"),
        "presentation state is never hashed: {:?}",
        digest.parts.keys()
    );

    let mut peek = Schedule::new();
    peek.add_processor(
        processor("game.peek", Phase::PostPhysics)
            .reads::<VfxRuntime>()
            .run(|_, _| {}),
    );
    let err = Play::with(vec![effect("builtin:vfx/a")], settings(4), 1, peek)
        .err()
        .expect("a simulation processor reading VfxRuntime is refused");
    assert!(
        matches!(err, ScheduleError::SimulationReadsPresentation { ref component, .. } if component == "VfxRuntime"),
        "{err:?}"
    );
}

#[test]
fn burst_signal_is_delivered_once_on_the_next_tick() {
    let mut p = Play::new(vec![effect("builtin:vfx/a")], settings(4), 1);
    p.step(1);
    assert!(p.runtime(0).bursts.is_empty());
    p.world.signal(
        p.ids[0],
        VfxBurst {
            emitter: "sparks".into(),
            count: 12,
        },
    );
    p.step(1);
    let burst = PendingBurst {
        emitter: "sparks".into(),
        count: 12,
        step: 2,
    };
    assert_eq!(p.runtime(0).bursts, vec![burst.clone()], "on the next tick");
    p.step(1);
    assert_eq!(
        p.runtime(0).bursts,
        vec![burst],
        "still once, on the update it was delivered to"
    );
    let frame = p.play.take_frame();
    let steps: Vec<u64> = frame.steps.iter().map(|s| s.step).collect();
    assert_eq!(steps, vec![1, 2, 3]);
    p.step(4);
    assert!(
        p.runtime(0).bursts.is_empty(),
        "dropped once no frame can still simulate its update"
    );
}

#[test]
fn bursts_on_a_stopped_effect_are_ignored() {
    let mut stopped = effect("builtin:vfx/a");
    stopped.playing = false;
    let mut p = Play::new(vec![stopped], settings(4), 1);
    p.world.signal(
        p.ids[0],
        VfxBurst {
            emitter: "sparks".into(),
            count: 3,
        },
    );
    p.step(2);
    assert!(p.runtime(0).bursts.is_empty());
}

#[test]
fn restarting_or_changing_an_effect_bumps_its_generation() {
    let mut p = Play::new(vec![effect("builtin:vfx/a")], settings(4), 1);
    p.step(2);
    assert_eq!(p.runtime(0).generation, 0);
    p.world.get_mut::<VfxEffect>(p.ids[0]).unwrap().playing = false;
    p.step(1);
    assert_eq!(p.runtime(0).generation, 0, "stopping isn't a restart");
    p.world.get_mut::<VfxEffect>(p.ids[0]).unwrap().playing = true;
    p.step(1);
    let restarted = p.runtime(0);
    assert_eq!(restarted.generation, 1);
    assert!((restarted.local_time - DT).abs() < 1e-9, "time restarts");
    p.world.get_mut::<VfxEffect>(p.ids[0]).unwrap().effect = "builtin:vfx/b".parse().unwrap();
    p.step(1);
    assert_eq!(p.runtime(0).generation, 2);
    p.world.remove::<VfxEffect>(p.ids[0]).unwrap();
    p.step(1);
    assert!(
        p.world.get::<VfxRuntime>(p.ids[0]).is_none(),
        "removed with its effect"
    );
}

#[test]
fn hit_stop_freezes_particle_time() {
    let mut p = Play::new(vec![effect("builtin:vfx/a")], settings(8), 1);
    p.step(3);
    let before = p.runtime(0).local_time;
    p.play.take_frame();
    p.time_scale(0.0);
    p.world.signal(
        p.ids[0],
        VfxBurst {
            emitter: "sparks".into(),
            count: 5,
        },
    );
    p.step(5);
    assert_eq!(p.runtime(0).local_time, before, "frozen");
    assert!(p.play.take_frame().steps.is_empty(), "no particle updates");
    assert_eq!(p.runtime(0).bursts[0].step, 4, "held for the next update");
    p.time_scale(0.5);
    p.step(1);
    let after = p.runtime(0).local_time;
    assert!(
        (after - before - DT * 0.5).abs() < 1e-9,
        "{after} after {before}"
    );
    let frame = p.play.take_frame();
    assert_eq!(frame.steps.len(), 1);
    assert_eq!(frame.steps[0].step, 4);
    assert!((f64::from(frame.steps[0].dt) - DT * 0.5).abs() < 1e-7);
}

/// M21 21.6 (ADR-0442): an inactive effect keeps its runtime unadvanced and drops the bursts
/// sent to it; active again, it carries on where it stopped.
#[test]
fn an_inactive_effect_holds_its_time_and_resumes() {
    let effects = vec![effect("builtin:vfx/a"), effect("builtin:vfx/b")];
    let mut p = Play::new(effects, settings(16), 1);
    p.step(2);
    let held = p.runtime(0);
    set_inactive_in_hierarchy(&mut p.world, [p.ids[0]]);
    p.world.signal(
        p.ids[0],
        VfxBurst {
            emitter: "sparks".into(),
            count: 3,
        },
    );
    p.step(3);
    assert_eq!(p.runtime(0), held, "kept, not advanced");
    assert!(
        (p.runtime(1).local_time - 5.0 * DT).abs() < 1e-7,
        "the active one runs (f32 steps): {}",
        p.runtime(1).local_time
    );
    set_inactive_in_hierarchy(&mut p.world, []);
    p.step(1);
    let resumed = p.runtime(0);
    assert_eq!(resumed.generation, held.generation, "not a restart");
    assert!(
        (resumed.local_time - held.local_time - DT).abs() < 1e-7,
        "one more step: {} after {}",
        resumed.local_time,
        held.local_time
    );
    assert!(
        resumed.bursts.is_empty(),
        "bursts sent while inactive are dropped"
    );
}

#[test]
fn particle_updates_catch_up_at_most_max_ticks_per_frame() {
    let mut p = Play::new(vec![effect("builtin:vfx/a")], settings(3), 1);
    p.step(10);
    let frame = p.play.take_frame();
    let steps: Vec<u64> = frame.steps.iter().map(|s| s.step).collect();
    assert_eq!(steps, vec![8, 9, 10], "the newest three");
    assert_eq!(frame.skipped, 7);
    assert_eq!(frame.steps[2].tick, 9, "tick 9 is the tenth tick");
    p.step(2);
    let frame = p.play.take_frame();
    assert_eq!(frame.steps.len(), 2);
    assert_eq!(frame.skipped, 0);
    assert!(p.play.take_frame().steps.is_empty());
}

fn lifetime(shortest: ParamValue, longest: ParamValue) -> ModuleUse {
    ModuleUse {
        module: "builtin:vfx-module/init_lifetime".into(),
        args: BTreeMap::from([("shortest".into(), shortest), ("longest".into(), longest)]),
    }
}

fn kill_by_age() -> ModuleUse {
    ModuleUse {
        module: "builtin:vfx-module/kill_by_age".into(),
        args: BTreeMap::new(),
    }
}

fn emitter(spawn: Vec<SpawnRule>, spawn_stack: Vec<ModuleUse>, kill: bool) -> Emitter {
    Emitter {
        capacity: 64,
        sim_space: Default::default(),
        bounds: Bounds {
            min: [-1.0; 3],
            max: [1.0; 3],
        },
        spawn,
        attributes: BTreeMap::new(),
        spawn_stack,
        update_stack: if kill { vec![kill_by_age()] } else { vec![] },
        renderers: vec![],
        duration: None,
        delay: None,
        cull: None,
        time_scale: None,
    }
}

fn lit(v: f32) -> ParamValue {
    ParamValue::Lit(Value::F32(v))
}

fn file(emitters: Vec<(&str, Emitter)>) -> EffectFile {
    EffectFile {
        version: 1,
        params: BTreeMap::from([("life".into(), Value::F32(1.5))]),
        emitters: emitters
            .into_iter()
            .map(|(n, e)| (n.to_owned(), e))
            .collect(),
        warmup: None,
    }
}

#[test]
fn effect_duration_matches_its_emitters() {
    let none = BTreeMap::new();
    let burst = emitter(
        vec![SpawnRule::Burst {
            at: 0.5,
            count: 10,
            every: None,
            most: None,
        }],
        vec![lifetime(
            lit(1.0),
            ParamValue::Random {
                min: Value::F32(2.0),
                max: Value::F32(3.0),
            },
        )],
        true,
    );
    let mut rate = emitter(
        vec![SpawnRule::Rate {
            per_second: lit(10.0),
            jitter: 0.0,
        }],
        vec![ModuleUse {
            module: "builtin:vfx-module/init_lifetime".into(),
            args: BTreeMap::new(),
        }],
        true,
    );
    rate.duration = Some(2.0);
    let one_shot = file(vec![("burst", burst.clone()), ("rate", rate.clone())]);
    assert_eq!(
        effect_duration(&one_shot, &none),
        Ok(EffectDuration::Finite(4.0)),
        "rate: 2 s of spawning plus the default longest lifetime 2 s; burst: 0.5 + 3"
    );
    assert_eq!(
        effect_duration(&file(vec![("burst", burst.clone())]), &none),
        Ok(EffectDuration::Finite(3.5))
    );

    let mut late = burst.clone();
    late.spawn.push(SpawnRule::Burst {
        at: 9.0,
        count: 1,
        every: None,
        most: None,
    });
    late.duration = Some(1.0);
    assert_eq!(
        effect_duration(&file(vec![("late", late)]), &none),
        Ok(EffectDuration::Finite(3.5)),
        "a burst after the emitter's duration never fires"
    );

    let by_param = emitter(
        vec![SpawnRule::Burst {
            at: 0.0,
            count: 1,
            every: None,
            most: None,
        }],
        vec![lifetime(
            lit(0.5),
            ParamValue::Param {
                name: "life".into(),
                scale: 2.0,
            },
        )],
        true,
    );
    let effect = file(vec![("p", by_param)]);
    assert_eq!(
        effect_duration(&effect, &none),
        Ok(EffectDuration::Finite(3.0))
    );
    let overrides = BTreeMap::from([("life".to_owned(), lit(2.5))]);
    assert_eq!(
        effect_duration(&effect, &overrides),
        Ok(EffectDuration::Finite(5.0)),
        "the component's parameters override the effect's"
    );

    let mut forever = rate.clone();
    forever.duration = None;
    assert!(matches!(
        effect_duration(&file(vec![("f", forever)]), &none),
        Ok(EffectDuration::Endless { .. })
    ));
    let undying = emitter(
        vec![SpawnRule::Burst {
            at: 0.0,
            count: 1,
            every: None,
            most: None,
        }],
        vec![lifetime(lit(1.0), lit(2.0))],
        false,
    );
    assert!(
        matches!(
            effect_duration(&file(vec![("u", undying)]), &none),
            Ok(EffectDuration::Endless { ref emitter, .. }) if emitter == "u"
        ),
        "without kill_by_age particles never die of age"
    );
    let mut custom = burst.clone();
    custom.spawn_stack.push(ModuleUse {
        module: "asset:0193c1d2-0000-7000-8000-0000000000a2".into(),
        args: BTreeMap::new(),
    });
    custom.spawn_stack.rotate_right(1); // the asset module first: init_lifetime still writes last
    assert_eq!(
        effect_duration(&file(vec![("c", custom.clone())]), &none),
        Ok(EffectDuration::Finite(3.5))
    );
    custom.spawn_stack.rotate_left(1); // now the asset module writes last... if it writes
    let err = effect_duration(&file(vec![("c", custom)]), &none);
    assert!(
        err.as_ref()
            .is_err_and(|e| e.to_string().contains("asset:0193c1d2")),
        "an unknown module that may write `lifetime` can't be bounded: {err:?}"
    );
    assert_eq!(
        effect_duration(&file(vec![("idle", emitter(vec![], vec![], true))]), &none),
        Ok(EffectDuration::Finite(0.0)),
        "an emitter that never spawns ends at once"
    );
}

#[test]
fn instance_seed_is_stable_across_runs_and_thread_counts() {
    let entity = id(7);
    let seed = instance_seed(SESSION, entity, "sparks", None);
    // The documented encoding, computed here independently of the function.
    let mut h = blake3::Hasher::new();
    h.update(b"concordia.sparx.instance_seed.v1");
    h.update(&SESSION.to_le_bytes());
    h.update(entity.as_uuid().as_bytes());
    h.update(&(6u64).to_le_bytes());
    h.update(b"sparks");
    let mut first = [0u8; 8];
    first.copy_from_slice(&h.finalize().as_bytes()[..8]);
    assert_eq!(seed, u64::from_le_bytes(first));
    assert_ne!(seed, instance_seed(SESSION, entity, "smoke", None));
    assert_ne!(seed, instance_seed(SESSION, id(8), "sparks", None));
    assert_ne!(seed, instance_seed(SESSION + 1, entity, "sparks", None));
    let fixed = instance_seed(SESSION, entity, "sparks", Some(99));
    assert_eq!(
        fixed,
        instance_seed(SESSION + 1, id(8), "sparks", Some(99)),
        "a fixed seed ignores the session and the entity"
    );
    assert_ne!(fixed, instance_seed(SESSION, entity, "smoke", Some(99)));

    let run = |threads: usize| {
        let mut seeded = effect("builtin:vfx/a");
        seeded.seed = Some(99);
        let mut p = Play::new(vec![effect("builtin:vfx/a"), seeded], settings(4), threads);
        p.step(5);
        p.ids
            .iter()
            .map(|&e| {
                let i = EffectInstance::extract(&p.world, e, Mat4::IDENTITY).unwrap();
                (i.emitter_seed("sparks"), i.random_key("sparks", 3, 1, 4))
            })
            .collect::<Vec<(u64, RandomKey)>>()
    };
    let once = run(1);
    assert_eq!(once, run(1), "across runs");
    assert_eq!(once, run(8), "across thread counts");
    assert_eq!(once[0].0, instance_seed(SESSION, id(1), "sparks", None));
    assert_eq!(once[1].0, instance_seed(SESSION, id(2), "sparks", Some(99)));
    assert_eq!(
        once[0].1,
        RandomKey {
            instance_seed: once[0].0,
            id: 3,
            module: 1,
            tick: 4,
        }
    );
}

#[test]
fn extraction_reads_effect_and_runtime_and_skips_the_edit_world() {
    let mut e = effect("builtin:vfx/a");
    e.params.insert("intensity".into(), lit(2.0));
    e.cull = EffectCull::PauseWhenHidden;
    let mut edit = World::new();
    edit.spawn_with_id(id(1)).unwrap();
    edit.insert(id(1), e.clone()).unwrap();
    assert!(
        EffectInstance::extract(&edit, id(1), Mat4::IDENTITY).is_none(),
        "the edit world never simulates particles"
    );

    let mut p = Play::new(vec![e.clone()], settings(4), 1);
    p.world.signal(
        p.ids[0],
        VfxBurst {
            emitter: "sparks".into(),
            count: 2,
        },
    );
    p.step(2);
    let at = Mat4::from_translation([1.0, 2.0, 3.0].into());
    let i = EffectInstance::extract(&p.world, p.ids[0], at).unwrap();
    assert_eq!(i.entity, p.ids[0]);
    assert_eq!(i.world, at);
    assert_eq!(i.effect, e.effect);
    assert!(i.playing);
    assert_eq!(i.params, e.params);
    assert_eq!(i.cull, EffectCull::PauseWhenHidden);
    assert_eq!(i.runtime, p.runtime(0));
}

#[test]
fn effect_component_roundtrips_in_scene_text() {
    let mut registry = TypeRegistry::new();
    concordia_scene::builtin::register(&mut registry).unwrap();
    register_types(&mut registry).unwrap();
    let mut e = effect("asset:0193c1d2-0000-7000-8000-0000000000b1");
    e.params.insert("intensity".into(), lit(2.0));
    e.params.insert(
        "tint".into(),
        ParamValue::Lit(Value::Float4([1.0, 0.5, 0.25, 1.0])),
    );
    e.seed = Some(42);
    e.cull = EffectCull::PauseWhenHidden;
    let mut world = World::new();
    world.spawn_with_id(id(1)).unwrap();
    world.insert(id(1), e.clone()).unwrap();
    let meta = concordia_scene::SceneMeta {
        id: "0193c1d2-0000-7000-8000-0000000000f0".parse().unwrap(),
        name: "effects".into(),
    };
    let doc = concordia_scene::snapshot_world(&meta, &world).unwrap();
    let text = concordia_scene::write_scene(&doc).unwrap();
    insta::assert_snapshot!("effect_in_scene", text);
    let back = concordia_scene::read_scene(&text, &registry).unwrap();
    let mut loaded = World::new();
    concordia_scene::load_into_world(&back, &mut loaded, &registry).unwrap();
    assert_eq!(loaded.get::<VfxEffect>(id(1)), Some(&e));
    let again = concordia_scene::write_scene(&back).unwrap();
    assert_eq!(again, text, "canonical");
}

#[test]
fn puff_fixture_lasts_its_bursts_plus_its_longest_lifetime() {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/puff.vfx.ron"
    ))
    .unwrap();
    let puff = concordia_sparx::read_effect_with(&text, &concordia_sparx::NoAssetModules)
        .expect("valid against the built-ins");
    assert_eq!(
        effect_duration(&puff, &BTreeMap::new()),
        Ok(EffectDuration::Finite(1.75))
    );
}

/// A gameplay component effects bind to (M11 11.10a).
#[derive(
    Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, concordia_reflect::Reflect,
)]
#[serde(deny_unknown_fields)]
struct Heat {
    /// How hot.
    level: f32,
    /// Its colour.
    color: [f32; 3],
}

/// The effect file the binding tests play: `heat` (F32) and `target` (U32, an entity's index).
fn heat_effect() -> EffectFile {
    EffectFile {
        version: 1,
        params: BTreeMap::from([
            ("heat".to_owned(), Value::F32(1.0)),
            ("target".to_owned(), Value::U32(0)),
            ("tint".to_owned(), Value::Float3([1.0, 1.0, 1.0])),
        ]),
        emitters: BTreeMap::new(),
        warmup: None,
    }
}

#[test]
fn bad_binding_path_is_a_schema_error_naming_the_field() {
    let mut registry = TypeRegistry::new();
    concordia_terra::register_component::<Heat>(&mut registry).unwrap();
    let file = heat_effect();
    let check = |param: &str, value: ParamValue| {
        let params = BTreeMap::from([(param.to_owned(), value)]);
        concordia_sparx::engine::check_effect_params(&params, &file, &registry)
    };
    let bind = |p: &str| ParamValue::Bind(p.to_owned());
    for (param, path) in [
        ("heat", "Heat/level"),
        ("heat", "Heat/color/1"),
        ("tint", "Heat/color"),
    ] {
        assert!(check(param, bind(path)).is_empty(), "{path}");
    }
    for (param, path, names) in [
        ("heat", "Heat/levle", ["/params/heat/Bind", "`levle`"]),
        ("heat", "Hot/level", ["/params/heat/Bind", "`Hot`"]),
        ("heat", "Heat/color", ["/params/heat/Bind", "`Heat/color`"]),
        ("heat", "Heat/color/3", ["/params/heat/Bind", "`3`"]),
        ("heat", "level", ["/params/heat/Bind", "`level`"]),
    ] {
        let found = check(param, bind(path));
        assert_eq!(found.len(), 1, "{path}: {found:#?}");
        let d = &found[0];
        assert_eq!(d.kind, concordia_sparx::DiagnosticKind::Schema, "{path}");
        assert_eq!(d.path, names[0], "{path}");
        assert!(d.message.contains(names[1]), "{path}: {}", d.message);
    }
    let found = check("heat", ParamValue::Entity(id(3)));
    assert_eq!(found[0].path, "/params/heat/Entity", "{found:#?}");
    let found = check("haet", ParamValue::Lit(Value::F32(1.0)));
    assert_eq!(found[0].suggestion.as_deref(), Some("did you mean `heat`?"));
}

#[test]
fn game_param_binding_reads_the_field_on_its_tick() {
    use concordia_sparx::interface::{FrameData, FrameInputs, GameParamsMirror, InterfaceRegistry};
    let mut e = effect("builtin:vfx/a");
    e.params = BTreeMap::from([
        ("heat".to_owned(), ParamValue::Bind("Heat/level".to_owned())),
        ("target".to_owned(), ParamValue::Entity(id(9))),
        ("tint".to_owned(), ParamValue::Bind("Heat/color".to_owned())),
    ]);
    let mut p = Play::new(vec![e], settings(4), 1);
    let entity = p.ids[0];
    p.world.spawn_with_id(id(9)).unwrap();
    let target = concordia_scene::builtin::Transform {
        translation: [5.0, 0.0, -1.0].into(),
        ..Default::default()
    };
    p.world.insert(id(9), target).unwrap();
    let file = heat_effect();
    let mut seen = Vec::new();
    for tick in 1..=4u8 {
        // Gameplay changes the field on this tick; the frame of this tick sees it.
        let level = f32::from(tick) * 0.5;
        p.world
            .insert(
                entity,
                Heat {
                    level,
                    color: [level, 0.0, 1.0],
                },
            )
            .unwrap();
        p.step(1);
        let i = EffectInstance::extract(&p.world, entity, Mat4::IDENTITY).unwrap();
        let resolved = concordia_sparx::engine::resolve_params(&file, &i);
        assert_eq!(resolved["heat"], Value::F32(level), "tick {tick}");
        assert_eq!(
            resolved["tint"],
            Value::Float3([level, 0.0, 1.0]),
            "tick {tick}"
        );
        assert_eq!(
            resolved["target"],
            Value::U32(0),
            "the first entity parameter"
        );
        assert_eq!(
            i.entities["target"],
            Mat4::from_translation([5.0, 0.0, -1.0].into())
        );
        // The `game_params` record carries it.
        let inputs = concordia_sparx::engine::instance_inputs(&file, &i, Mat4::IDENTITY, 0.0);
        let frame = FrameData::default();
        let set = InterfaceRegistry::builtins()
            .mirrors(
                ["game_params"],
                &FrameInputs {
                    effect: &file,
                    emitter: "",
                    instance: &inputs,
                    frame: &frame,
                },
            )
            .unwrap();
        let g = set.get::<GameParamsMirror>("game_params").unwrap();
        seen.push(g.get(0)[0]);
    }
    assert_eq!(seen, [0.5, 1.0, 1.5, 2.0]);
    // Without the component, the parameter keeps the effect's default.
    p.world.remove::<Heat>(entity).unwrap();
    p.step(1);
    let i = EffectInstance::extract(&p.world, entity, Mat4::IDENTITY).unwrap();
    assert_eq!(
        concordia_sparx::engine::resolve_params(&file, &i)["heat"],
        Value::F32(1.0)
    );
}
