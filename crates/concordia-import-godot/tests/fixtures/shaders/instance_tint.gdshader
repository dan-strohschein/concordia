// Each instance picks its own colour.
shader_type spatial;

instance uniform vec4 team_color : source_color = vec4(0.9, 0.1, 0.1, 1.0);

void fragment() {
	ALBEDO = team_color.rgb;
}
