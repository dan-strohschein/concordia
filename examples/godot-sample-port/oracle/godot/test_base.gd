extends RefCounted
## The oracle suites' base: labels, assertions and the runner's message format, which
## `concordia-translate-harness` mirrors (`[Suite] label: message — expected X, got Y`).

var suite_name: String = ""
var label: String = ""
var assertions: int = 0
var failures: int = 0
## The scene tree the suite builds nodes in.
var tree: SceneTree


## Starts the group of assertions named `name`.
func test(name: String) -> void:
	label = name


func check(condition: bool, message: String) -> void:
	assertions += 1
	if not condition:
		_fail(message)


func equal(actual, expected, message: String) -> void:
	assertions += 1
	if actual != expected:
		_fail("%s — expected %s, got %s" % [message, str(expected), str(actual)])


func in_range(actual, low, high, message: String) -> void:
	assertions += 1
	if actual < low or actual > high:
		_fail("%s — expected %s..%s, got %s" % [message, str(low), str(high), str(actual)])


func _fail(message: String) -> void:
	failures += 1
	print("[%s] %s: %s" % [suite_name, label, message])
