//! M21 21.32 acceptance: Godot autoloads map onto subsystems. A reader that reaches an autoload by
//! its bare name, by `get_node("/root/<Name>")`, `$"/root/<Name>"`, `root.get_node("<Name>")` or a
//! variable holding one resolves every call to the autoload's script (`Project`), never to
//! `Node.get_node`; its signals are mapped; the `Engine` singleton entries point at the subsystem
//! API.

use std::collections::BTreeMap;

use concordia_translate::gdscript::{
    ApiStatus, ProjectScope, ScriptMembers, Structure, structure, structure_in,
};
use concordia_translate::maps::{EngineTarget, Maps};

const AUTOLOAD: &str = "res://autoload/game_state.gd";

const GAME_STATE: &str = r#"extends Node

signal changed

var score := 0

func add_score(n: int) -> void:
	score += n
	changed.emit()
"#;

const READER: &str = r#"extends Node

@onready var state = get_node("/root/GameState")
var label_text := ""

func _ready() -> void:
	GameState.changed.connect(_on_changed)

func _physics_process(_delta: float) -> void:
	GameState.add_score(1)
	get_node("/root/GameState").add_score(2)
	$"/root/GameState".add_score(3)
	state.add_score(4)
	label_text = str(GameState.score)

func _on_changed() -> void:
	label_text = str(GameState.score)
"#;

fn scope() -> ProjectScope {
    let maps = Maps::builtin().unwrap();
    let own = structure(GAME_STATE, &maps.api).unwrap();
    ProjectScope {
        autoloads: BTreeMap::from([("GameState".to_owned(), AUTOLOAD.to_owned())]),
        scripts: BTreeMap::from([(AUTOLOAD.to_owned(), ScriptMembers::of(&own))]),
        ..ProjectScope::default()
    }
}

fn reader(source: &str) -> Structure {
    let maps = Maps::builtin().unwrap();
    structure_in(source, &maps.api, &scope(), "res://ui/hud.gd").unwrap()
}

#[test]
fn a_reader_of_an_autoload_resolves_every_access_to_its_script() {
    let s = reader(READER);
    assert!(s.errors.is_empty(), "{:?}", s.errors);
    let into_autoload: Vec<_> = s
        .api_calls
        .iter()
        .filter(|c| c.godot.ends_with(".add_score"))
        .collect();
    assert_eq!(into_autoload.len(), 4, "{:#?}", s.api_calls);
    for call in &into_autoload {
        assert_eq!(call.status, ApiStatus::Project, "{call:?}");
        assert_eq!(call.script.as_deref(), Some(AUTOLOAD), "{call:?}");
    }
    for call in &s.api_calls {
        assert!(
            matches!(call.status, ApiStatus::Mapped | ApiStatus::Project),
            "{} is {:?} at {:?}",
            call.godot,
            call.status,
            call.span
        );
        assert!(!call.godot.starts_with("Node.get_node"), "{call:?}");
    }
    assert!(
        s.api_calls
            .iter()
            .any(|c| c.godot == "Signal.connect" && c.status == ApiStatus::Mapped)
    );
}

#[test]
fn the_scene_root_forms_reach_the_autoload_too() {
    let s = reader(
        "extends Node\nfunc f() -> void:\n\tget_tree().root.get_node(\"GameState\").add_score(1)\n\tget_tree().root.get_node(\"/root/GameState\").add_score(2)\n",
    );
    let calls: Vec<_> = s
        .api_calls
        .iter()
        .filter(|c| c.godot.ends_with(".add_score"))
        .collect();
    assert_eq!(calls.len(), 2, "{:#?}", s.api_calls);
    assert!(calls.iter().all(|c| c.status == ApiStatus::Project));
    assert!(
        !s.api_calls
            .iter()
            .any(|c| c.godot.starts_with("Node.get_node"))
    );
}

#[test]
fn other_paths_and_unknown_names_stay_node_lookups() {
    let s = reader(
        "extends Node\nfunc f() -> void:\n\tget_node(\"/root/Nobody\").queue_free()\n\tget_node(\"Child\").queue_free()\n",
    );
    let lookups = s
        .api_calls
        .iter()
        .filter(|c| c.godot == "Node.get_node")
        .count();
    assert_eq!(lookups, 2, "{:#?}", s.api_calls);
    let maps = Maps::builtin().unwrap();
    let alone = structure(
        "extends Node\nfunc f():\n\tget_node(\"/root/GameState\")\n",
        &maps.api,
    )
    .unwrap();
    assert!(alone.api_calls.iter().any(|c| c.godot == "Node.get_node"));
}

#[test]
fn the_autoload_script_itself_translates_as_mapped() {
    let maps = Maps::builtin().unwrap();
    let s = structure_in(GAME_STATE, &maps.api, &scope(), AUTOLOAD).unwrap();
    assert!(!s.api_calls.is_empty());
    for call in &s.api_calls {
        assert_eq!(call.status, ApiStatus::Mapped, "{call:?}");
    }
}

#[test]
fn engine_singleton_entries_point_at_the_subsystem_api() {
    let maps = Maps::builtin().unwrap();
    let subsystem_targets = [
        "concordia_script_guest::RunCtx::subsystem",
        "concordia_script_guest::RunCtx::subsystem_id",
        "concordia_script_guest::ProcessorBuilder::reads_subsystem",
        "concordia_script_guest::ProcessorBuilder::writes_subsystem",
    ];
    for key in [
        "Engine.get_singleton",
        "Engine.has_singleton",
        "Engine.register_singleton",
        "Engine.unregister_singleton",
        "Engine.get_singleton_list",
    ] {
        let e = maps.api.entry(key).unwrap_or_else(|| panic!("{key}"));
        assert_eq!(e.idiom.as_deref(), Some("autoload"), "{key}");
        if key != "Engine.unregister_singleton" && key != "Engine.get_singleton_list" {
            assert!(
                e.engine.iter().any(|t| matches!(
                    t,
                    EngineTarget::Rust(p) if subsystem_targets.contains(&p.as_str())
                )),
                "{key}: {:?}",
                e.engine
            );
        }
    }
    assert_eq!(
        maps.api.entry("Engine.register_singleton").unwrap().status,
        ApiStatus::Mapped
    );
    let idiom = maps
        .idioms
        .idioms
        .iter()
        .find(|i| i.key == "autoload")
        .unwrap();
    for word in [
        "subsystem",
        "reads_subsystem",
        "writes_subsystem",
        "find_component",
    ] {
        assert!(idiom.rule.contains(word), "{word}");
    }
    assert!(idiom.example.is_some());
}
