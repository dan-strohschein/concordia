//! M21 21.26 acceptance: a GDScript save manager (FileAccess, DirAccess, JSON and ConfigFile on
//! `user://`, read in `_ready`) resolves every one of those calls to a `Mapped` entry onto the
//! save API, and no read's rule defers its answer: reads are synchronous.

use concordia_translate::gdscript::{ApiStatus, structure};
use concordia_translate::maps::Maps;

const SAVES: &str = r#"extends Node

const SAVE_PATH := "user://slot1.json"
const SETTINGS_PATH := "user://settings.cfg"

var progress := {"gold": 10, "level": 3}
var volume := 1.0

func _ready() -> void:
	volume = load_volume()
	var saved := load_game()
	if not saved.is_empty():
		progress = saved

func save_game() -> void:
	var file: FileAccess = FileAccess.open(SAVE_PATH, FileAccess.WRITE)
	file.store_string(JSON.stringify(progress))
	file.close()

func load_game() -> Dictionary:
	if not FileAccess.file_exists(SAVE_PATH):
		return {}
	var file: FileAccess = FileAccess.open(SAVE_PATH, FileAccess.READ)
	var text := file.get_as_text()
	file.close()
	var data = JSON.parse_string(text)
	return data

func list_saves() -> Array:
	var names := []
	var dir: DirAccess = DirAccess.open("user://")
	dir.list_dir_begin()
	var name := dir.get_next()
	while name != "":
		names.append(name)
		name = dir.get_next()
	dir.list_dir_end()
	return names

func delete_save() -> void:
	var dir: DirAccess = DirAccess.open("user://")
	dir.remove("slot1.json")

func save_settings(volume: float) -> void:
	var config := ConfigFile.new()
	config.load(SETTINGS_PATH)
	config.set_value("audio", "volume", volume)
	config.save(SETTINGS_PATH)

func load_volume() -> float:
	var config := ConfigFile.new()
	if config.load(SETTINGS_PATH) != OK:
		return 1.0
	if not config.has_section_key("audio", "volume"):
		return 1.0
	return config.get_value("audio", "volume", 1.0)
"#;

const CLASSES: [&str; 4] = ["FileAccess", "DirAccess", "JSON", "ConfigFile"];

#[test]
fn a_gdscript_save_manager_translates_as_mapped() {
    let maps = Maps::builtin().unwrap();
    let s = structure(SAVES, &maps.api).unwrap();
    assert!(s.errors.is_empty(), "{:?}", s.errors);
    let calls: Vec<_> = s
        .api_calls
        .iter()
        .filter(|c| CLASSES.contains(&c.godot.split('.').next().unwrap_or_default()))
        .collect();
    for expected in [
        "FileAccess.open",
        "FileAccess.store_string",
        "FileAccess.close",
        "FileAccess.file_exists",
        "FileAccess.get_as_text",
        "JSON.stringify",
        "JSON.parse_string",
        "DirAccess.open",
        "DirAccess.list_dir_begin",
        "DirAccess.get_next",
        "DirAccess.list_dir_end",
        "DirAccess.remove",
        "ConfigFile.new",
        "ConfigFile.load",
        "ConfigFile.set_value",
        "ConfigFile.save",
        "ConfigFile.has_section_key",
        "ConfigFile.get_value",
    ] {
        assert!(
            calls.iter().any(|c| c.godot == expected),
            "{expected} resolved: {calls:#?}"
        );
    }
    for call in &calls {
        assert_eq!(
            call.status,
            ApiStatus::Mapped,
            "{} at {:?}",
            call.godot,
            call.span
        );
    }
}

#[test]
fn save_reads_answer_at_once() {
    let maps = Maps::builtin().unwrap();
    for e in &maps.api.entries {
        let class = e.godot.split('.').next().unwrap_or_default();
        if !CLASSES.contains(&class) && !e.godot.starts_with("Resource") {
            continue;
        }
        let rule = e.rule.to_lowercase();
        for deferred in [
            "phase later",
            "next phase",
            "answer arrives",
            "then read the entity",
        ] {
            assert!(!rule.contains(deferred), "{}: {}", e.godot, e.rule);
        }
    }
}
