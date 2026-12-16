// Distorts what is behind it.
shader_type spatial;
render_mode unshaded;

uniform sampler2D screen_tex : hint_screen_texture, filter_linear_mipmap;
uniform float amount = 0.01;

void fragment() {
	vec2 offset = vec2(sin(TIME + UV.y * 20.0), cos(TIME + UV.x * 20.0)) * amount;
	ALBEDO = texture(screen_tex, SCREEN_UV + offset).rgb;
}
