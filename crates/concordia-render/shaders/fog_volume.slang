// The integrated fog volume (M9 9.8a2; `src/fog/`), as what is drawn reads it: at a pixel's screen
// position and view depth, the light the fog scattered toward the camera before that depth and
// the transmittance to it. The forward pass applies it to opaque (and blended) surfaces and the
// sky; translucent surfaces apply it the same way, with their coverage.
module fog_volume;

import bindless;
import fog_medium;

// The parameter block (`froxel::param_rows`): grid (x, y, z, reach as float bits); camera → world
// rows; projection (x and y per unit NDC, ortho?, 0); medium (density, falloff, base, g); albedo
// (rgb, and the ambient light's scale, M21 21.111);
// textures (scattering, integrated, and with fog volumes (M21 21.17) their media + 1 and emission;
// 3D bindless indices); light (the lighting volume's texture,
// the radiance cache table + 1 (0: no lighting volume), 0, 0; M9 9.8b1).
public struct FogVolume {
    public uint4 grid;
    public float4 cam0; public float4 cam1; public float4 cam2;
    public float4 proj;
    public float4 medium;
    public float4 albedo;
    public uint4 tex;
    public uint4 light;
};

public FogVolume* fog_volume(uint params) { return (FogVolume*)g_buffers.ptr[params]; }

// The block's medium.
public FogMedium fog_medium_of(FogVolume* f) {
    FogMedium m;
    m.density = f.medium.x;
    m.falloff = f.medium.y;
    m.base = f.medium.z;
    m.g = f.medium.w;
    return m;
}

// The view depth of depth coordinate `w` (0..1; `froxel::depth_at`).
public float fog_depth_at(FogVolume* f, float w) { return asfloat(f.grid.w) * w * w; }

// The world point at NDC `ndc` and view depth `depth` (`FroxelCamera::point`).
public float3 fog_point(FogVolume* f, float2 ndc, float depth) {
    float k = f.proj.z > 0.5 ? 1.0 : depth;
    float4 v = float4(ndc.x * f.proj.x * k, ndc.y * f.proj.y * k, -depth, 1.0);
    return float3(dot(f.cam0, v), dot(f.cam1, v), dot(f.cam2, v));
}

float4 fog_sample(FogVolume* f, float2 uv, float z) {
    return g_textures.tex3d[f.tex.y].SampleLevel(g_textures.samplers[SAMPLER_LINEAR_CLAMP], float3(uv, z), 0.0);
}

// (in-scattered light, transmittance) from the camera to view depth `depth` at screen position
// `uv` (0..1, y down). Slice s holds the values at its far side, depth coordinate (s + 1) / slices;
// before the first, they fade from none (no light, transmittance 1) at the camera.
public float4 fog_at(uint params, float2 uv, float depth) {
    FogVolume* f = fog_volume(params);
    float slices = float(f.grid.z);
    float w = sqrt(max(depth, 0.0) / asfloat(f.grid.w));
    float texel = w * slices - 1.0;
    if (texel < 0.0) {
        return lerp(float4(0.0, 0.0, 0.0, 1.0), fog_sample(f, uv, 0.5 / slices), saturate(w * slices));
    }
    return fog_sample(f, uv, (min(texel, slices - 1.0) + 0.5) / slices);
}

// Transmittance from the camera to `world`, seen at screen position `uv`, in closed form along the
// pixel's own ray (exact for height fog, however steeply it varies across a froxel).
public float fog_transmittance_to(uint params, float2 uv, float3 world) {
    FogVolume* f = fog_volume(params);
    FogMedium m = fog_medium_of(f);
    float3 origin = fog_point(f, float2(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0), 0.0);
    float len = distance(origin, world);
    return len > 0.0 ? exp(-fog_optical_depth(m, origin, (world - origin) / len, len)) : 1.0;
}

