class_name LootTable
extends Resource
## Items a pickup can hold, with integer weights.

@export var items: PackedStringArray = PackedStringArray()
@export var weights: PackedInt32Array = PackedInt32Array()


## The item a roll in 0..total_weight() lands on.
func pick(roll: int) -> String:
	var left := roll
	for i in items.size():
		left -= weights[i]
		if left < 0:
			return items[i]
	return ""


## The sum of the weights.
func total_weight() -> int:
	var total := 0
	for w in weights:
		total += w
	return total
