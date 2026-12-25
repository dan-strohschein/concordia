// Fog volumes (M21 21.17, `src/fog/media.rs`): per froxel inside a volume's box, its fog-domain
// material's medium (graph or Slang run with `sg_fog_in`), added to the froxel volume's media and
// emission, which `fog_integrate` folds into the world's fog. The placement mirrors
// `FogVolumePlacement` and the medium `concordia-material`'s `fog_point`.
import bindless;
import material;
import fog_volume;
import forward;
import shader_lib;
#ifdef SHAPE_SHADER
import shader_graph;
#endif

// params: the fog block; frame: the frame block; volume: this volume's rows; materials: the
// material buffer.
struct VolumePush { uint params; uint frame; uint volume; uint materials; };

// A volume's rows (`media::volume_rows`): world → object (3), (size, shape), (density, edge fade),
// the model's columns (4), the undriven albedo, emission and strength, (material row, froxel
// base), (froxel counts).
struct VolumeRows {
    float4 to_local[3];
    float4 size_shape;
    float4 density_fade;
    float4 model[4];
    float4 albedo;
    float4 emissive;
    uint4 base;
    uint4 count;
};

// The material's literal slots and textures, sampled at level 0 (no derivatives in compute).
struct FogData : IShaderData {
    uint buffer;
    uint offset;
    uint textures;
    uint slots;
    uint4 row(uint n) { return ((uint4*)g_buffers.ptr[buffer])[offset + n]; }
    float4 slot(uint n) { return asfloat(row(slots + n)); }
    float4 sample(uint k, float2 uv) {
        uint tex = row(textures + k / 4)[k % 4];
        if (tex == NO_TEXTURE) { return float4(1.0); }
        return g_textures.tex[NonUniformResourceIndex(in_table(tex))].SampleLevel(g_textures.samplers[SAMPLER_LINEAR_REPEAT], uv, 0.0);
    }
    float4 sample_level(uint k, float2 uv, float lod) {
        uint tex = row(textures + k / 4)[k % 4];
        if (tex == NO_TEXTURE) { return float4(1.0); }
        return g_textures.tex[NonUniformResourceIndex(in_table(tex))].SampleLevel(g_textures.samplers[SAMPLER_LINEAR_REPEAT], uv, lod);
    }
    float4 sample_grad(uint k, float2 uv, float2 dx, float2 dy) {
        uint tex = row(textures + k / 4)[k % 4];
        if (tex == NO_TEXTURE) { return float4(1.0); }
        return g_textures.tex[NonUniformResourceIndex(in_table(tex))].SampleGrad(g_textures.samplers[SAMPLER_LINEAR_REPEAT], uv, dx, dy);
    }
    uint2 texture_size(uint k, uint lod) { return size_of_tex(row(textures + k / 4)[k % 4], lod); }
    float4 load(uint k, int2 texel, uint lod) { return load_or(row(textures + k / 4)[k % 4], texel, lod, float4(1.0)); }
    bool front_facing() { return true; }
    float4 instance(uint k) { return float4(0.0); }
    float3 scene_color(float2 uv) { return float3(0.0); }
    float scene_depth(float2 uv) { return 0.0; }
};

// Signed distance from object point `p` to the surface (`FogVolumePlacement::sdf`).
float fog_volume_sdf(float3 p, float3 size, float shape) {
    float3 half = size * 0.5;
    if (shape < 0.5) {
        float3 q = abs(p) - half;
        return length(max(q, float3(0.0))) + min(max(q.x, max(q.y, q.z)), 0.0);
    }
    float k0 = length(p / half);
    float k1 = length(p / (half * half));
    return k1 > 0.0 ? k0 * (k0 - 1.0) / k1 : -min(half.x, min(half.y, half.z));
}

// The share (t0, t1) of the object segment `p` → `p + d` inside the shape, t0 >= t1 when it misses
// (`FogVolumePlacement::span`, M21 21.124).
float2 fog_volume_span(float3 p, float3 d, float3 size, float shape) {
    float3 half = size * 0.5;
    if (shape < 0.5) {
        float2 t = float2(0.0, 1.0);
        [ForceUnroll]
        for (uint i = 0; i < 3; i++) {
            if (abs(d[i]) < 1e-12) {
                if (abs(p[i]) > half[i]) { return float2(1.0, 0.0); }
                continue;
            }
            float a = (-half[i] - p[i]) / d[i];
            float b = (half[i] - p[i]) / d[i];
            t = float2(max(t.x, min(a, b)), min(t.y, max(a, b)));
        }
        return t;
    }
    float3 q = p / half;
    float3 e = d / half;
    float a = dot(e, e);
    float b = dot(q, e);
    float c = dot(q, q) - 1.0;
    float disc = b * b - a * c;
    if (a <= 0.0 || disc < 0.0) { return (a <= 0.0 && c <= 0.0) ? float2(0.0, 1.0) : float2(1.0, 0.0); }
    float r = sqrt(disc);
    return float2(max((-b - r) / a, 0.0), min((-b + r) / a, 1.0));
}