// `color` (exposed) of a surface at `world` (view depth `depth`, screen position `uv`) seen
// through the fog: attenuated by the transmittance along its ray, plus the volume's scattered light
// in front of it (scaled by `coverage` for premultiplied blending).
public float3 fog_apply(uint params, float2 uv, float3 world, float depth, float3 color, float coverage) {
    float4 v = fog_at(params, uv, depth);
    // With fog volumes (M21 21.17) the medium varies inside them: the integrated transmittance.
    float through = fog_volume(params).tex.z != 0 ? v.a : fog_transmittance_to(params, uv, world);
    return color * through + v.rgb * coverage;
}

// Whether the block holds fog volumes' media (M21 21.17).
public bool media_on(FogVolume* f) { return f.tex.z != 0; }

// The fog volumes' media at froxel `id`: (σs rgb, σt) per metre, and the emission per metre.
public float4 media_at(FogVolume* f, uint3 id) { return g_textures.tex3d[f.tex.z - 1].Load(int4(int3(id), 0)); }
public float3 emission_at(FogVolume* f, uint3 id) { return g_textures.tex3d[f.tex.w].Load(int4(int3(id), 0)).rgb; }

// `color` past the volume's reach (the sky): the volume's last slice.
public float3 fog_apply_far(uint params, float2 uv, float3 color) {
    float4 v = fog_at(params, uv, 1e30);
    return color * v.a + v.rgb;
}

// The lighting volume (M9 9.8b1), fed from GI's radiance cache: at each froxel's centre the
// irradiance (exposed) facing each of the six axis directions (an ambient cube: +x, −x, +y, −y,
// +z, −z), side by side across one texture six grids wide.
public static const uint LIGHT_FACES = 6;

// Whether the block's lighting volume holds light.
public bool light_on(FogVolume* f) { return f.light.y != 0; }

// The irradiance facing `face` at froxel `id`.
public float3 light_face_at(FogVolume* f, uint3 id, uint face) {
    return g_textures.tex3d[f.light.x].Load(int4(int3(id.x + face * f.grid.x, id.y, id.z), 0)).rgb;
}

// The irradiance facing `face` at screen position `uv` and view depth `depth`, filtered between
// froxel centres within the face's grid.
float3 light_face(FogVolume* f, uint face, float2 uv, float depth) {
    float w = sqrt(max(depth, 0.0) / asfloat(f.grid.w));
    float x = clamp(uv.x * float(f.grid.x), 0.5, float(f.grid.x) - 0.5) + float(face * f.grid.x);
    float3 at = float3(x / float(f.grid.x * LIGHT_FACES), uv.y, w);
    return g_textures.tex3d[f.light.x].SampleLevel(g_textures.samplers[SAMPLER_LINEAR_CLAMP], at, 0.0).rgb;
}

// The irradiance (exposed) on a surface facing unit `n` at screen position `uv` and view depth
// `depth`: the ambient cube's three faces toward `n`, weighted by n².
public float3 light_irradiance(uint params, float2 uv, float depth, float3 n) {
    FogVolume* f = fog_volume(params);
    float3 sq = n * n;
    return sq.x * light_face(f, n.x >= 0.0 ? 0 : 1, uv, depth)
         + sq.y * light_face(f, n.y >= 0.0 ? 2 : 3, uv, depth)
         + sq.z * light_face(f, n.z >= 0.0 ? 4 : 5, uv, depth);
}

// The radiance (exposed) the light arriving at froxel `id` from every direction scatters toward a
// camera looking along unit `ray`, per unit scattering: ∫ phase × L dω for radiance linear in
// direction (L(l) = a + b·l with πa the cube's mean and (2π/3) b its half-differences), which is
// a + g b·ray under Henyey–Greenstein.
public float3 light_inscatter(FogVolume* f, uint3 id, float3 ray, float g) {
    float3 e[6];
    float3 mean = float3(0.0);
    for (uint k = 0; k < LIGHT_FACES; k++) {
        e[k] = light_face_at(f, id, k);
        mean += e[k] / 6.0;
    }
    float3 along = ((e[0] - e[1]) * ray.x + (e[2] - e[3]) * ray.y + (e[4] - e[5]) * ray.z) * 0.5;
    return max(mean / 3.14159265 + g * along * (3.0 / (2.0 * 3.14159265)), float3(0.0));
}
