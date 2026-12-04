// Photon's debug views (M9 9.9b; `src/gi/photon/view.rs`), one thread per half-resolution pixel
// into a texture the forward pass shows (w 1: radiance it exposes; 0: a colour shown as is): the
// surface cache's radiance and its cards under the prepass surface, and the global distance field
// traced from the camera, and the radiance cache's irradiance at the prepass surface (M9 9.9c).
// Parameter rows as the gather's (`gi_screen.slang`).
import bindless;
import dispatch;
import card_cache;
import clipmap;
import gi_screen;
import radiance_cache;

// `mode`: 0 the surface cache, 1 cards, 2 distance fields, 3 the radiance cache (`GiView`'s
// order); `cache` = the radiance cache's table + 1 (0: none).
struct ViewPush {
    uint params; uint target; uint mode; uint clip;
    uint levels; uint cards; uint instances; uint instance_count;
    uint normal; uint radiance; uint cache; uint _b;
};

static const uint VIEW_SURFACE_CACHE = 0;
static const uint VIEW_CARDS = 1;
static const uint VIEW_DISTANCE_FIELDS = 2;
static const uint VIEW_RADIANCE_CACHE = 3;

// Each cascade's tint in the radiance cache view, finest first, each of luminance 1 so the view's
// brightness is the cache's light: warm, cool, green, violet.
static const float3 CASCADE_TINTS[CACHE_MAX_CASCADES] = {
    float3(1.5, 0.9, 0.52), float3(0.61, 1.07, 1.52), float3(0.7, 1.15, 0.7), float3(1.3, 0.75, 1.6)
};

uint view_hash(uint x) {
    x ^= x >> 16; x *= 0x7feb352d; x ^= x >> 15; x *= 0x846ca68b; x ^= x >> 16;
    return x;
}

// A bright colour of its own for `card`.
float3 card_color(uint card) {
    uint h = view_hash(card + 1u);
    return float3(h & 255u, (h >> 8) & 255u, (h >> 16) & 255u) / 255.0 * 0.8 + 0.2;
}

// The camera ray through target pixel `px`: from the eye along the pixel's centre.
float3 view_dir(float4* p, uint2 px) {
    uint4 sizes = asuint(p[5]);
    float2 ndc = float2((float(px.x) + 0.5) / float(sizes.z) * 2.0 - 1.0, 1.0 - (float(px.y) + 0.5) / float(sizes.w) * 2.0);
    float4 q = float4(ndc, 1.0, 1.0);
    float4 h = float4(dot(p[0], q), dot(p[1], q), dot(p[2], q), dot(p[3], q));
    return normalize(h.xyz / h.w - p[4].xyz);
}

// The distance field's normal where the camera ray through `px` meets it (black where none does).
float3 field_view(ViewPush push, float4* p, uint2 px) {
    if (push.levels == 0) { return float3(0.0); }
    float3 o = p[4].xyz;
    float3 d = view_dir(p, px);
    float t = clip_trace_all(push.clip, push.levels, o, d, 1e4);
    if (t < 0.0) { return float3(0.0); }
    return clip_normal(push.clip, push.levels, o + d * t) * 0.5 + 0.5;
}

// The card under the prepass surface at `px`: its radiance, w 1 (the surface cache view, exposed
// by the forward pass; magenta for none) or its colour (the cards view; dark grey for none).
// Black where nothing was drawn.
float4 card_view(ViewPush push, float4* p, uint2 px) {
    float3 x;
    float3 n;
    if (!surface(p, px, x, n) || push.levels == 0) { return float4(0.0); }
    CardTables t;
    t.cards = push.cards;
    t.instances = push.instances;
    t.instance_count = push.instance_count;
    t.normal = push.normal;
    t.radiance = push.radiance;
    float slack = 2.0 * clip_voxel_at(push.clip, push.levels, x);
    int2 texel;
    uint card = card_find(t, x, n, slack, texel);
    if (push.mode == VIEW_CARDS) { return float4(card == NO_CARD ? float3(0.15) : card_color(card), 0.0); }
    if (card == NO_CARD) { return float4(1.0, 0.0, 1.0, 0.0); }
    return float4(g_textures.tex[t.radiance].Load(int3(texel, 0)).rgb, 1.0);
}

// The irradiance the radiance cache holds at the prepass surface under `px`, facing its normal, as
// a white surface reflects it (w 1: exposed), tinted by the cascades it comes from; magenta where
// the cache doesn't cover the surface, black where nothing was drawn or there is no cache.
float4 cache_view(ViewPush push, float4* p, uint2 px) {
    float3 x;
    float3 n;
    if (push.cache == 0 || !surface(p, px, x, n)) { return float4(0.0); }
    float4 share;
    float3 e = cache_irradiance(push.cache - 1, x, n, normalize(p[4].xyz - x), share);
    if (dot(share, float4(1.0)) <= 0.0) { return float4(1.0, 0.0, 1.0, 0.0); }
    float3 tint = float3(0.0);
    [ForceUnroll]
    for (uint k = 0; k < CACHE_MAX_CASCADES; k++) { tint += share[k] * CASCADE_TINTS[k]; }
    return float4(e / 3.14159265 * tint, 1.0);
}

[shader("compute")]
[numthreads(64, 1, 1)]
void gi_view(uint3 dtid : SV_DispatchThreadID, uniform ViewPush push) {
    uint idx = dispatch_index(dtid, 64);
    float4* p = (float4*)g_buffers.ptr[push.params];
    uint4 sizes = asuint(p[5]);
    if (idx >= sizes.z * sizes.w) return;
    uint2 px = uint2(idx % sizes.z, idx / sizes.z);
    float4 c;
    if (push.mode == VIEW_DISTANCE_FIELDS) {
        c = float4(field_view(push, p, px), 0.0);
    } else if (push.mode == VIEW_RADIANCE_CACHE) {
        c = cache_view(push, p, px);
    } else {
        c = card_view(push, p, px);
    }
    g_storage.tex[push.target][int2(px)] = c;
}
