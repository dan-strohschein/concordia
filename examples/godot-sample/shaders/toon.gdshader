// A banded (toon) diffuse: the sample's custom shader, which Concordia maps to a stand-in.
shader_type spatial;

uniform vec4 base_color : source_color = vec4(0.55, 0.42, 0.3, 1.0);
uniform int bands = 3;

void fragment() {
	ALBEDO = base_color.rgb;
	ROUGHNESS = 0.8;
}

void light() {
	float lit = clamp(dot(NORMAL, LIGHT), 0.0, 1.0);
	float stepped = floor(lit * float(bands)) / float(bands);
	DIFFUSE_LIGHT += stepped * ATTENUATION * LIGHT_COLOR * ALBEDO;
}
