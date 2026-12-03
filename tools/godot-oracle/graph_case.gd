# One graph case: builds the spec's Skeleton3D, its clips as Animations and its graph as an
# AnimationTree in code, steps it with manual advance(1 / fps), applies the per-tick script and
# samples the bones' local poses. Returns {"samples": [...]} or {"error": "..."}.
extends RefCounted

const BONE_PATH = "Skeleton3D:"
## Seconds per tick.
var _dt := 0.0
var _spec: Dictionary
var _nodes: Dictionary
var _parameters: Dictionary
## The parameters' current values (defaults, then the script's sets).
var _values := {}
## Float parameter → Godot property paths it drives directly.
var _floats := {}
## BlendN chains: [{"paths": [...], "weights": [...]}], amounts recomputed every tick.
var _chains := []
## Int parameter → [{"path": transition_request path, "inputs": [names]}].
var _transitions := {}
## Bool or trigger parameter → condition property paths.
var _conditions := {}
## Trigger parameter → one-shot requests: [{"path": request property path, "request": enum value}].
var _requests := {}
## Float parameter → TimeSeek seek_request property paths (written when set, read back after
## each advance: Godot resets a used request to -1).
var _seeks := {}
## Trigger parameter → transition-to-self request targets (M13 13.4).
var _self_requests := {}
## State machine node → its playback property path.
var _playbacks := {}
## Advance expressions read the parameters as properties of this node (the tree's
## `advance_expression_base_node`); a trigger reads true on the tick it fired.
var _expression_base: Node
## The last select value sent to each transition request path.
var _selected := {}
var _error := ""


func run(spec: Dictionary, scene_root: Node) -> Dictionary:
	_spec = spec
	var fps := float(spec.get("fps", 0))
	if fps <= 0.0:
		return {"error": "fps must be > 0"}
	_dt = 1.0 / fps
	var graph: Dictionary = spec.get("graph", {})
	_nodes = graph.get("nodes", {})
	_parameters = graph.get("parameters", {})
	var holder := Node3D.new()
	scene_root.add_child(holder)
	var result := _play(holder, graph)
	holder.queue_free()
	scene_root.remove_child(holder)
	if _error != "":
		return {"error": _error}
	return result


func _play(holder: Node3D, graph: Dictionary) -> Dictionary:
	var skeleton := _skeleton(_spec.get("skeleton", []))
	holder.add_child(skeleton)
	var library := AnimationLibrary.new()
	for name in _nodes:
		if _kind(name) == "Clip":
			var animation := _animation(name)
			if animation == null:
				return {}
			library.add_animation(name, animation)
	var tree := AnimationTree.new()
	tree.callback_mode_process = AnimationMixer.ANIMATION_CALLBACK_MODE_PROCESS_MANUAL
	tree.add_animation_library("", library)
	var root := _root_node(graph.get("root", ""), "parameters/")
	if _error != "":
		return {}
	tree.tree_root = root
	_expression_base = _expression_node()
	holder.add_child(_expression_base)
	holder.add_child(tree)
	tree.root_node = NodePath("..")
	tree.advance_expression_base_node = tree.get_path_to(_expression_base)
	_init_values()
	tree.active = true
	# Godot's first process after activation plays from time 0 and ignores its delta; Concordia's
	# first tick plays dt. A zero-length advance first lines the two timelines up, and sends each
	# transition node its first request (Godot plays no input until one arrives) (README).
	_apply_values(tree, [])
	tree.advance(0.0)
	return {"samples": _steps(tree, skeleton)}


func _steps(tree: AnimationTree, skeleton: Skeleton3D) -> Array:
	var sample: Dictionary = _spec.get("sample", {})
	var bones: Array = sample.get("bones", [])
	var ticks := int(_spec.get("ticks", 0))
	var wanted := {}
	for t in sample.get("ticks", range(1, ticks + 1)):
		wanted[int(t)] = true
	var samples := []
	for tick in range(1, ticks + 1):
		var fired := _apply_script(tree, tick)
		_apply_values(tree, fired)
		tree.advance(_dt)
		_clear_triggers(tree, fired)
		_read_seeks(tree)
		if wanted.has(tick):
			samples.append({"tick": tick, "bones": _pose(skeleton, bones)})
	return samples


