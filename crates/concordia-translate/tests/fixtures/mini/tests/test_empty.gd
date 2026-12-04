extends TestBase
## A suite that asserts nothing: the runner fails it.


func run() -> void:
	suite_name = "Empty"
	test("does nothing")
