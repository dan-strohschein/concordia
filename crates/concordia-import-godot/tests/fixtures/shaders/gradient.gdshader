// A vertical gradient between two colours, with a helper function and a const.
shader_type spatial;
render_mode unshaded;

const float SOFT = 0.25;

uniform vec4 top : source_color = vec4(0.9, 0.9, 0.2, 1.0);
uniform vec4 bottom : source_color = vec4(0.1, 0.2, 0.8, 1.0);

float ramp(float t) {
	return smoothstep(SOFT, 1.0 - SOFT, t);
}

void fragment() {
	ALBEDO = mix(bottom.rgb, top.rgb, ramp(UV.y));
}
