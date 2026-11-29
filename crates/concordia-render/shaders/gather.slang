// Photon's final gather (M9 9.6a, 9.6b; `src/gi/photon/gather.rs`). Parameter rows: clip → world
// (0-3), the eye and the finest clipmap voxel (4), the prepass's size and the target's (5, uint),
// the prepass normals target, rays per pixel, the frame and this frame's weight (6), last frame's
// world → clip (7-10), last frame's eye and whether there is history (11).
import bindless;
import gi;
import trace;

// `kind`: 0 diffuse (irradiance), 1 specular (reflected radiance; M9 9.7a).
struct GatherPush { uint params; uint rays; uint hits; uint target; uint history; uint kind; uint display; uint _c; };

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

// A direction sampling the GGX lobe (α = roughness²) of normal `n` seen from `v`: a microfacet
// normal drawn from the distribution, the view mirrored about it (about `n` if that falls below).
float3 ggx_dir(float3 n, float3 v, float roughness, float u1, float u2) {
    float a = roughness * roughness;
    float cos_t = sqrt((1.0 - u2) / (1.0 + (a * a - 1.0) * u2));
    float sin_t = sqrt(max(0.0, 1.0 - cos_t * cos_t));
    float phi = 6.28318531 * u1;
    float3 t = abs(n.y) < 0.999 ? normalize(cross(float3(0.0, 1.0, 0.0), n)) : float3(1.0, 0.0, 0.0);
    float3 b = cross(n, t);
    float3 m = normalize(t * (sin_t * cos(phi)) + b * (sin_t * sin(phi)) + n * cos_t);
    float3 l = reflect(-v, m);
    return dot(l, n) > 0.0 ? l : reflect(-v, n);
}

// The prepass surface under target pixel `at` (its top-left full-resolution texel): its world
// position and normal (false where nothing was drawn).
bool surface(float4* p, uint2 at, out float3 x, out float3 n) {
    float r;
    return surface_rough(p, at, x, n, r);
}

// `surface` with the first closure's roughness.
bool surface_rough(float4* p, uint2 at, out float3 x, out float3 n, out float roughness) {
    uint4 sizes = asuint(p[5]);
    uint2 full = min(at * 2u, sizes.xy - 1u);
    float4 nd = g_textures.tex[asuint(p[6]).x].Load(int3(int2(full), 0));
    x = float3(0.0);
    n = float3(0.0, 1.0, 0.0);
    roughness = nd.z;
    if (nd.w < 0.5) { return false; }
    float2 ndc = float2((float(full.x) + 0.5) / float(sizes.x) * 2.0 - 1.0, 1.0 - (float(full.y) + 0.5) / float(sizes.y) * 2.0);
    float4 q = float4(ndc, 1.0, 1.0);
    float4 h = float4(dot(p[0], q), dot(p[1], q), dot(p[2], q), dot(p[3], q));
    float3 eye = p[4].xyz;
    x = eye + normalize(h.xyz / h.w - eye) * (nd.w - 1.0);
    n = gi_octa_decode(nd.xy);
    return true;
}

// Last frame's irradiance at `x`: the other texture of the pair under `x` seen through last
// frame's view, where its view distance agrees (false: no history there).
bool history_at(float4* p, uint history, float3 x, out float3 old) {
    old = float3(0.0);
    if (p[11].w < 0.5) { return false; }
    float4 q = float4(x, 1.0);
    float4 c = float4(dot(p[7], q), dot(p[8], q), dot(p[9], q), dot(p[10], q));
    if (c.w <= 0.0) { return false; }
    float2 ndc = c.xy / c.w;
    if (any(abs(ndc) >= 1.0)) { return false; }
    uint4 sizes = asuint(p[5]);
    float2 uv = float2(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    int2 px = int2(min(uint2(uv * float2(sizes.zw)), sizes.zw - 1u));
    float4 h = g_textures.tex[history].Load(int3(px, 0));
    float expected = distance(p[11].xyz, x);
    if (abs(h.w - expected) > 0.05 * expected + 0.05) { return false; }
    old = h.rgb;
    return true;
}

// One thread per ray: target pixel `i / rays`, ray `i % rays`, from the prepass surface under the
// pixel (offset one finest voxel along its normal), cosine-weighted (diffuse) or along the GGX
// lobe (specular); pixels with no surface skip their rays.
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
    float3 x;
    float3 n;
    float roughness;
    if (!surface_rough(p, at, x, n, roughness)) {
        hit[0] = float4(0.0, 0.0, 0.0, GATHER_SKIP);
        return;
    }
    uint seed = hash(pixel * 9781u ^ info.z * 6271u ^ k * 2851u);
    float3 v = normalize(p[4].xyz - x);
    float3 d = push.kind == 1 ? ggx_dir(n, v, roughness, unit(seed), unit(seed + 1u)) : cosine_dir(n, unit(seed), unit(seed + 1u));
    ray[0] = float4(x + n * p[4].w, 0.0);
    ray[1] = float4(d, 1e4);
    hit[0] = float4(0.0, 0.0, 0.0, TRACE_PENDING);
}

