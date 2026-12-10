// A textured surface with a normal map and a colour tint.
shader_type spatial;

uniform sampler2D albedo_tex : source_color, filter_linear_mipmap, repeat_enable;
uniform sampler2D normal_tex : hint_normal;
uniform vec4 tint : source_color = vec4(1.0, 0.9, 0.8, 1.0);
uniform float uv_scale = 2.0;

void fragment() {
	vec2 uv = UV * uv_scale;
	vec4 c = texture(albedo_tex, uv);
	ALBEDO = c.rgb * tint.rgb;
	NORMAL_MAP = texture(normal_tex, uv).rgb;
	ROUGHNESS = 0.7;
	METALLIC = 0.0;
}
