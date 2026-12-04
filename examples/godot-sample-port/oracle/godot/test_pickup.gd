extends "test_base.gd"
## The pickup: its bob and spin per physics tick, and collection.

const PickupScene = preload("res://scenes/pickup.tscn")


func run() -> void:
	suite_name = "Pickup"
	var pickup: Node = PickupScene.instantiate()
	pickup.bob_height = 0.2
	pickup.spin_degrees_per_second = 120.0
	tree.root.add_child(pickup)
	var gem: Node3D = pickup.get_node("Gem")
	var dt := 1.0 / Engine.physics_ticks_per_second

	test("the gem bobs and spins with the tick")
	for i in 10:
		pickup._physics_process(dt)
	in_range(gem.position.y, 0.0999, 0.1001, "bob at tick 10")
	in_range(gem.rotation.y, 0.3490, 0.3491, "yaw at tick 10")
	for i in 50:
		pickup._physics_process(dt)
	in_range(gem.position.y, -0.0001, 0.0001, "bob at tick 60")
	in_range(gem.rotation.y, 2.0943, 2.0944, "yaw at tick 60")
	for i in 60:
		pickup._physics_process(dt)
	in_range(gem.rotation.y, -2.0944, -2.0943, "yaw wraps to -2pi/3 at tick 120")

	test("a body entering collects it once")
	var before: int = GameState.score
	var collected := [0]
	pickup.collected.connect(func() -> void: collected[0] += 1)
	pickup._on_body_entered(null)
	check(not pickup.active, "inactive")
	equal(GameState.score - before, 1, "score added")
	check(not gem.visible, "the gem is hidden")
	pickup._on_body_entered(null)
	equal(GameState.score - before, 1, "a second entry adds nothing")
	equal(collected[0], 1, "collected once")

	test("an inactive pickup stops bobbing")
	var y := gem.position.y
	pickup._physics_process(dt)
	equal(gem.position.y, y, "bob unchanged")
	pickup.queue_free()
