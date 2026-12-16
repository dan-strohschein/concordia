class_name Lib
extends RefCounted
## A class_name library no scene attaches.


static func sum(values: Array) -> int:
	var total := 0
	for v in values:
		total += v
	return total