// One thread per target pixel: π × its rays' mean radiance (rays left pending read black),
// blended by this frame's weight with last frame's at the same surface (none there: this frame's
// alone); the view distance in w, for the next frame's reprojection.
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
    // Irradiance is π × the mean radiance; a reflection is the mean radiance itself.
    float3 e = sum * ((push.kind == 1 ? 1.0 : 3.14159265) / float(rays));
    float3 x;
    float3 n;
    surface(p, uint2(px), x, n);
    float w = asfloat(info.w);
    float3 old;
    bool kept = w < 1.0 && history_at(p, push.history, x, old);
    g_storage.tex[push.target][px] = float4(kept ? lerp(old, e, w) : e, distance(p[4].xyz, x));
}

// One thread per target pixel (M9 9.7b): an edge-aware 5 × 5 blur of the resolved gather into the
// display texture the forward pass reads (the unfiltered pair stays the history): each neighbour
// weighted by distance on screen (for reflections, out to their lobe's width), by how far its
// prepass normal agrees and by how near its view distance is, so noise drops on a surface without
// bleeding across its edges.
[shader("compute")]
[numthreads(64, 1, 1)]
void gather_filter(uint3 id : SV_DispatchThreadID, uniform GatherPush push) {
    float4* p = (float4*)g_buffers.ptr[push.params];
    uint4 sizes = asuint(p[5]);
    if (id.x >= sizes.z * sizes.w) return;
    int2 px = int2(id.x % sizes.z, id.x / sizes.z);
    uint normals = asuint(p[6]).x;
    float4 c = g_textures.tex[normals].Load(int3(int2(min(uint2(px) * 2u, sizes.xy - 1u)), 0));
    if (c.w < 0.5) {
        g_storage.tex[push.display][px] = float4(0.0);
        return;
    }
    float3 n0 = gi_octa_decode(c.xy);
    float d0 = c.w - 1.0;
    // A reflection is blurred no wider than its lobe: a mirror not at all (roughness 0.5 and
    // up, as wide as irradiance).
    float reach = push.kind == 1 ? saturate(c.z / 0.5) : 1.0;
    float spread = 4.5 * reach * reach + 1e-4;
    float3 sum = float3(0.0);
    float total = 0.0;
    for (int dy = -2; dy <= 2; dy++) {
        for (int dx = -2; dx <= 2; dx++) {
            int2 q = clamp(px + int2(dx, dy), int2(0), int2(sizes.zw) - 1);
            float4 nq = g_textures.tex[normals].Load(int3(int2(min(uint2(q) * 2u, sizes.xy - 1u)), 0));
            if (nq.w < 0.5) { continue; }
            float agree = pow(saturate(dot(n0, gi_octa_decode(nq.xy))), 32.0);
            float near = exp(-abs(nq.w - 1.0 - d0) / (0.02 * d0 + 0.02));
            float w = exp(-float(dx * dx + dy * dy) / spread) * agree * near;
            sum += w * g_textures.tex[push.target].Load(int3(q, 0)).rgb;
            total += w;
        }
    }
    g_storage.tex[push.display][px] = float4(total > 0.0 ? sum / total : float3(0.0), d0);
}
