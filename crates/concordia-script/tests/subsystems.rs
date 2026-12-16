//! Subsystems and lookups in the host (M21 21.32, ADR-0447): declarations are checked, the
//! scheduler orders a subsystem's writers and readers, an undeclared write faults the run, the
//! scene may author a subsystem once, many writers in a phase see each other's writes, and a
//! wide lookup stays cheap.

use std::sync::Arc;
use std::time::{Duration, Instant};

use concordia_reflect::{Reflect, TypeRegistry};
use concordia_script::conformance::Rig;
use concordia_script::protocol::SubsystemScope;
use concordia_script::{
    HostConfig, ModuleSource, ScriptBackend, ScriptError, ScriptHost, ScriptModule, TestBackend,
    declare_subsystem, spawn_subsystems, subsystem_entity, subsystem_id,
};
use concordia_script_guest::{
    EntityId, Module, ModuleDesc, Phase, RunCtx, SubsystemDesc, describe_type, processor,
};
use concordia_terra::World;
use serde::{Deserialize, Serialize};
use serde_json::json;

/// A Godot-autoload-like game state.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "s.GameState", default)]
struct GameState {
    score: u32,
    adds: Vec<String>,
}

/// Health on many entities.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "s.Health", default)]
struct Health {
    hp: f32,
}

/// A watcher of one entity's health.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "s.Seen", default)]
struct Seen {
    target: Option<EntityId>,
    hp: f32,
}

/// Three writers add to the score in a chain (each sees the last), a reader after them copies
/// the score into its log, a sneaky processor writes the state without declaring the write, and
/// a watcher reads every `Health` by id.
struct Game;

const WRITERS: [&str; 3] = ["s.add_a", "s.add_b", "s.add_c"];

impl Module for Game {
    fn describe() -> ModuleDesc {
        let mut processors: Vec<_> = WRITERS
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let p = processor(name, Phase::PostPhysics).writes_subsystem::<GameState>();
                match i {
                    0 => p,
                    _ => p.after(WRITERS[i - 1]),
                }
                .build()
            })
            .collect();
        processors.push(
            processor("s.read", Phase::PostPhysics)
                .reads_subsystem::<GameState>()
                .after("s.add_c")
                .build(),
        );
        processors.push(
            processor("s.sneak", Phase::FrameEnd)
                .reads_subsystem::<GameState>()
                .build(),
        );
        processors.push(
            processor("s.watch", Phase::PostPhysics)
                .writes::<Seen>()
                .looks_up::<Health>()
                .build(),
        );
        ModuleDesc {
            name: "s".into(),
            version: 1,
            components: vec![
                describe_type::<GameState>(),
                describe_type::<Health>(),
                describe_type::<Seen>(),
            ],
            processors,
            subsystems: vec![SubsystemDesc::game_instance::<GameState>()],
            ..ModuleDesc::default()
        }
    }

    fn run(name: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        match name {
            "s.read" => {
                let state: GameState = ctx.subsystem()?;
                ctx.log(&format!("score {} by {:?}", state.score, state.adds));
                Ok(())
            }
            "s.sneak" => {
                let state: GameState = ctx.subsystem()?;
                if state.score >= 6 {
                    ctx.set_subsystem(&GameState::default())?;
                }
                Ok(())
            }
            "s.watch" => {
                let health = ctx.lookup::<Health>()?;
                let mut seen: Vec<Seen> = ctx.read()?;
                for s in &mut seen {
                    let found = s.target.map(|id| health.get(id)).transpose()?.flatten();
                    s.hp = found.map_or(-1.0, |h| h.hp);
                }
                ctx.write(&seen)
            }
            writer => {
                let mut state: GameState = ctx.subsystem()?;
                state.score += 1;
                state.adds.push(writer.to_owned());
                ctx.set_subsystem(&state)
            }
        }
    }
}

fn load() -> Arc<dyn ScriptModule> {
    TestBackend::new()
        .link::<Game>()
        .load(&ModuleSource::Linked("s".into()))
        .unwrap()
}

fn messages(rig: &Rig) -> Vec<String> {
    rig.host.logs().into_iter().map(|l| l.message).collect()
}

fn state(rig: &Rig) -> serde_json::Value {
    let id = subsystem_entity(&rig.world, &rig.registry, "s.GameState")
        .unwrap()
        .unwrap();
    rig.get(id, "s.GameState").unwrap()
}

#[test]
fn chained_writers_see_each_other_and_a_later_reader_sees_them_all() {
    let mut rig = Rig::with_host(load(), 8, &[], |_| {});
    rig.step(2);
    assert_eq!(
        messages(&rig),
        [
            "score 3 by [\"s.add_a\", \"s.add_b\", \"s.add_c\"]",
            "score 6 by [\"s.add_a\", \"s.add_b\", \"s.add_c\", \"s.add_a\", \"s.add_b\", \"s.add_c\"]",
        ]
    );
    let faults = rig.host.faults();
    assert_eq!(faults.len(), 1, "{faults:?}");
    assert_eq!(faults[0].processor, "s.sneak");
    assert!(
        faults[0]
            .fault
            .to_string()
            .contains("did not declare as a write"),
        "{}",
        faults[0].fault
    );
    assert_eq!(
        state(&rig)["score"],
        json!(6),
        "the undeclared write changed nothing"
    );
}

