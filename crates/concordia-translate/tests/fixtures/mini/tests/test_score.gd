extends TestBase
## The score autoload's script, with one assertion that fails on purpose (it pins the
## failure message format).

const ScoreScript = preload("res://autoload/score.gd")


func run() -> void:
	suite_name = "Score"
	var score: Node = ScoreScript.new()

	test("adds points")
	score.add(1)
	equal(score.points, 1, "one point")
	equal(score.points + 1, 3, "x")

	test("counts up")
	score.add(2)
	greater(score.points, 2, "three points")
	score.free()
