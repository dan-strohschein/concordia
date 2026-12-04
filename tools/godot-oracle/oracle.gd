# The oracle's entry point: reads every `<case>.spec.json` in the cases folder (or one named
# case), plays it and writes `<case>.json` beside it; or, with `--sample`, captures the Godot
# sample (M5 5.3) while Godot's project is the sample. Usage (see README.md):
#   godot --headless --path tools/godot-oracle -s res://oracle.gd -- --cases <dir> [--case <name>]
#   godot --headless --path examples/godot-sample -s <abs>/oracle.gd -- --sample <kind> --out <dir>
# Its helpers load relative to this file, so it runs from outside the project too.
extends SceneTree

const SPEC_SUFFIX = ".spec.json"
const USAGE = "usage: -- --cases <dir> [--case <name>] | --sample <kind> --out <dir>"


func _initialize() -> void:
	var args := _parse_args(OS.get_cmdline_user_args())
	if args.has("error"):
		_fail(args["error"])
		return
	if args.has("sample"):
		_capture_sample(args["sample"], args["out"])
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
		if key not in ["--cases", "--case", "--sample", "--out"] or i + 1 >= user.size():
			return {"error": USAGE + " (got %s)" % [user]}
		out[key.trim_prefix("--")] = user[i + 1]
		i += 2
	if out.has("sample") != out.has("out") or out.has("sample") == out.has("cases"):
		return {"error": USAGE}
	return out



## A helper script beside this one (res:// is the sample's project during sample captures).
func _helper(file: String) -> GDScript:
	return load((get_script() as Script).resource_path.get_base_dir().path_join(file))


func _capture_sample(kind: String, out_dir: String) -> void:
	var script_path := (get_script() as Script).resource_path
	var result: Dictionary = await _helper("sample_capture.gd").new().run(kind, self, script_path)
	if result.has("error"):
		_fail("%s: %s" % [kind, result["error"]])
		return
	result["kind"] = kind
	result["godot"] = Engine.get_version_info()["string"]
	var error := _write_json(out_dir.path_join(kind + ".json"), result)
	if error != "":
		_fail(error)
		return
	print("oracle: wrote %s.json" % kind)
	quit(0)


## Writes `value` with sorted keys and full precision, so reruns give the same bytes.
func _write_json(path: String, value: Dictionary) -> String:
	var out := FileAccess.open(path, FileAccess.WRITE)
	if out == null:
		return "can't write %s" % path
	out.store_string(JSON.stringify(value, " ", true, true) + "\n")
	return ""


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
			result = _helper("graph_case.gd").new().run(spec, root)
		"curve":
			result = _helper("curve_case.gd").new().run(spec)
		var other:
			return "unknown kind %s" % [other]
	if result.has("error"):
		return result["error"]
	result["case"] = name
	result["kind"] = spec.get("kind", "graph")
	result["godot"] = Engine.get_version_info()["string"]
	return _write_json(dir.path_join(name + ".json"), result)


func _fail(message: String) -> void:
	printerr("oracle: " + message)
	quit(1)
