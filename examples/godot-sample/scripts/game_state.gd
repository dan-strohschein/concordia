extends Node
## The run's state (autoload `GameState`): the score.

signal score_changed(score: int)

var score: int = 0


## Adds `amount` to the score.
func add_score(amount: int) -> void:
	score += amount
	score_changed.emit(score)