func _pose(skeleton: Skeleton3D, bones: Array) -> Dictionary:
	var out := {}
	for bone in bones:
		var i := skeleton.find_bone(bone)
		if i < 0:
			_error = "sample names no bone %s" % bone
			return out
		var t := skeleton.get_bone_pose_position(i)
		var r := skeleton.get_bone_pose_rotation(i)
		var s := skeleton.get_bone_pose_scale(i)
		out[bone] = {"t": [t.x, t.y, t.z], "r": [r.x, r.y, r.z, r.w], "s": [s.x, s.y, s.z]}
	return out


# --- The skeleton and clips ---------------------------------------------------------------------

func _skeleton(bones: Array) -> Skeleton3D:
	var skeleton := Skeleton3D.new()
	skeleton.name = "Skeleton3D"
	for bone in bones:
		var i := skeleton.add_bone(bone["name"])
		if bone.get("parent") != null:
			skeleton.set_bone_parent(i, skeleton.find_bone(bone["parent"]))
		var r: Array = bone.get("rotation", [0, 0, 0, 1])
		# Scale first, then rotation (`scaled` would scale in the parent's axes, which mixes a
		# non-uniform scale into the rotation).
		var basis := Basis(Quaternion(r[0], r[1], r[2], r[3])) * Basis.from_scale(_vec3(bone.get("scale", [1, 1, 1])))
		skeleton.set_bone_rest(i, Transform3D(basis, _vec3(bone.get("translation", [0, 0, 0]))))
	skeleton.reset_bone_poses()
	return skeleton


func _animation(node: String) -> Animation:
	var body := _body(node)
	var clip := _clip(body["clip"])
	if clip.is_empty():
		_error = "node %s plays clip %s, which the spec lacks" % [node, body["clip"]]
		return null
	var animation := Animation.new()
	animation.length = float(clip["length"])
	animation.loop_mode = Animation.LOOP_LINEAR if body.get("looping", true) else Animation.LOOP_NONE
	for track in clip.get("tracks", []):
		_add_track(animation, track)
	return animation


func _add_track(animation: Animation, track: Dictionary) -> void:
	var types := {
		"translation": Animation.TYPE_POSITION_3D,
		"rotation": Animation.TYPE_ROTATION_3D,
		"scale": Animation.TYPE_SCALE_3D,
	}
	var t := animation.add_track(types[track["path"]])
	animation.track_set_path(t, NodePath(BONE_PATH + track["bone"]))
	animation.track_set_interpolation_type(t, Animation.INTERPOLATION_LINEAR)
	# Past the last key the value holds (as glTF does), never wrapping back to the first key.
	animation.track_set_interpolation_loop_wrap(t, false)
	var times: Array = track["times"]
	var values: Array = track["values"]
	for k in times.size():
		var v: Array = values[k]
		match track["path"]:
			"translation":
				animation.position_track_insert_key(t, times[k], _vec3(v))
			"rotation":
				animation.rotation_track_insert_key(t, times[k], Quaternion(v[0], v[1], v[2], v[3]))
			"scale":
				animation.scale_track_insert_key(t, times[k], _vec3(v))


func _clip(name: String) -> Dictionary:
	for clip in _spec.get("clips", []):
		if clip["name"] == name:
			return clip
	return {}


# --- The graph ----------------------------------------------------------------------------------

## Node `name` as the root of a tree or a state: a clip, a machine, or a blend tree holding it.
func _root_node(name: String, prefix: String) -> AnimationRootNode:
	match _kind(name):
		"Clip":
			return _animation_node(name)
		"StateMachine":
			return _machine(name, prefix)
		"":
			return null
	var blend_tree := AnimationNodeBlendTree.new()
	_add(blend_tree, name, prefix)
	blend_tree.connect_node("output", 0, name)
	return blend_tree


func _animation_node(name: String) -> AnimationNodeAnimation:
	var node := AnimationNodeAnimation.new()
	node.animation = name
	return node


