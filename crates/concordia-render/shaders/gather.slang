// Photon's final gather (M9 9.6a; `src/gi/photon/gather.rs`). Parameter rows: clip → world (0-3),
// the eye and the finest clipmap voxel (4), the prepass's size and the target's (5, uint), the
// prepass normals target, rays per pixel, the frame and this frame's weight (6).
import bindless;
import gi;
import trace;

struct GatherPush { uint params; uint rays; uint hits; uint target; };

static const float GATHER_SKIP = -3.0;

uint hash(uint x) {
    x ^= x >> 16; x *= 0x7feb352d; x ^= x >> 15; x *= 0x846ca68b; x ^= x >> 16;
    return x;
}

float unit(uint x) { return float(hash(x) >> 8) / 16777216.0; }

float3 cosine_dir(float3 n, float u1, float u2) {
    float3 t = abs(n.y) < 0.999 ? normalize(cross(float3(0.0, 1.0, 0.0), n)) : float3(1.0, 0.0, 0.0);
    float3 b = cross(n, t);
    float r = sqrt(u1);
    float phi = 6.28318531 * u2;
    return normalize(t * (r * cos(phi)) + b * (r * sin(phi)) + n * sqrt(max(0.0, 1.0 - u1)));
}

// One thread per ray: target pixel `i / rays`, ray `i % rays`, from the prepass surface under the
// pixel's top-left full-resolution texel (offset one finest voxel along its normal); pixels with
// no surface skip their rays.
[shader("compute")]
[numthreads(64, 1, 1)]
void gather_rays(uint3 id : SV_DispatchThreadID, uniform GatherPush push) {
    float4* p = (float4*)g_buffers.ptr[push.params];
    uint4 sizes = asuint(p[5]);
    uint4 info = asuint(p[6]);
    uint rays = info.y;
    uint pixel = id.x / rays;
    if (pixel >= sizes.z * sizes.w) return;
    uint k = id.x % rays;
    float4* ray = ((float4*)g_buffers.ptr[push.rays]) + id.x * 2;
    float4* hit = ((float4*)g_buffers.ptr[push.hits]) + id.x;
    uint2 at = uint2(pixel % sizes.z, pixel / sizes.z);
    uint2 full = min(at * 2u, sizes.xy - 1u);
    float4 nd = g_textures.tex[info.x].Load(int3(int2(full), 0));
    if (nd.w < 0.5) {
        hit[0] = float4(0.0, 0.0, 0.0, GATHER_SKIP);
        return;
    }
    float2 ndc = float2((float(full.x) + 0.5) / float(sizes.x) * 2.0 - 1.0, 1.0 - (float(full.y) + 0.5) / float(sizes.y) * 2.0);
    float4 q = float4(ndc, 1.0, 1.0);
    float4 h = float4(dot(p[0], q), dot(p[1], q), dot(p[2], q), dot(p[3], q));
    float3 eye = p[4].xyz;
    float3 x = eye + normalize(h.xyz / h.w - eye) * (nd.w - 1.0);
    float3 n = gi_octa_decode(nd.xy);
    uint seed = hash(pixel * 9781u ^ info.z * 6271u ^ k * 2851u);
    float3 d = cosine_dir(n, unit(seed), unit(seed + 1u));
    ray[0] = float4(x + n * p[4].w, 0.0);
    ray[1] = float4(d, 1e4);
    hit[0] = float4(0.0, 0.0, 0.0, TRACE_PENDING);
}

// One thread per target pixel: π × its rays' mean radiance (rays left pending read black),
// blended with last frame's by this frame's weight.
[shader("compute")]
[numthreads(64, 1, 1)]
void gather_resolve(uint3 id : SV_DispatchThreadID, uniform GatherPush push) {
    float4* p = (float4*)g_buffers.ptr[push.params];
    uint4 sizes = asuint(p[5]);
    uint4 info = asuint(p[6]);
    if (id.x >= sizes.z * sizes.w) return;
    uint rays = info.y;
    float4* hits = ((float4*)g_buffers.ptr[push.hits]) + id.x * rays;
    int2 px = int2(id.x % sizes.z, id.x / sizes.z);
    if (hits[0].w == GATHER_SKIP) {
        g_storage.tex[push.target][px] = float4(0.0);
        return;
    }
    float3 sum = float3(0.0);
    for (uint k = 0; k < rays; k++) {
        float4 h = hits[k];
        if (h.w != TRACE_PENDING) { sum += h.rgb; }
    }
    float3 e = sum * (3.14159265 / float(rays));
    float w = asfloat(info.w);
    float4 old = g_storage.tex[push.target][px];
    g_storage.tex[push.target][px] = float4(w >= 1.0 ? e : lerp(old.rgb, e, w), 1.0);
}
