extends TestBase
## Weapon rolls.


func run() -> void:
	suite_name = "Weapon"
	var weapon := Weapon.new()
	var rng := RandomNumberGenerator.new()
	rng.seed = 7

	test("plain hits deal the base damage")
	weapon.crit_chance = 0.0
	equal(weapon.roll(rng), 2, "no crit")
	check(weapon.damage > 0, "damage is positive")

	test("crits double the damage")
	weapon.crit_chance = 1.0
	equal(weapon.roll(rng), 4, "always crits")

	test("the starter is the sword")
	var sword := Weapon.starter()
	equal(sword.damage, 3, "sword damage")
	in_range(sword.crit_chance, 0.0, 1.0, "crit chance is a probability")
