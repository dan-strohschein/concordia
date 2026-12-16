// Shallow water: tints what is behind it by how deep the scene lies under the surface.
shader_type spatial;
render_mode unshaded;

uniform sampler2D screen_tex : hint_screen_texture, filter_linear_mipmap;
uniform sampler2D depth_tex : hint_depth_texture;
uniform vec3 water : source_color = vec3(0.05, 0.35, 0.6);

void fragment() {
	float depth = texture(depth_tex, SCREEN_UV).r;
	vec4 view = INV_PROJECTION_MATRIX * vec4(SCREEN_UV * 2.0 - 1.0, depth, 1.0);
	float below = VERTEX.z - view.z / view.w;
	vec3 under = texture(screen_tex, SCREEN_UV).rgb;
	ALBEDO = mix(under, water, clamp(below * 0.5, 0.0, 1.0));
}
