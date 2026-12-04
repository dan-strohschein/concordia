# The sample captures (M5 5.3): run from oracle.gd with `--sample <kind>` while Godot's project
# is the Godot sample (`--path examples/godot-sample`), so this script lives outside the project.
#   scene_bounds: every scene's nodes as authored (processing off): class, global transform
#                 (Node3D), world AABB (VisualInstance3D)
#   probe:        facts a headless `--script` run reads from the project (outline OQ13, D8)
#   trace:        the main scene at a fixed 60 Hz with its scripted input, sampled every 10th
#                 physics frame and on event frames (positions, the pickup, the door, the score
#                 and the character's locomotion state)
#   anim_tree:    the Player's AnimationTree alone (the scene's processing off), stepped by manual
#                 advance at `anim_tree.spec.json`'s fps with its parameter script, every bone's
#                 local pose sampled every `every` ticks (M5 5.5's imported-graph oracle)
# Each returns a Dictionary (an "error" key on failure). Deterministic: no clocks, no randomness
# but a seeded RandomNumberGenerator.
extends RefCounted

const KINDS = ["scene_bounds", "probe", "trace", "anim_tree"]
const ANIM_TREE_SPEC = "anim_tree.spec.json"
const TRACE_FRAMES = 300
const TRACE_EVERY = 10
const MAIN_SCENE = "res://scenes/grove.tscn"
const RNG_SEED = 12345


## Runs capture `kind` in `tree`; returns its result.
func run(kind: String, tree: SceneTree, script_path: String) -> Dictionary:
	match kind:
		"scene_bounds":
			return await _scene_bounds(tree)
		"probe":
			return await _probe(tree, script_path)
		"trace":
			return await _trace(tree)
		"anim_tree":
			return await _anim_tree(tree, script_path)
	return {"error": "unknown sample capture %s (known: %s)" % [kind, KINDS]}


# ---- scene_bounds -------------------------------------------------------------------------

func _scene_bounds(tree: SceneTree) -> Dictionary:
	var scenes := {}
	for path in _scene_files("res://"):
		var packed := load(path) as PackedScene
		if packed == null:
			return {"error": "can't load %s" % path}
		var scene := packed.instantiate()
		# The authored pose: no script, physics or animation may move a node before the capture.
		scene.process_mode = Node.PROCESS_MODE_DISABLED
		tree.root.add_child(scene)
		await tree.process_frame
		scenes[path] = _nodes(scene)
		scene.free()
	return {"scenes": scenes}


func _scene_files(dir: String) -> PackedStringArray:
	var out := PackedStringArray()
	for sub in DirAccess.get_directories_at(dir):
		if not sub.begins_with("."):
			out.append_array(_scene_files(dir.path_join(sub)))
	for file in DirAccess.get_files_at(dir):
		if file.ends_with(".tscn"):
			out.append(dir.path_join(file))
	out.sort()
	return out


func _nodes(scene: Node) -> Dictionary:
	var out := {}
	var stack: Array[Node] = [scene]
	while not stack.is_empty():
		var node: Node = stack.pop_back()
		out[str(scene.get_path_to(node))] = _node(node)
		stack.append_array(node.get_children())
	return out


func _node(node: Node) -> Dictionary:
	var out := {"class": node.get_class(), "transform": null, "aabb": null}
	if node is Node3D:
		out["transform"] = _transform(node.global_transform)
	if node is VisualInstance3D:
		var box: AABB = node.global_transform * node.get_aabb()
		out["aabb"] = [box.position.x, box.position.y, box.position.z, box.size.x, box.size.y, box.size.z]
	return out


func _transform(t: Transform3D) -> Array:
	var b := t.basis
	return [b.x.x, b.x.y, b.x.z, b.y.x, b.y.y, b.y.z, b.z.x, b.z.y, b.z.z, t.origin.x, t.origin.y, t.origin.z]


# ---- probe --------------------------------------------------------------------------------

func _probe(tree: SceneTree, script_path: String) -> Dictionary:
	var out := {
		"script": script_path.get_file(),
		"script_outside_project": not script_path.begins_with("res://"),
		"project": ProjectSettings.get_setting("application/config/name"),
		"main_scene": ProjectSettings.get_setting("application/run/main_scene"),
		"physics_ticks_per_second": Engine.physics_ticks_per_second,
		"physics_engine": ProjectSettings.get_setting("physics/3d/physics_engine"),
		"autoloads": _autoloads(),
		"autoload_nodes": _autoload_nodes(tree),
		"input_actions": _input_actions(),
		"layer_names": _layer_names(),
		"global_classes": _global_classes(),
		"rng": _rng(),
	}
	out["navigation_path"] = await _navigation_path(tree)
	return out


