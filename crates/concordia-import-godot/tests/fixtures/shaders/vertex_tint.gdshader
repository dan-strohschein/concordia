// A tint times the mesh's vertex colour, unshaded: the stand-in follows it exactly.
shader_type spatial;
render_mode unshaded;

uniform vec4 tint : source_color = vec4(1.0, 0.8, 0.6, 1.0);

void fragment() {
	ALBEDO = tint.rgb * COLOR.rgb;
}
