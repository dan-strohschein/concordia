extends SceneTree
## Runs every suite and prints one line per failed assertion and per suite:
## `SUITE <name> PASS|FAIL assertions=<n> failures=<n>`. A suite with no assertions fails.

const SUITES := [
	"res://tests/test_weapon.gd",
	"res://tests/test_score.gd",
	"res://tests/test_empty.gd",
]


func _initialize() -> void:
	var failed := 0
	for path in SUITES:
		var suite: TestBase = load(path).new()
		suite.run()
		var ok := suite.failures == 0 and suite.assertions > 0
		if not ok:
			failed += 1
		print("SUITE %s %s assertions=%d failures=%d" % [
			suite.suite_name, "PASS" if ok else "FAIL", suite.assertions, suite.failures
		])
	print("DONE suites=%d failed=%d" % [SUITES.size(), failed])
	quit(1 if failed > 0 else 0)
