extends "res://tests/test_base.gd"
## A suite split into `_test_*` helpers, defined out of call order, for the scaffold's
## regression test (M21 21.34). Written for the test; not from any game.

const Lantern := preload("res://scripts/lantern.gd")


func _run() -> void:
	var lantern := Lantern.new()
	test("lantern starts unlit")
	check(not lantern.lit, "unlit")
	_test_fuel(lantern)
	self._test_wick()
	_helper_without_labels()
	_test_fuel(lantern)
	test("lantern can be dropped")
	lantern.drop()
	check(lantern.dropped, "dropped")


func _test_wick() -> void:
	var wick := 3
	test("wick trims shorter")
	wick -= 1
	check(wick == 2, "trimmed")
	_test_wick_ends()


func _test_wick_ends() -> void:
	test("a burnt wick stays burnt")
	check(true, "burnt")


func _helper_without_labels() -> void:
	print("no labels here")


func _test_fuel(lantern) -> void:
	test("fuel burns down")
	lantern.burn(2.0)
	check(lantern.fuel < 10.0, "burned")
	test("empty fuel puts it out")
	lantern.burn(100.0)
	check(not lantern.lit, "out")


func _unused_suite() -> void:
	test("labels outside the call graph still count")
	check(true, "counted")
