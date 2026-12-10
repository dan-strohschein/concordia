// An emissive pulse over time.
shader_type spatial;

uniform vec4 color : source_color = vec4(0.1, 0.8, 0.9, 1.0);
uniform float rate = 3.0;

void fragment() {
	float p = 0.5 + 0.5 * sin(TIME * rate);
	ALBEDO = color.rgb * 0.2;
	EMISSION = color.rgb * p * 2.0;
}
