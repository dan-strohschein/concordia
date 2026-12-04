//! `maps/godot-api.map.ron` and `maps/idioms.ron` (M5 5.7): unique keys, valid statuses, and
//! every engine target exists in the reflection registry or the WIT world.

use std::num::NonZeroU32;
use std::sync::Arc;

use concordia_api::{Engine, EngineConfig, EngineModule};
use concordia_translate::maps::{ApiStatus, EngineTarget, MapProblem, Maps, WitWorld, validate};

/// The registry of a project with the gameplay modules a translation targets.
fn engine() -> (tempfile::TempDir, Engine) {
    let dir = tempfile::tempdir().unwrap();
    let mut config = EngineConfig::new(dir.path());
    let modules: Vec<Arc<dyn EngineModule>> = vec![
        Arc::new(concordia_physics::PhysicsModule::new(Default::default())),
        Arc::new(concordia_nav::NavModule::with_plans_per_tick(
            NonZeroU32::new(4).unwrap(),
        )),
        Arc::new(concordia_anim::AnimModule::new()),
        Arc::new(concordia_ui::UiModule::new()),
    ];
    config.modules = modules;
    let engine = Engine::new(config).unwrap();
    (dir, engine)
}

fn wit() -> WitWorld {
    let text = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../wit/concordia-game/world.wit"),
    )
    .unwrap();
    WitWorld::parse(&text).unwrap()
}

#[test]
fn mapping_tables_validate_against_reflect_schema() {
    let maps = Maps::builtin().unwrap();
    let (_dir, engine) = engine();
    let problems = validate(&maps, engine.registry(), &wit());
    assert!(problems.is_empty(), "{problems:#?}");
    assert!(maps.api.entries.len() >= 30, "{}", maps.api.entries.len());
    assert!(
        maps.idioms.idioms.len() >= 14,
        "{}",
        maps.idioms.idioms.len()
    );
    for e in &maps.api.entries {
        // Global functions map to Rust's own (`clampi` → `i64::clamp`).
        if e.status == ApiStatus::Mapped && !e.godot.starts_with('@') {
            assert!(
                e.engine.iter().any(|t| !matches!(t, EngineTarget::Rust(_))),
                "{}: a mapped entry names a checked engine target",
                e.godot
            );
        }
    }
    for key in [
        "signal",
        "await_timer",
        "await_signal",
        "onready",
        "export",
        "group",
        "autoload",
        "queue_free",
        "ready",
        "process",
        "physics_process",
        "time_scale",
        "tween",
        "timer",
    ] {
        assert!(maps.idioms.get(key).is_some(), "idiom {key}");
    }
}

#[test]
fn validation_reports_duplicates_unknown_targets_and_bad_classes() {
    let (_dir, engine) = engine();
    let mut maps = Maps::builtin().unwrap();
    let mut dup = maps.api.entries[0].clone();
    dup.notes = "again".into();
    maps.api.entries.push(dup.clone());
    let mut ghost = maps.api.entries[0].clone();
    ghost.godot = "Node.ghost".into();
    ghost.engine = vec![
        EngineTarget::Component("NoSuchComponent".into()),
        EngineTarget::Wit("command.teleport".into()),
    ];
    maps.api.entries.push(ghost);
    let mut orphan = maps.api.entries[0].clone();
    orphan.godot = "NoSuchClass.method".into();
    maps.api.entries.push(orphan);
    let mut idiom = maps.idioms.idioms[0].clone();
    idiom.engine = vec![EngineTarget::Component("Nope".into())];
    maps.idioms.idioms.push(idiom);
    let problems = validate(&maps, engine.registry(), &wit());
    let has = |f: &dyn Fn(&MapProblem) -> bool| problems.iter().any(f);
    assert!(
        has(&|p| matches!(p, MapProblem::Duplicate { key } if *key == dup.godot)),
        "{problems:#?}"
    );
    assert!(has(
        &|p| matches!(p, MapProblem::UnknownTarget { target, .. } if target.contains("NoSuchComponent"))
    ));
    assert!(has(
        &|p| matches!(p, MapProblem::UnknownTarget { target, .. } if target.contains("command.teleport"))
    ));
    assert!(has(
        &|p| matches!(p, MapProblem::UnknownClass { key } if key == "NoSuchClass.method")
    ));
}

#[test]
fn wit_world_names_records_fields_cases_and_funcs() {
    let w = wit();
    for name in [
        "command.despawn",
        "command.signal",
        "tick-context.dt",
        "tick-context.seed",
        "phase.physics",
        "phase.presentation",
        "host.log",
        "gameplay.run",
    ] {
        assert!(w.contains(name), "{name}");
    }
    assert!(!w.contains("command.teleport"));
    assert!(WitWorld::parse("interface x {").is_err());
}

#[test]
fn examples_in_the_maps_are_compiled_as_doc_tests() {
    let maps = Maps::builtin().unwrap();
    let doc = concordia_translate::maps::examples_markdown(&maps);
    let committed = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("maps/examples.md"),
    )
    .unwrap();
    assert_eq!(
        committed, doc,
        "maps/examples.md is generated from the maps' examples (doc tests compile it); \
         regenerate it with `cargo run -p concordia-translate --example write_examples`"
    );
    let examples = maps
        .api
        .entries
        .iter()
        .filter_map(|e| e.example.as_ref())
        .count();
    assert!(examples >= 3, "{examples}");
}
