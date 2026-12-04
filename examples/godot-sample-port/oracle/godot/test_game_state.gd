extends "test_base.gd"
## The GameState autoload's script: the score and its signal.

const GameStateScript = preload("res://scripts/game_state.gd")


func run() -> void:
	suite_name = "GameState"
	var state: Node = GameStateScript.new()
	var heard: Array[int] = []
	state.score_changed.connect(func(score: int) -> void: heard.append(score))

	test("starts at zero")
	equal(state.score, 0, "score")

	test("add_score adds and announces the new score")
	state.add_score(1)
	equal(state.score, 1, "score after 1")
	state.add_score(3)
	equal(state.score, 4, "score after 3 more")
	equal(heard, [1, 4], "score_changed values")
	state.free()
