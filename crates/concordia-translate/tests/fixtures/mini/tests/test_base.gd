class_name TestBase
extends RefCounted
## The mini runner's test base: labels, assertions and the message format the Rust harness
## mirrors (`[Suite] label: message — expected X, got Y`).

var suite_name: String = ""
var label: String = ""
var assertions: int = 0
var failures: int = 0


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


func greater(actual, bound, message: String) -> void:
	assertions += 1
	if not actual > bound:
		_fail("%s — expected more than %s, got %s" % [message, str(bound), str(actual)])


func in_range(actual, low, high, message: String) -> void:
	assertions += 1
	if actual < low or actual > high:
		_fail("%s — expected %s..%s, got %s" % [message, str(low), str(high), str(actual)])


func _fail(message: String) -> void:
	failures += 1
	print("[%s] %s: %s" % [suite_name, label, message])