#[test]
fn readers_and_writers_of_a_subsystem_never_share_a_wave() {
    let rig = Rig::with_host(load(), 8, &[], |_| {});
    let waves = rig.sim.schedule().waves();
    for (_, phase) in &waves {
        for wave in phase {
            let touching = wave
                .iter()
                .filter(|p| WRITERS.contains(p) || **p == "s.read")
                .count();
            assert!(touching <= 1, "{wave:?}");
        }
    }
}

#[test]
fn a_lookup_reads_other_entities_by_id() {
    let mut rig = Rig::with_host(load(), 1, &[], |_| {});
    let a = rig.spawn(&[("s.Health", json!({"hp": 4.0}))]);
    let gone = rig.spawn(&[("s.Seen", json!({}))]);
    let watcher = rig.spawn(&[("s.Seen", json!({"target": a}))]);
    let blind = rig.spawn(&[("s.Seen", json!({"target": gone}))]);
    rig.step(1);
    assert_eq!(rig.get(watcher, "s.Seen").unwrap()["hp"], json!(4.0));
    assert_eq!(rig.get(blind, "s.Seen").unwrap()["hp"], json!(-1.0));
}

#[test]
fn a_scene_authored_subsystem_is_kept_and_two_are_refused() {
    let mut registry = TypeRegistry::default();
    concordia_terra_sim::register(&mut registry).unwrap();
    ScriptHost::load(load(), &mut registry, HostConfig::default()).unwrap();
    let mut world = World::new();
    let mut ids = concordia_core::id::DeterministicIdGen::new(5);
    let authored = world.spawn(&mut ids).unwrap();
    world
        .set_json(authored, "s.GameState", json!({"score": 40}), &registry)
        .unwrap();
    assert_eq!(spawn_subsystems(&mut world, &registry).unwrap(), [authored]);
    assert_eq!(
        world.get_json(authored, "s.GameState").unwrap()["score"],
        json!(40)
    );
    let second = world.spawn(&mut ids).unwrap();
    world
        .set_json(second, "s.GameState", json!({}), &registry)
        .unwrap();
    let err = spawn_subsystems(&mut world, &registry).unwrap_err();
    assert!(err.to_string().contains("2 entities"), "{err}");

    let mut fresh = World::new();
    let spawned = spawn_subsystems(&mut fresh, &registry).unwrap();
    assert_eq!(spawned, [subsystem_id("s.GameState").unwrap()]);
    assert_eq!(
        spawn_subsystems(&mut fresh, &registry).unwrap(),
        spawned,
        "idempotent"
    );
}

/// Reads a component no module declared as a subsystem.
struct Wrong;

impl Module for Wrong {
    fn describe() -> ModuleDesc {
        ModuleDesc {
            name: "w".into(),
            version: 1,
            components: vec![describe_type::<Health>()],
            processors: vec![
                processor("w.p", Phase::PostPhysics)
                    .reads_subsystem::<Health>()
                    .build(),
            ],
            ..ModuleDesc::default()
        }
    }

    fn run(_: &str, _: &mut RunCtx<'_>) -> Result<(), String> {
        Ok(())
    }
}

#[test]
fn bad_declarations_are_refused_with_the_reason() {
    let mut registry = TypeRegistry::default();
    concordia_terra_sim::register(&mut registry).unwrap();
    let module = TestBackend::new()
        .link::<Wrong>()
        .load(&ModuleSource::Linked("w".into()))
        .unwrap();
    let host = ScriptHost::load(module, &mut registry, HostConfig::default()).unwrap();
    let err = host.processors(&registry, &Default::default()).unwrap_err();
    assert!(matches!(err, ScriptError::Subsystem { .. }), "{err}");
    assert!(err.to_string().contains("no module declares it"), "{err}");

    let err = declare_subsystem(&mut registry, "s.Nope", SubsystemScope::World).unwrap_err();
    assert!(err.to_string().contains("not a registered type"), "{err}");
    declare_subsystem(&mut registry, "s.Health", SubsystemScope::World).unwrap();
    assert_eq!(
        concordia_script::subsystem_scope(&registry, "s.Health"),
        Some(SubsystemScope::World),
        "a native module can declare one too"
    );
}

#[test]
fn a_lookup_of_ten_thousand_entities_stays_cheap() {
    let mut rig = Rig::with_host(load(), 8, &[], |_| {});
    let targets: Vec<EntityId> = (0..10_000)
        .map(|i| rig.spawn(&[("s.Health", json!({"hp": i as f32}))]))
        .collect();
    for id in targets.iter().step_by(10) {
        rig.spawn(&[("s.Seen", json!({"target": id}))]);
    }
    rig.step(1);
    let start = Instant::now();
    rig.step(10);
    let per_tick = start.elapsed() / 10;
    // A debug build copies 10,000 rows and indexes them once per tick.
    assert!(per_tick < Duration::from_millis(250), "{per_tick:?} a tick");
}
