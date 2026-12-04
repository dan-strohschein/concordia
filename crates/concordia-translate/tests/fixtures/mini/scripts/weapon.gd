class_name Weapon
extends Resource
## A weapon's numbers.

@export var damage: int = 2
@export var crit_chance: float = 0.1


func roll(rng: RandomNumberGenerator) -> int:
	if rng.randf() < crit_chance:
		return damage * 2
	return damage


static func starter() -> Weapon:
	return load("res://data/sword.tres")
