// Cuts holes where a noise texture is below the threshold.
shader_type spatial;

uniform sampler2D noise : hint_default_white;
uniform float threshold : hint_range(0.0, 1.0) = 0.4;
uniform vec3 edge_color : source_color = vec3(1.0, 0.4, 0.0);

void fragment() {
	float n = texture(noise, UV).r;
	if (n < threshold) {
		discard;
	}
	ALBEDO = vec3(0.8);
	EMISSION = edge_color * step(n, threshold + 0.05);
}
