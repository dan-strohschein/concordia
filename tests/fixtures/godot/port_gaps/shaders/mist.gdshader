// Ground mist, thinning upward through its volume.
shader_type fog;

void fog() {
	DENSITY = 0.8 * (1.0 - UVW.y);
	ALBEDO = vec3(0.85, 0.9, 1.0);
}
