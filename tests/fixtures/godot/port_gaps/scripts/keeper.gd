extends Node
## Keeps the player's progress in a save slot and the volume in the settings.

const SAVE_PATH := "user://progress.json"
const SETTINGS_PATH := "user://settings.cfg"

var progress := {"stones": 0}


func _ready() -> void:
	if FileAccess.file_exists(SAVE_PATH):
		var file: FileAccess = FileAccess.open(SAVE_PATH, FileAccess.READ)
		progress = JSON.parse_string(file.get_as_text())
		file.close()


func save_progress() -> void:
	var file: FileAccess = FileAccess.open(SAVE_PATH, FileAccess.WRITE)
	file.store_string(JSON.stringify(progress))
	file.close()


func save_volume(volume: float) -> void:
	var config := ConfigFile.new()
	config.set_value("audio", "volume", volume)
	config.save(SETTINGS_PATH)
