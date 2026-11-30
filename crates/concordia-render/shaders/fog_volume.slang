// The integrated fog volume (M9 9.8a2; `src/fog/`), as what is drawn reads it: at a pixel's screen
// position and view depth, the light the fog scattered toward the camera before that depth and
// the transmittance to it. The forward pass applies it to opaque (and blended) surfaces and the
// sky; translucent surfaces apply it the same way, with their coverage.
module fog_volume;

import bindless;
import fog_medium;

// The parameter block (`froxel::param_rows`): grid (x, y, z, reach as float bits); camera → world
// rows; projection (x and y per unit NDC, ortho?, 0); medium (density, falloff, base, g); albedo;
// textures (scattering, integrated; 3D bindless indices).
public struct FogVolume {
    public uint4 grid;
    public float4 cam0; public float4 cam1; public float4 cam2;
    public float4 proj;
    public float4 medium;
    public float4 albedo;
    public uint4 tex;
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
    float3 light = fog_at(params, uv, depth).rgb;
    return color * fog_transmittance_to(params, uv, world) + light * coverage;
}

// `color` past the volume's reach (the sky): the volume's last slice.
public float3 fog_apply_far(uint params, float2 uv, float3 color) {
    float4 v = fog_at(params, uv, 1e30);
    return color * v.a + v.rgb;
}