## Adds node `name` (and everything it plays) to `blend_tree`, whose parameters are under `prefix`.
func _add(blend_tree: AnimationNodeBlendTree, name: String, prefix: String) -> void:
	var body := _body(name)
	var path := prefix + name + "/"
	var inputs: Array = []
	var node: AnimationNode
	match _kind(name):
		"Clip":
			node = _animation_node(name)
		"StateMachine":
			node = _machine(name, path)
		"Blend2":
			node = AnimationNodeBlend2.new()
			# Both inputs advance at every weight, as Concordia's do (Godot's sync = true).
			node.sync = true
			_filter(node, body.get("filter", []))
			_bind(_floats, body["amount"], path + "blend_amount")
			inputs = [body["a"], body["b"]]
		"BlendN":
			_blend_n(blend_tree, name, prefix, body)
			return
		"OneShot":
			node = _one_shot(body, path)
			inputs = [body["base"], body["shot"]]
		"TimeScale":
			node = AnimationNodeTimeScale.new()
			_bind(_floats, body["scale"], path + "scale")
			inputs = [body["input"]]
		"TimeSeek":
			node = AnimationNodeTimeSeek.new()
			node.explicit_elapse = body.get("explicit_elapse", true)
			_bind(_seeks, body["seek_request"], path + "seek_request")
			inputs = [body["input"]]
		"Transition":
			node = _transition(body, path)
			for input in body["inputs"]:
				inputs.append(input["node"])
		_:
			_error = "node %s has an unknown kind %s" % [name, _kind(name)]
			return
	blend_tree.add_node(name, node)
	for i in inputs.size():
		_add(blend_tree, inputs[i], prefix)
		blend_tree.connect_node(name, i, inputs[i])


## Godot has no N-way blend: a chain of Blend2 nodes whose amounts are w_i / (w_0 + … + w_i)
## gives each input its normalized weight.
func _blend_n(blend_tree: AnimationNodeBlendTree, name: String, prefix: String, body: Dictionary) -> void:
	var inputs: Array = body["inputs"]
	if inputs.size() < 2:
		_error = "BlendN %s needs at least two inputs for the oracle" % name
		return
	for input in inputs:
		_add(blend_tree, input, prefix)
	var previous: String = inputs[0]
	var paths := []
	for i in range(1, inputs.size()):
		var link := name if i == inputs.size() - 1 else "%s__%d" % [name, i]
		var blend := AnimationNodeBlend2.new()
		blend.sync = true
		blend_tree.add_node(link, blend)
		blend_tree.connect_node(link, 0, previous)
		blend_tree.connect_node(link, 1, inputs[i])
		paths.append(prefix + link + "/blend_amount")
		previous = link
	_chains.append({"paths": paths, "weights": body["weights"]})


func _one_shot(body: Dictionary, path: String) -> AnimationNodeOneShot:
	var node := AnimationNodeOneShot.new()
	# The base keeps advancing under a full-weight shot, as Concordia's does (Godot's sync = true).
	node.sync = true
	node.fadein_time = float(body.get("fade_in", 0.0))
	node.fadeout_time = float(body.get("fade_out", 0.0))
	node.fadein_curve = _fade_curve(body.get("fade_in_curve", "Linear"))
	node.fadeout_curve = _fade_curve(body.get("fade_out_curve", "Linear"))
	# The format's default is true (ADR-0281, Unreal's); Godot's own default is false.
	node.break_loop_at_end = body.get("break_loop_at_end", true)
	# `mix: Add` (13.3b) adds the shot's offset from the rest over the base; `Blend` is the default.
	if body.get("mix", "Blend") == "Add":
		node.mix_mode = AnimationNodeOneShot.MIX_MODE_ADD
	_filter(node, body.get("filter", []))
	# M13 13.2: the requests besides fire, abort-on-reset and autorestart (random delays aren't
	# reproducible in Godot, so cases use none).
	node.abort_on_reset = body.get("abort_on_reset", false)
	node.autorestart = body.get("autorestart", false)
	node.autorestart_delay = float(body.get("autorestart_delay", 1.0))
	node.autorestart_random_delay = float(body.get("autorestart_random_delay", 0.0))
	_bind(_requests, body["request"], {"path": path + "request", "request": AnimationNodeOneShot.ONE_SHOT_REQUEST_FIRE})
	for key in [["fade_out_request", AnimationNodeOneShot.ONE_SHOT_REQUEST_FADE_OUT], ["abort", AnimationNodeOneShot.ONE_SHOT_REQUEST_ABORT]]:
		if body.get(key[0]) != null:
			_bind(_requests, body[key[0]], {"path": path + "request", "request": key[1]})
	return node


func _transition(body: Dictionary, path: String) -> AnimationNodeTransition:
	var node := AnimationNodeTransition.new()
	var names := []
	for i in body["inputs"].size():
		var input: Dictionary = body["inputs"][i]
		node.add_input(input["node"])
		node.set_input_reset(i, input.get("reset", true))
		node.set_input_break_loop_at_end(i, input.get("break_loop_at_end", true))
		node.set_input_as_auto_advance(i, input.get("auto_advance", false))
		names.append(input["node"])
	node.xfade_time = float(body.get("xfade", 0.0))
	node.xfade_curve = _fade_curve(body.get("curve", "Linear"))
	node.allow_transition_to_self = body.get("allow_transition_to_self", false)
	var request := {"path": path + "transition_request", "inputs": names, "index": path + "current_index"}
	_bind(_transitions, body["select"], request)
	if body.get("request") != null:
		_bind(_self_requests, body["request"], {"path": request["path"], "state": path + "current_state"})
	return node


