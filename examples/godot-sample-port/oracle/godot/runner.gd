extends SceneTree
## Runs the Grove port's oracle suites inside the Godot sample (M5 5.8):
## `godot --headless --path examples/godot-sample --script <this file>`. Prints one line per
## failed assertion and per suite: `SUITE <name> PASS|FAIL assertions=<n> failures=<n>`.
## A suite with no assertions fails. Suites load relative to this file, so it runs from outside
## the project with the project's autoloads (D8), once the tree is live.

const SUITES := [
	"test_game_state.gd",
	"test_pickup.gd",
	"test_door.gd",
	"test_mover.gd",
]


func _initialize() -> void:
	# Run once the tree is live, so nodes the suites add get _ready and their @onready values.
	_run.call_deferred()


func _run() -> void:
	var here := (get_script() as Script).resource_path.get_base_dir()
	var failed := 0
	for file in SUITES:
		var suite = load(here.path_join(file)).new()
		suite.tree = self
		suite.run()
		var ok: bool = suite.failures == 0 and suite.assertions > 0
		if not ok:
			failed += 1
		print("SUITE %s %s assertions=%d failures=%d" % [
			suite.suite_name, "PASS" if ok else "FAIL", suite.assertions, suite.failures
		])
	print("DONE suites=%d failed=%d" % [SUITES.size(), failed])
	quit(1 if failed > 0 else 0)
