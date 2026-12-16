// Grass blades swaying in the wind: the top moves, the base stays.
shader_type spatial;
render_mode cull_disabled;

uniform vec3 tint : source_color = vec3(0.2, 0.7, 0.25);
uniform float sway : hint_range(0.0, 1.0) = 0.3;
uniform float speed = 2.0;

void vertex() {
	float height = clamp(VERTEX.y + 0.5, 0.0, 1.0);
	VERTEX.x += sin(TIME * speed + VERTEX.z) * sway * height;
}

void fragment() {
	ALBEDO = tint;
	ROUGHNESS = 0.8;
}