func _machine(name: String, prefix: String) -> AnimationNodeStateMachine:
	var body := _body(name)
	var machine := AnimationNodeStateMachine.new()
	var states: Dictionary = body["states"]
	for state in states:
		machine.add_node(state, _root_node(states[state], prefix + state + "/"))
	var start := AnimationNodeStateMachineTransition.new()
	start.advance_mode = AnimationNodeStateMachineTransition.ADVANCE_MODE_AUTO
	machine.add_transition("Start", body["start"], start)
	for t in body.get("transitions", []):
		if machine.has_transition(t["from"], t["to"]):
			_error = "machine %s: Godot allows one transition %s -> %s" % [name, t["from"], t["to"]]
			return machine
		machine.add_transition(t["from"], t["to"], _state_transition(t, prefix))
	_playbacks[name] = prefix + "playback"
	return machine


func _state_transition(t: Dictionary, prefix: String) -> AnimationNodeStateMachineTransition:
	var switches := {
		"Immediate": AnimationNodeStateMachineTransition.SWITCH_MODE_IMMEDIATE,
		"Sync": AnimationNodeStateMachineTransition.SWITCH_MODE_SYNC,
		"AtEnd": AnimationNodeStateMachineTransition.SWITCH_MODE_AT_END,
	}
	var advances := {
		"Disabled": AnimationNodeStateMachineTransition.ADVANCE_MODE_DISABLED,
		"Enabled": AnimationNodeStateMachineTransition.ADVANCE_MODE_ENABLED,
		"Auto": AnimationNodeStateMachineTransition.ADVANCE_MODE_AUTO,
	}
	var out := AnimationNodeStateMachineTransition.new()
	out.switch_mode = switches[t.get("switch", "Immediate")]
	out.advance_mode = advances[t.get("advance", "Enabled")]
	var condition = t.get("condition")
	if condition != null:
		out.advance_condition = condition
		_bind(_conditions, condition, prefix + "conditions/" + condition)
	var expression = t.get("expression")
	if expression != null:
		out.advance_expression = expression
	out.xfade_time = float(t.get("xfade", 0.0))
	out.xfade_curve = _fade_curve(t.get("curve", "Linear"))
	out.reset = t.get("reset", true)
	out.priority = int(t.get("priority", 1))
	out.break_loop_at_end = t.get("break_loop_at_end", true)
	return out


## Linear is Godot's default (no curve); Smooth (and HermiteCubic, its Unreal name) is smoothstep:
## a unit Curve with flat ends;
## {"Curve": [{x, y, left, right}]} is a unit Curve with those points (tangents are slopes).
func _fade_curve(curve) -> Curve:
	if typeof(curve) == TYPE_STRING and curve == "Linear":
		return null
	var out := Curve.new()
	if typeof(curve) == TYPE_STRING and (curve == "Smooth" or curve == "HermiteCubic"):
		out.add_point(Vector2(0, 0), 0, 0)
		out.add_point(Vector2(1, 1), 0, 0)
		return out
	if typeof(curve) == TYPE_DICTIONARY and curve.has("Curve"):
		for p in curve["Curve"]:
			out.add_point(Vector2(p["x"], p["y"]), p.get("left", 0.0), p.get("right", 0.0),
				Curve.TANGENT_FREE, Curve.TANGENT_FREE)
		return out
	_error = "fade curve %s isn't supported by the oracle" % [curve]
	return null


func _filter(node: AnimationNode, bones: Array) -> void:
	if bones.is_empty():
		return
	node.filter_enabled = true
	for bone in bones:
		node.set_filter_path(NodePath(BONE_PATH + bone), true)


# --- Parameters and the script ------------------------------------------------------------------

func _bind(table: Dictionary, parameter: String, target) -> void:
	if not table.has(parameter):
		table[parameter] = []
	table[parameter].append(target)


func _init_values() -> void:
	for name in _parameters:
		var declared = _parameters[name]
		if typeof(declared) == TYPE_DICTIONARY:
			_values[name] = declared.values()[0]
		else:
			_values[name] = false


