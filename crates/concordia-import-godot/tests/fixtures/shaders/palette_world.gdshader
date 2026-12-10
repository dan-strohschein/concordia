// Matrices, loops, structs and arrays: a world-space checker coloured from a palette.
shader_type spatial;

#define CELLS 3

struct Band {
	float width;
	vec3 color;
};

uniform vec3 palette[CELLS] : source_color;
uniform mat3 warp = mat3(vec3(1.0, 0.0, 0.0), vec3(0.0, 1.0, 0.0), vec3(0.0, 0.0, 1.0));

varying vec3 world_pos;

void vertex() {
	world_pos = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
}

Band pick(int i) {
	Band b;
	b.width = 1.0 + float(i);
	b.color = palette[i];
	return b;
}

vec3 warped() {
	return warp * world_pos;
}

void fragment() {
	vec3 p = warped();
	int index = int(mod(floor(p.x) + floor(p.z), float(CELLS)));
	vec3 sum = vec3(0.0);
	for (int i = 0; i < CELLS; i++) {
		if (i == index) {
			sum += pick(i).color;
		}
	}
	ALBEDO = sum;
}