float3 fog_to_object(VolumeRows* v, float3 world) {
    return float3(dot(v.to_local[0], float4(world, 1.0)), dot(v.to_local[1], float4(world, 1.0)), dot(v.to_local[2], float4(world, 1.0)));
}

// Per froxel, the share of its slice along the column's centre ray inside the volume weights the
// medium, read at the middle of that share (M21 21.124): a box's faces fall anywhere in a slice
// and the optical depth along the ray is still the box's own, not whole slices'.
[shader("compute")]
[numthreads(4, 4, 4)]
void fog_volume_media(uint3 tid : SV_DispatchThreadID, uniform VolumePush push) {
    FogVolume* f = fog_volume(push.params);
    VolumeRows* v = (VolumeRows*)g_buffers.ptr[push.volume];
    if (any(tid >= v.count.xyz)) return;
    uint3 id = tid + v.base.xyz;
    if (any(id >= f.grid.xyz)) return;
    Frame* frame = (Frame*)g_buffers.ptr[push.frame];
    float2 uv = (float2(id.xy) + 0.5) / float2(f.grid.xy);
    float2 ndc = float2(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    float slices = float(f.grid.z);
    float3 near = fog_point(f, ndc, fog_depth_at(f, float(id.z) / slices));
    float3 far = fog_point(f, ndc, fog_depth_at(f, (float(id.z) + 1.0) / slices));
    float3 size = v.size_shape.xyz;
    float3 from = fog_to_object(v, near);
    float2 span = fog_volume_span(from, fog_to_object(v, far) - from, size, v.size_shape.w);
    if (span.x >= span.y) return;
    float share = span.y - span.x;
    float3 world = lerp(near, far, 0.5 * (span.x + span.y));
    float3 object = fog_to_object(v, world);
    float sdf = min(fog_volume_sdf(object, size, v.size_shape.w), 0.0);
    float width = v.density_fade.y * min(size.x, min(size.y, size.z)) * 0.5;
    float fade = width > 0.0 ? saturate(-sdf / width) : 1.0;
    float3 albedo = v.albedo.rgb;
    float3 e = v.emissive.rgb;
    float strength = v.emissive.w;
    float density = 1.0;
#ifdef SHAPE_SHADER
    uint4* rows = ((uint4*)g_buffers.ptr[push.materials]) + v.base.w;
    ShaderCx<FogData> cx;
    cx.d.buffer = push.materials;
    cx.d.offset = v.base.w;
    cx.d.textures = shader_base(rows) + rows[0].x;
    cx.d.slots = cx.d.textures + (SHADER_TEXTURES + 3) / 4;
    float4x4 model = float4x4(v.model[0], v.model[1], v.model[2], v.model[3]);
    cx.i = sg_fog_in(world, object, model, object / size + 0.5, size, sdf, frame.eye.xyz, frame.temporal.w);
    float4 d[SHADER_DRIVE_SLOTS];
    shader_run(cx, d);
    [ForceUnroll]
    for (uint u = 0; u < SHAPE_DRIVE_USES; u++) {
        if (DRIVE_DST[u] != 0) { continue; }
        float4 x = d[DRIVE_SRC[u]];
        if (DRIVE_FIELD[u] == DRIVE_BASE) {
            albedo = float3(drive_unit(x.x), drive_unit(x.y), drive_unit(x.z));
        } else if (DRIVE_FIELD[u] == DRIVE_EMISSIVE) {
            e = float3(drive_positive(x.x), drive_positive(x.y), drive_positive(x.z));
        } else if (DRIVE_FIELD[u] == DRIVE_STRENGTH) {
            strength = drive_positive(x.x);
        }
    }
#ifdef FOG_DENSITY_DRIVE
    // Signed (M21 21.86): a negative density removes fog; `fog_integrate` clamps the sum.
    float driven = d[FOG_DENSITY_DRIVE].x;
    density = isfinite(driven) ? driven : 0.0;
#endif
#endif
    float sigma = density * v.density_fade.x * fade * share;
    float4 media = g_storage.tex3d[f.tex.z - 1][id];
    g_storage.tex3d[f.tex.z - 1][id] = media + float4(albedo * sigma, sigma);
    float4 emission = g_storage.tex3d[f.tex.w][id];
    // Exposed, as the scattered light it joins.
    g_storage.tex3d[f.tex.w][id] = emission + float4(e * strength * fade * share * asfloat(frame.debug.y), 0.0);
}
