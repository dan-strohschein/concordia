// Two-band toon lighting.
shader_type spatial;

uniform vec4 base : source_color = vec4(0.3, 0.5, 0.9, 1.0);
uniform float bands = 2.0;

void fragment() {
	ALBEDO = base.rgb;
}

void light() {
	float d = max(dot(NORMAL, LIGHT), 0.0);
	DIFFUSE_LIGHT += floor(d * bands) / bands * ATTENUATION * LIGHT_COLOR;
}
