// A tinted, partly transparent surface.
shader_type spatial;
render_mode blend_mix, depth_draw_opaque, cull_back;

uniform vec4 tint : source_color = vec4(0.6, 0.8, 1.0, 0.4);

void fragment() {
	ALBEDO = tint.rgb;
	ALPHA = tint.a;
	ROUGHNESS = 0.1;
	SPECULAR = 0.9;
}
