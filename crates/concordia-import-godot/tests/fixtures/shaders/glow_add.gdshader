// Unshaded additive glow, drawn from both sides.
shader_type spatial;
render_mode unshaded, cull_disabled, blend_add;

uniform vec4 glow : source_color = vec4(1.0, 0.5, 0.1, 1.0);
uniform float strength : hint_range(0.0, 4.0) = 1.5;

void fragment() {
	ALBEDO = glow.rgb * strength;
}
