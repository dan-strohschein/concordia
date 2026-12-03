# The oracle's entry point: reads every `<case>.spec.json` in the cases folder (or one named
# case), plays it and writes `<case>.json` beside it. Usage (see README.md):
#   godot --headless --path tools/godot-oracle -s res://oracle.gd -- --cases <dir> [--case <name>]
extends SceneTree

const GraphCase = preload("res://graph_case.gd")
const CurveCase = preload("res://curve_case.gd")
const SPEC_SUFFIX = ".spec.json"


func _initialize() -> void:
	var args := _parse_args(OS.get_cmdline_user_args())
	if args.has("error"):
		_fail(args["error"])
		return
	var names := _case_names(args["cases"], args.get("case", ""))
	if names.is_empty():
		_fail("no %s files to run in %s" % [SPEC_SUFFIX, args["cases"]])
		return
	for name in names:
		var error := _run_case(args["cases"], name)
		if error != "":
			_fail("%s: %s" % [name, error])
			return
		print("oracle: wrote %s.json" % name)
	quit(0)


func _parse_args(user: PackedStringArray) -> Dictionary:
	var out := {}
	var i := 0
	while i < user.size():
		var key := user[i]
		if key not in ["--cases", "--case"] or i + 1 >= user.size():
			return {"error": "usage: -- --cases <dir> [--case <name>] (got %s)" % [user]}
		out[key.trim_prefix("--")] = user[i + 1]
		i += 2
	if not out.has("cases"):
		return {"error": "--cases <dir> is required"}
	return out


func _case_names(dir: String, only: String) -> PackedStringArray:
	if only != "":
		return PackedStringArray([only])
	var names := PackedStringArray()
	for file in DirAccess.get_files_at(dir):
		if file.ends_with(SPEC_SUFFIX):
			names.append(file.trim_suffix(SPEC_SUFFIX))
	names.sort()
	return names


func _run_case(dir: String, name: String) -> String:
	var path := dir.path_join(name + SPEC_SUFFIX)
	var text := FileAccess.get_file_as_string(path)
	if text == "":
		return "can't read %s" % path
	var spec = JSON.parse_string(text)
	if typeof(spec) != TYPE_DICTIONARY:
		return "%s is not a JSON object" % path
	var result: Dictionary
	match spec.get("kind", "graph"):
		"graph":
			result = GraphCase.new().run(spec, root)
		"curve":
			result = CurveCase.new().run(spec)
		var other:
			return "unknown kind %s" % [other]
	if result.has("error"):
		return result["error"]
	result["case"] = name
	result["kind"] = spec.get("kind", "graph")
	result["godot"] = Engine.get_version_info()["string"]
	var out := FileAccess.open(dir.path_join(name + ".json"), FileAccess.WRITE)
	if out == null:
		return "can't write %s.json" % name
	# Sorted keys and full precision, so floats round-trip and reruns give the same bytes.
	out.store_string(JSON.stringify(result, " ", true, true) + "\n")
	return ""


func _fail(message: String) -> void:
	printerr("oracle: " + message)
	quit(1)
