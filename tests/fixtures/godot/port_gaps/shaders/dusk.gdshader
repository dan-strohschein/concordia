// A dusk sky: warm at the horizon, blue overhead.
shader_type sky;

uniform vec3 zenith : source_color = vec3(0.1, 0.25, 0.85);

void sky() {
	COLOR = mix(vec3(0.9, 0.55, 0.35), zenith, clamp(EYEDIR.y, 0.0, 1.0));
}
