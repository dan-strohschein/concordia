// Light for the draws without lit cards of their own (M7 7.0d; `src/gi/photon/loose.rs`): each
// one's irradiance at the middle of its box's six faces, facing outward along each world axis.
// The sun and the punctual lights are shadowed as the cards' are; the indirect part is the
// radiance cache's, or beyond it the sky along a few fixed rays. Nothing is kept between frames,
// so a moving object's light follows it. A hit blends the faces by its normal squared (an
// ambient cube: McTaggart, "Half-Life 2 / Valve Source Shading", GDC 2004).
import bindless;
import card_cache;
import clipmap;
import dispatch;
import gi;
import light;
import radiance_cache;
import sh;
#ifdef TRACE_RAY_QUERY
import raytracing;
#endif

struct LoosePush {
    // The card instances, the first loose one, their count and where the light goes.
    uint instances; uint first; uint count; uint out;
    uint lights; uint light_count; uint sun; uint sky;
    uint clip; uint levels;
    // The radiance cache's table + 1 (0: none).
    uint cache;
    // GI's proxy scene's top level, for ray queries (`NO_CARD`: none).
    uint tlas;
    // The far field (`clipmap.slang`'s `FarField`).
    uint far; uint far_count; uint fields; uint tables; uint atlas; uint _b; uint _c; uint _d;
};

static const uint SKY_RAYS = 4;

// Whether nothing lies along `dir` from `origin` within `dist`: a ray query where built with them,
// else the distance field and the far field.
bool clear(LoosePush push, FarField far, float3 origin, float3 dir, float dist) {
#ifdef TRACE_RAY_QUERY
    if (push.tlas != NO_CARD) {
        RayDesc r;
        r.Origin = origin;
        r.Direction = dir;
        r.TMin = 0.0;
        r.TMax = dist;
        RayQuery<RAY_FLAG_FORCE_OPAQUE | RAY_FLAG_ACCEPT_FIRST_HIT_AND_END_SEARCH> q;
        q.TraceRayInline(g_accels.accel[push.tlas], RAY_FLAG_NONE, 0xff, r);
        while (q.Proceed()) {}
        return q.CommittedStatus() != COMMITTED_TRIANGLE_HIT;
    }
#endif
    return clip_visible_far(push.clip, push.levels, far, origin, dir, dist);
}

// The sky's irradiance at `from` facing `n`, along a few fixed rays (none: no sky).
float3 sky_light(LoosePush push, FarField far, float3 from, float3 n) {
    if (push.sky == 0xffffffffu) { return float3(0.0); }
    float3 side = normalize(cross(abs(n.y) < 0.9 ? float3(0, 1, 0) : float3(1, 0, 0), n));
    float3 up = cross(n, side);
    float3 sum = float3(0.0);
    for (uint i = 0; i < SKY_RAYS; i++) {
        // Cosine-weighted, at 45 degrees round the normal.
        float a = (float(i) + 0.5) / float(SKY_RAYS) * 6.28318530718;
        float3 d = normalize(n + cos(a) * side + sin(a) * up);
        if (clear(push, far, from, d, 1e4)) {
            sum += sh9_irradiance_at((float4*)g_buffers.ptr[push.sky], d);
        }
    }
    return sum / float(SKY_RAYS);
}

[shader("compute")]
[numthreads(64, 1, 1)]
void card_loose(uint3 id : SV_DispatchThreadID, uniform LoosePush push) {
    uint index = dispatch_index(id, 64);
    if (index >= push.count * LOOSE_FACES) { return; }
    uint i = index / LOOSE_FACES;
    uint face = index % LOOSE_FACES;
    float4* box = ((float4*)g_buffers.ptr[push.instances]) + (push.first + i) * 2;
    float3 n = float3(0.0);
    n[face / 2] = (face & 1) == 0 ? 1.0 : -1.0;
    float3 x = (box[0].xyz + box[1].xyz) * 0.5 + n * (box[1].xyz - box[0].xyz) * 0.5;
    float3 from = x + n * (2.0 * clip_voxel_at(push.clip, push.levels, x));
    FarField far = far_field(push.far, push.far_count, push.fields, push.tables, push.atlas);
    float3 e = float3(0.0);
    float4* sun = (float4*)g_buffers.ptr[push.sun];
    if (sun[0].w > 0.5) {
        float3 l = -normalize(sun[0].xyz);
        float ndl = dot(n, l);
        if (ndl > 0.0 && clear(push, far, from, l, 1e4)) { e += sun[1].rgb * ndl; }
    }
    float4* lights = (float4*)g_buffers.ptr[push.lights];
    for (uint k = 0; k < push.light_count; k++) {
        LightSample s = punctual_sample(lights, k, x, n, 0.0);
        if (!s.reaches) { continue; }
        float3 to_light = x + s.l * s.dist - from;
        if (s.shadowed && !clear(push, far, from, normalize(to_light), length(to_light))) { continue; }
        e += s.e;
    }
    if (push.cache != 0 && cache_covers(push.cache - 1, from)) {
        float4 share;
        e += cache_irradiance(push.cache - 1, from, n, n, share);
    } else {
        e += sky_light(push, far, from, n);
    }
    ((float4*)g_buffers.ptr[push.out])[index] = float4(gi_stored(e), 0.0);
}
