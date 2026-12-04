extends "test_base.gd"
## The door: it opens once a body enters its trigger and swings toward its open yaw.

const DoorScript = preload("res://scripts/door.gd")


func run() -> void:
	suite_name = "Door"
	var door := Node3D.new()
	door.set_script(DoorScript)
	var hinge := Node3D.new()
	var trigger := Area3D.new()
	door.add_child(hinge)
	door.add_child(trigger)
	door.hinge = hinge
	door.trigger = trigger
	tree.root.add_child(door)
	var dt := 1.0 / 60.0

	test("a closed door stays shut")
	for i in 30:
		door._physics_process(dt)
	equal(hinge.rotation.y, 0.0, "closed yaw")
	check(not door.is_open, "closed")

	test("a body opens it once")
	var opened := [0]
	door.opened.connect(func() -> void: opened[0] += 1)
	door._on_body_entered(null)
	door._on_body_entered(null)
	check(door.is_open, "open")
	equal(opened[0], 1, "opened once")

	test("it swings at its speed and stops at the open yaw")
	door._physics_process(dt)
	in_range(hinge.rotation.y, -0.02619, -0.02617, "one tick at 90 degrees a second")
	for i in 59:
		door._physics_process(dt)
	in_range(hinge.rotation.y, -1.5709, -1.5707, "a second: 90 degrees")
	for i in 60:
		door._physics_process(dt)
	in_range(hinge.rotation.y, -1.74533, -1.74532, "clamped at -100 degrees")
	door.queue_free()
