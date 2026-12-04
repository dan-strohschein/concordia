extends "test_base.gd"
## The mover: its scripted input file and the velocity it asks for.

const MoverScript = preload("res://scripts/mover.gd")


func run() -> void:
	suite_name = "Mover"
	var mover := CharacterBody3D.new()
	mover.set_script(MoverScript)

	test("the input file reads as presses and releases by tick")
	var events: Dictionary = mover._read_events("res://input/walk.inputs")
	equal(events.size(), 6, "six ticks with events")
	equal(events[1], [["move_forward", true]], "tick 1")
	equal(events[90], [["move_forward", false]], "tick 90")
	equal(events[91], [["move_right", true]], "tick 91")
	check(not events.has(2), "no event on tick 2")

	test("held actions set the horizontal velocity")
	tree.root.add_child(mover)
	Input.action_press("move_forward")
	mover._physics_process(1.0 / 60.0)
	equal(mover.velocity.x, 0.0, "x with forward held")
	equal(mover.velocity.z, -4.0, "z with forward held")
	Input.action_release("move_forward")
	Input.action_press("move_right")
	mover._physics_process(1.0 / 60.0)
	equal(mover.velocity.x, 4.0, "x with right held")
	equal(mover.velocity.z, 0.0, "z with right held")
	Input.action_release("move_right")
	mover._physics_process(1.0 / 60.0)
	equal(mover.velocity.x, 0.0, "x with nothing held")
	mover.queue_free()
