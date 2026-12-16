# The FastNoiseLite and Image oracle (M21 21.29): samples Godot's FastNoiseLite for a set of
# settings, makes small noise images, and records Image's 8-bit quantization, as JSON for
# concordia-script-guest's parity tests. `just godot-noise-oracle` runs it:
#   godot --headless -s tools/godot-oracle/noise_oracle.gd -- --out <file>
extends SceneTree

const POINTS = [
	[0.0, 0.0, 0.0], [1.5, -2.25, 3.0], [123.4, 567.8, -9.1], [-1000.3, 250.7, 42.0],
	[0.1, 0.2, 0.3], [10000.5, -20000.25, 5.0], [37.0, 11.0, -64.0],
]


func _init() -> void:
	var args := OS.get_cmdline_user_args()
	var at := args.find("--out")
	if at < 0 or at + 1 >= args.size():
		push_error("usage: -- --out <file>")
		quit(2)
		return
	var out := {"cases": _cases(), "images": _images(), "quantize": _quantize()}
	var file := FileAccess.open(args[at + 1], FileAccess.WRITE)
	file.store_string(JSON.stringify(out, "  ", true, true) + "\n")
	file.close()
	print("noise oracle: wrote %s" % args[at + 1])
	quit(0)


# Each case: the settings that differ from Godot's defaults, and samples at POINTS.
func _settings() -> Array:
	return [
		{},
		{"seed": 1234, "frequency": 0.006, "fractal_octaves": 3, "fractal_gain": 0.45},
		{"seed": 77, "frequency": 1.0, "fractal_octaves": 3},
		{"noise_type": FastNoiseLite.TYPE_SIMPLEX, "seed": 7, "frequency": 0.05,
			"fractal_type": FastNoiseLite.FRACTAL_NONE},
		{"noise_type": FastNoiseLite.TYPE_PERLIN, "seed": 7, "frequency": 0.05,
			"fractal_type": FastNoiseLite.FRACTAL_NONE},
		{"noise_type": FastNoiseLite.TYPE_VALUE, "seed": -3, "frequency": 0.05,
			"fractal_type": FastNoiseLite.FRACTAL_NONE},
		{"noise_type": FastNoiseLite.TYPE_VALUE_CUBIC, "seed": 9, "frequency": 0.05},
		{"noise_type": FastNoiseLite.TYPE_CELLULAR, "seed": 5, "frequency": 0.05},
		{"noise_type": FastNoiseLite.TYPE_CELLULAR, "seed": 5, "frequency": 0.05,
			"cellular_distance_function": FastNoiseLite.DISTANCE_MANHATTAN,
			"cellular_return_type": FastNoiseLite.RETURN_CELL_VALUE, "cellular_jitter": 0.6},
		{"noise_type": FastNoiseLite.TYPE_CELLULAR, "seed": 5, "frequency": 0.05,
			"cellular_distance_function": FastNoiseLite.DISTANCE_HYBRID,
			"cellular_return_type": FastNoiseLite.RETURN_DISTANCE2_DIV},
		{"fractal_type": FastNoiseLite.FRACTAL_RIDGED, "seed": 11, "fractal_weighted_strength": 0.5},
		{"fractal_type": FastNoiseLite.FRACTAL_PING_PONG, "seed": 11,
			"fractal_ping_pong_strength": 1.5, "fractal_lacunarity": 2.5},
		{"seed": 3, "offset": [3.5, -2.0, 1.0]},
		{"seed": 3, "domain_warp_enabled": true},
		{"seed": 3, "offset": [10.0, 20.0, 30.0], "domain_warp_enabled": true,
			"domain_warp_type": FastNoiseLite.DOMAIN_WARP_BASIC_GRID,
			"domain_warp_fractal_type": FastNoiseLite.DOMAIN_WARP_FRACTAL_INDEPENDENT,
			"domain_warp_amplitude": 12.0, "domain_warp_frequency": 0.02,
			"domain_warp_fractal_octaves": 3},
		{"seed": 3, "domain_warp_enabled": true,
			"domain_warp_type": FastNoiseLite.DOMAIN_WARP_SIMPLEX_REDUCED,
			"domain_warp_fractal_type": FastNoiseLite.DOMAIN_WARP_FRACTAL_NONE},
	]


func _noise(settings: Dictionary) -> FastNoiseLite:
	var noise := FastNoiseLite.new()
	for key in settings:
		var value = settings[key]
		if key == "offset":
			value = Vector3(value[0], value[1], value[2])
		noise.set(key, value)
	return noise


# POINTS plus 60 seeded random ones, from a few cells to far out.
func _points() -> Array:
	var points := POINTS.duplicate()
	var rng := RandomNumberGenerator.new()
	rng.seed = 2129
	for n in 60:
		var r: float = [8.0, 400.0, 30000.0][n % 3]
		points.append([rng.randf_range(-r, r), rng.randf_range(-r, r), rng.randf_range(-r, r)])
	return points


func _cases() -> Array:
	var cases := []
	for settings in _settings():
		var noise := _noise(settings)
		var samples := []
		for p in _points():
			samples.append({
				"at": p,
				"n1": noise.get_noise_1d(p[0]),
				"n2": noise.get_noise_2d(p[0], p[1]),
				"n3": noise.get_noise_3d(p[0], p[1], p[2]),
			})
		cases.append({"settings": settings, "samples": samples})
	return cases


# Noise.get_image(width, height, invert, in_3d_space, normalize) on two settings.
func _images() -> Array:
	var images := []
	for settings in [{"seed": 21, "frequency": 0.2}, {"noise_type": FastNoiseLite.TYPE_CELLULAR}]:
		var noise := _noise(settings)
		for flags in [[false, false, true], [true, false, true], [false, true, false]]:
			var image := noise.get_image(6, 5, flags[0], flags[1], flags[2])
			images.append({"settings": settings, "invert": flags[0], "in_3d_space": flags[1],
				"normalize": flags[2], "width": 6, "height": 5,
				"format": image.get_format(), "data": Array(image.get_data())})
	return images


# set_pixel then get_data / get_pixel, per format.
func _quantize() -> Array:
	var colors := [Color(0.2, 0.7, 0.4, 1.0), Color(0.5, 0.25, 1.2, -0.1),
		Color(0.998, 0.001, 0.502, 0.4995), Color(1.0 / 3.0, 2.0 / 3.0, 0.0, 0.75)]
	var out := []
	for format in [Image.FORMAT_L8, Image.FORMAT_LA8, Image.FORMAT_R8, Image.FORMAT_RG8,
			Image.FORMAT_RGB8, Image.FORMAT_RGBA8, Image.FORMAT_RF, Image.FORMAT_RGBAF,
			Image.FORMAT_RGBAH]:
		for c in colors:
			var image := Image.create_empty(1, 1, false, format)
			image.set_pixel(0, 0, c)
			var back := image.get_pixel(0, 0)
			out.append({"format": format, "color": [c.r, c.g, c.b, c.a],
				"data": Array(image.get_data()), "pixel": [back.r, back.g, back.b, back.a]})
	return out
