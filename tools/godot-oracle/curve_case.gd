# One curve case: builds a Godot Curve from the spec's points (free tangents), samples it at the
# spec's x values, and records which reading of the stored tangents reproduces Godot's samples:
# slopes (dy/dx) or degrees. Returns {"points", "samples", "tangent_unit", ...} or {"error"}.
extends RefCounted


func run(spec: Dictionary) -> Dictionary:
	var points: Array = spec.get("points", [])
	if points.size() < 2:
		return {"error": "a curve case needs at least two points"}
	var curve := Curve.new()
	for p in points:
		curve.add_point(Vector2(p["x"], p["y"]), p["left"], p["right"],
			Curve.TANGENT_FREE, Curve.TANGENT_FREE)
	var stored := []
	for i in curve.point_count:
		var at := curve.get_point_position(i)
		stored.append({"x": at.x, "y": at.y,
			"left": curve.get_point_left_tangent(i), "right": curve.get_point_right_tangent(i)})
	var samples := []
	var slope_error := 0.0
	var degree_error := 0.0
	for x in spec.get("xs", []):
		var y := curve.sample(x)
		samples.append({"x": x, "y": y})
		slope_error = max(slope_error, abs(y - _hermite(stored, x, false)))
		degree_error = max(degree_error, abs(y - _hermite(stored, x, true)))
	return {
		"points": stored,
		"samples": samples,
		"max_error_if_slopes": slope_error,
		"max_error_if_degrees": degree_error,
		"tangent_unit": "slope" if slope_error <= degree_error else "degrees",
	}


## The cubic Hermite through the stored points at `x`, reading tangents as slopes or degrees.
func _hermite(points: Array, x: float, degrees: bool) -> float:
	if x <= points[0]["x"]:
		return points[0]["y"]
	for k in range(points.size() - 1):
		var a: Dictionary = points[k]
		var b: Dictionary = points[k + 1]
		if x > b["x"]:
			continue
		var span: float = b["x"] - a["x"]
		var s: float = (x - a["x"]) / span
		var m0: float = a["right"]
		var m1: float = b["left"]
		if degrees:
			m0 = tan(deg_to_rad(m0))
			m1 = tan(deg_to_rad(m1))
		var s2 := s * s
		var s3 := s2 * s
		return (2 * s3 - 3 * s2 + 1) * a["y"] + (s3 - 2 * s2 + s) * span * m0 \
			+ (-2 * s3 + 3 * s2) * b["y"] + (s3 - s2) * span * m1
	return points[-1]["y"]