## Applies the script's entries for `tick`; returns the triggers fired this tick.
func _apply_script(tree: AnimationTree, tick: int) -> Array:
	var fired := []
	for entry in _spec.get("script", []):
		if int(entry["tick"]) != tick:
			continue
		var sets: Dictionary = entry.get("set", {})
		for name in sets:
			_values[name] = sets[name]
		fired.append_array(entry.get("fire", []))
		var travel: Dictionary = entry.get("travel", {})
		for machine in travel:
			tree.get(_playbacks[machine]).travel(travel[machine])
	return fired


## Writes every parameter's current value to the Godot properties it drives.
func _apply_values(tree: AnimationTree, fired: Array) -> void:
	for name in _floats:
		for path in _floats[name]:
			tree.set(path, float(_values[name]))
	for name in _seeks:
		for path in _seeks[name]:
			tree.set(path, float(_values[name]))
	for chain in _chains:
		var sum := 0.0
		var amounts := []
		var weights: Array = chain["weights"]
		for i in weights.size():
			var w: float = max(float(_values.get(weights[i], 0.0)), 0.0)
			sum += w
			amounts.append(w / sum if sum > 0.0 else 0.0)
		for i in chain["paths"].size():
			tree.set(chain["paths"][i], amounts[i + 1])
	for name in _transitions:
		for target in _transitions[name]:
			# Concordia writes an auto-advance back to `select`; mirror Godot's own switch there.
			var godot_index := int(tree.get(target["index"]))
			if _selected.has(target["path"]) and godot_index != _selected[target["path"]]:
				_selected[target["path"]] = godot_index
				_values[name] = godot_index
			var index := int(_values[name])
			if _selected.get(target["path"], -1) != index and index >= 0 and index < target["inputs"].size():
				tree.set(target["path"], target["inputs"][index])
				_selected[target["path"]] = index
	for name in _conditions:
		var on: bool = fired.has(name) if typeof(_parameters[name]) == TYPE_STRING else bool(_values[name])
		for path in _conditions[name]:
			tree.set(path, on)
	for name in fired:
		for target in _self_requests.get(name, []):
			tree.set(target["path"], tree.get(target["state"]))
	# One request per node and tick, abort over fade-out over fire (Concordia's order): writes
	# go in that order's reverse, so the strongest is written last.
	var order := [AnimationNodeOneShot.ONE_SHOT_REQUEST_FIRE, AnimationNodeOneShot.ONE_SHOT_REQUEST_FADE_OUT, AnimationNodeOneShot.ONE_SHOT_REQUEST_ABORT]
	for request in order:
		for name in fired:
			for target in _requests.get(name, []):
				if target["request"] == request:
					tree.set(target["path"], request)
	for name in _parameters:
		_expression_base.set(name, _typed(name, fired))


## A seek request's value after the advance (Godot sets a used one back to -1).
func _read_seeks(tree: AnimationTree) -> void:
	for name in _seeks:
		_values[name] = tree.get(_seeks[name][0])


func _clear_triggers(tree: AnimationTree, fired: Array) -> void:
	for name in fired:
		if name in _expression_base:
			_expression_base.set(name, false)
		for path in _conditions.get(name, []):
			tree.set(path, false)


## A node with one property per parameter (typed as declared), for advance expressions.
func _expression_node() -> Node:
	var source := "extends Node\n"
	for name in _parameters:
		source += "var %s\n" % name
	var script := GDScript.new()
	script.source_code = source
	if script.reload() != OK:
		_error = "parameter names clash with Node's members: %s" % [_parameters.keys()]
	var node := Node.new()
	node.name = "ExpressionBase"
	node.set_script(script)
	return node


## Parameter `name`'s current value as its declared type: Int as int (JSON reads every number
## as a float), a trigger as whether it fired this tick.
func _typed(name: String, fired: Array):
	var declared = _parameters[name]
	if typeof(declared) != TYPE_DICTIONARY:
		return fired.has(name)
	match declared.keys()[0]:
		"Int":
			return int(_values[name])
		"Float":
			return float(_values[name])
		_:
			return bool(_values[name])


func _kind(name: String) -> String:
	if not _nodes.has(name):
		_error = "the graph has no node %s" % name
		return ""
	var node = _nodes[name]
	return node.keys()[0] if typeof(node) == TYPE_DICTIONARY else str(node)


func _body(name: String) -> Dictionary:
	return _nodes[name][_kind(name)]


func _vec3(v: Array) -> Vector3:
	return Vector3(v[0], v[1], v[2])