func _autoloads() -> Dictionary:
	var out := {}
	for property in ProjectSettings.get_property_list():
		var name: String = property["name"]
		if name.begins_with("autoload/"):
			out[name.trim_prefix("autoload/")] = ProjectSettings.get_setting(name)
	return out


func _autoload_nodes(tree: SceneTree) -> Array:
	var out := []
	for child in tree.root.get_children():
		out.append("%s (%s)" % [child.name, child.get_class()])
	out.sort()
	return out


func _input_actions() -> Dictionary:
	var out := {}
	for action in InputMap.get_actions():
		if str(action).begins_with("ui_"):
			continue
		var events := []
		for event in InputMap.action_get_events(action):
			events.append(event.as_text())
		out[str(action)] = events
	return out


func _layer_names() -> Dictionary:
	var out := {}
	for i in range(1, 33):
		var name: String = ProjectSettings.get_setting("layer_names/3d_physics/layer_%d" % i, "")
		if name != "":
			out[str(i)] = name
	return out


func _global_classes() -> Array:
	var out := []
	for entry in ProjectSettings.get_global_class_list():
		out.append({"class": entry["class"], "base": entry["base"], "path": entry["path"]})
	return out


## PCG32 output for a fixed seed: the sequence a translated RandomNumberGenerator must match.
func _rng() -> Dictionary:
	var rng := RandomNumberGenerator.new()
	rng.seed = RNG_SEED
	var ints := []
	for i in 8:
		ints.append(rng.randi())
	var floats := []
	for i in 4:
		floats.append(rng.randf())
	# M5 5.7: the ranged draws GodotRng mirrors (after the plain ones, which stay unchanged).
	var int_ranges := []
	for i in 6:
		int_ranges.append(rng.randi_range(-10, 10))
	var reversed := []
	for i in 3:
		reversed.append(rng.randi_range(5, -5))
	var float_ranges := []
	for i in 4:
		float_ranges.append(rng.randf_range(-2.5, 7.5))
	return {
		"seed": RNG_SEED,
		"randi_range_equal": _randi_range_equal(),
		"randi_range_threshold": _randi_range_threshold(),
		"randi": ints,
		"randf": floats,
		"randi_range": {"from": -10, "to": 10, "values": int_ranges},
		"randi_range_reversed": {"from": 5, "to": -5, "values": reversed},
		"randf_range": {"from": -2.5, "to": 7.5, "values": float_ranges},
	}


## `randi_range(5, 5)` on a fresh generator, and the draw after it (does an equal range draw?).
func _randi_range_equal() -> Dictionary:
	var rng := RandomNumberGenerator.new()
	rng.seed = RNG_SEED
	var value := rng.randi_range(5, 5)
	return {"from": 5, "to": 5, "value": value, "next": rng.randi()}


## A range whose rejection threshold equals the generator's next draw: with a span of
## 2^32 - r values, the threshold (2^32 - span) % span is r, so the draw sits exactly on it.
func _randi_range_threshold() -> Dictionary:
	var rng := RandomNumberGenerator.new()
	var seed := RNG_SEED
	var r := 0
	while true:
		rng.seed = seed
		var start := rng.state
		r = rng.randi()
		rng.state = start
		if r > 0 and r < 2147483648:
			break
		seed += 1
	var from := -2147483648
	var to := from + (4294967296 - r) - 1
	var value := rng.randi_range(from, to)
	return {"seed": seed, "draw": r, "from": from, "to": to, "value": value, "next": rng.randi()}


## The navigation path from the player's start to the far side of the wall, on the grove's mesh.
func _navigation_path(tree: SceneTree) -> Array:
	var scene := (load(MAIN_SCENE) as PackedScene).instantiate()
	tree.root.add_child(scene)
	await tree.physics_frame  # the root enters the world after _initialize
	var map: RID = scene.get_world_3d().navigation_map
	for i in 10:  # the map syncs its regions on a physics frame
		if NavigationServer3D.map_get_iteration_id(map) > 1:
			break
		await tree.physics_frame
	var path := NavigationServer3D.map_get_path(map, Vector3(0, 0, 6), Vector3(0, 0, -9), true)
	scene.free()
	var out := []
	for p in path:
		out.append([p.x, p.y, p.z])
	return out


# ---- trace --------------------------------------------------------------------------------

