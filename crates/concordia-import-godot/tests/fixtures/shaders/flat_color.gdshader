// One colour, unshaded: the stand-in follows it exactly.
shader_type spatial;
render_mode unshaded;

uniform vec4 color : source_color = vec4(0.8, 0.3, 0.2, 1.0);

void fragment() {
	ALBEDO = color.rgb;
}