func _trace(tree: SceneTree) -> Dictionary:
	var scene := (load(MAIN_SCENE) as PackedScene).instantiate()
	var sampler := TraceSampler.new()
	sampler.scene = scene
	tree.root.add_child(scene)
	tree.root.add_child(sampler)
	await sampler.done
	await tree.process_frame  # leave the sampler's signal emission before freeing it
	var samples := sampler.samples
	sampler.free()
	scene.free()
	return {"hz": Engine.physics_ticks_per_second, "frames": TRACE_FRAMES, "every": TRACE_EVERY, "samples": samples}


## Samples the grove after every other node's physics tick.
class TraceSampler extends Node:
	signal done
	var scene: Node
	var samples: Array = []
	var _frame: int = 0
	var _events: PackedStringArray = PackedStringArray()

	func _ready() -> void:
		process_physics_priority = 1000
		var game_state: Node = get_tree().root.get_node("GameState")
		game_state.score_changed.connect(func(_s: int) -> void: _events.append("score_changed"))
		scene.get_node("Gem").collected.connect(func() -> void: _events.append("pickup_collected"))
		scene.get_node("Door").opened.connect(func() -> void: _events.append("door_opened"))

	func _physics_process(_delta: float) -> void:
		_frame += 1
		if _frame % TRACE_EVERY == 0 or not _events.is_empty():
			samples.append(_sample())
		_events = PackedStringArray()
		if _frame == TRACE_FRAMES:
			set_physics_process(false)
			done.emit()

	func _sample() -> Dictionary:
		var player: Node3D = scene.get_node("Player")
		var pickup: Node = scene.get_node("Gem")
		var gem: Node3D = pickup.get_node("Gem")
		var p := player.global_position
		return {
			"frame": _frame,
			"events": Array(_events),
			"player": [p.x, p.y, p.z],
			"pickup_bob": gem.position.y,
			"pickup_yaw": gem.rotation.y,
			"pickup_active": pickup.active,
			"door_yaw": scene.get_node("Door/Hinge").rotation.y,
			"anim_state": str(scene.get_node("Player/AnimationTree").get("parameters/locomotion/playback").get_current_node()),
			"score": get_tree().root.get_node("GameState").score,
		}


# ---- anim_tree ----------------------------------------------------------------------------

func _anim_tree(tree: SceneTree, script_path: String) -> Dictionary:
	var spec_path := script_path.get_base_dir().path_join(ANIM_TREE_SPEC)
	var spec = JSON.parse_string(FileAccess.get_file_as_string(spec_path))
	if typeof(spec) != TYPE_DICTIONARY:
		return {"error": "%s is not a JSON object" % spec_path}
	var scene := (load(MAIN_SCENE) as PackedScene).instantiate()
	# Only the tree moves: no scripts, physics or navigation drive its parameters.
	scene.process_mode = Node.PROCESS_MODE_DISABLED
	tree.root.add_child(scene)
	await tree.process_frame
	var anim: AnimationTree = scene.get_node("Player/AnimationTree")
	var skeleton: Skeleton3D = scene.get_node("Player/Character/Skeleton3D")
	anim.callback_mode_process = AnimationMixer.ANIMATION_CALLBACK_MODE_PROCESS_MANUAL
	# As the graph cases do: a zero advance lines Godot's timeline up with the engine's (README).
	anim.advance(0.0)
	var dt := 1.0 / float(spec["fps"])
	var every := int(spec["every"])
	var samples := []
	for tick in range(1, int(spec["ticks"]) + 1):
		for entry in spec["script"]:
			if int(entry["tick"]) != tick:
				continue
			var sets: Dictionary = entry["set"]
			for path in sets:
				anim.set(path, _godot_value(sets[path]))
		anim.advance(dt)
		if tick % every == 0:
			samples.append({"tick": tick, "bones": _bone_poses(skeleton)})
	scene.free()
	return {"case": "anim_tree", "fps": int(spec["fps"]), "samples": samples}


## JSON numbers are floats; whole ones are Godot ints (the one-shot `request` enum).
func _godot_value(value):
	if typeof(value) == TYPE_FLOAT and value == floor(value):
		return int(value)
	return value


## Every bone's local pose by name.
func _bone_poses(skeleton: Skeleton3D) -> Dictionary:
	var out := {}
	for i in skeleton.get_bone_count():
		var t := skeleton.get_bone_pose_position(i)
		var r := skeleton.get_bone_pose_rotation(i)
		var s := skeleton.get_bone_pose_scale(i)
		out[skeleton.get_bone_name(i)] = {"t": [t.x, t.y, t.z], "r": [r.x, r.y, r.z, r.w], "s": [s.x, s.y, s.z]}
	return out
