// Radiosity for the surface cache's cards (M9 9.4b; `src/gi/photon/card_light.rs`): each texel of
// each lit card traces `rays` cosine-weighted rays a frame through GI's proxy scene (ray queries)
// or the global distance field and past it the far field (M10 10.7); hits read the card radiance lit earlier this frame
// (`card_lookup`), misses the sky's SH9; the next frame's direct light adds the result. The
// estimate of indirect irradiance (π / rays · Σ radiance) is blended with last frame's
// (`previous`, the pair's other texture) with weight max(1 / frames lit since the scene changed,
// floor), so a new card or a change converges fast and a settled one stays smooth.
import bindless;
import card_cache;
import clipmap;
import gi;
import sh;
#ifdef TRACE_RAY_QUERY
import bvh;
import raytracing;
#endif

struct GatherPush {
    uint cards; uint count; uint normal; uint radiance; uint indirect; uint instances;
    uint instance_count; uint clip; uint levels; uint sky; uint frame; uint rays; float floor; uint previous;
    uint work;
    // The far field (`clipmap.slang`'s `FarField`): its instance rows and count, and the atlas.
    uint far; uint far_count; uint fields; uint tables; uint atlas;
    // GI's proxy scene for ray queries: its top level, and its meshes, triangles and instances
    // (`bvh_face_normal`; M7 7.0d).
    uint tlas; uint meshes; uint tris; uint insts;
};

FarField gather_far(GatherPush push) {
    return far_field(push.far, push.far_count, push.fields, push.tables, push.atlas);
}

// A ray's first hit: how far (-1: a miss) and the normal there.
struct GatherHit { float t; float3 n; };

// The first hit along `d` from `from`: GI's proxy scene by ray query where the device has them
// (built with TRACE_RAY_QUERY), else the clipmap and past it the far field.
GatherHit gather_trace(GatherPush push, FarField far, float3 from, float3 d) {
    GatherHit hit;
    hit.t = -1.0;
    hit.n = -d;
#ifdef TRACE_RAY_QUERY
    if (push.tlas != 0xffffffffu) {
        RayDesc ray;
        ray.Origin = from;
        ray.Direction = d;
        ray.TMin = 0.0;
        ray.TMax = 1e4;
        RayQuery<RAY_FLAG_FORCE_OPAQUE> q;
        q.TraceRayInline(g_accels.accel[push.tlas], RAY_FLAG_NONE, 0xff, ray);
        while (q.Proceed()) {}
        if (q.CommittedStatus() != COMMITTED_TRIANGLE_HIT) { return hit; }
        hit.t = q.CommittedRayT();
        uint4* meshes = (uint4*)g_buffers.ptr[push.meshes];
        float4* tris = (float4*)g_buffers.ptr[push.tris];
        float4* insts = (float4*)g_buffers.ptr[push.insts];
        hit.n = bvh_face_normal(meshes, tris, insts, q.CommittedInstanceID(), q.CommittedPrimitiveIndex());
        return hit;
    }
#endif
    hit.t = clip_trace_far(push.clip, push.levels, far, from, d, 1e4);
    if (hit.t < 0.0) { return hit; }
    float3 x = from + d * hit.t;
    hit.n = clip_normal_far(push.clip, push.levels, far, x, clip_voxel_at(push.clip, push.levels, x));
    return hit;
}

uint hash(uint x) {
    x ^= x >> 16; x *= 0x7feb352d; x ^= x >> 15; x *= 0x846ca68b; x ^= x >> 16;
    return x;
}

float unit(uint x) { return float(hash(x) >> 8) / 16777216.0; }

// A cosine-weighted direction about `n` from two uniforms.
float3 cosine_dir(float3 n, float u1, float u2) {
    float3 t = abs(n.y) < 0.999 ? normalize(cross(float3(0.0, 1.0, 0.0), n)) : float3(1.0, 0.0, 0.0);
    float3 b = cross(n, t);
    float r = sqrt(u1);
    float phi = 6.28318531 * u2;
    return normalize(t * (r * cos(phi)) + b * (r * sin(phi)) + n * sqrt(max(0.0, 1.0 - u1)));
}

[shader("compute")]
[numthreads(8, 8, 1)]
void card_gather(uint3 id : SV_DispatchThreadID, uniform GatherPush push) {
    if (id.z >= push.count) return;
    CardTables tables;
    tables.cards = push.cards;
    tables.instances = push.instances;
    tables.instance_count = push.instance_count;
    tables.normal = push.normal;
    tables.radiance = push.radiance;
    float4* rows = card_rows(tables, g_buffers.ptr[push.work][id.z]);
    uint4 rect = asuint(rows[8]);
    if (id.x >= rect.z || id.y >= rect.w) return;
    int2 px = int2(rect.xy + id.xy);
    float4 nd = g_textures.tex[push.normal].Load(int3(px, 0));
    if (nd.w < 0.5) {
        g_storage.tex[push.indirect][px] = float4(0.0);
        return;
    }
    float4 clip = float4((float(id.x) + 0.5) / float(rect.z) * 2.0 - 1.0,
                         1.0 - (float(id.y) + 0.5) / float(rect.w) * 2.0, 1.0 - nd.z, 1.0);
    float4 h = float4(dot(rows[0], clip), dot(rows[1], clip), dot(rows[2], clip), dot(rows[3], clip));
    float3 x = h.xyz / h.w;
    float3 n = gi_octa_decode(nd.xy);
    // Rays start a voxel of the level holding the texel clear of it (the coarsest's beyond).
    float3 from = x + n * clip_voxel_at(push.clip, push.levels, x);
    FarField far = gather_far(push);
    float3 e = float3(0.0);
    uint seed = hash(uint(px.x) * 73856093u ^ uint(px.y) * 19349663u ^ push.frame * 83492791u);
    for (uint r = 0; r < push.rays; r++) {
        float3 d = cosine_dir(n, unit(seed + r * 2u), unit(seed + r * 2u + 1u));
        GatherHit found = gather_trace(push, far, from, d);
        if (found.t < 0.0) {
            if (push.sky != 0xffffffffu) { e += sh9_irradiance_at((float4*)g_buffers.ptr[push.sky], d) / 3.14159265; }
            continue;
        }
        float3 hit = from + d * found.t;
        // Two voxels of slack of the level holding the hit (the coarsest's beyond), as `trace_hit`.
        float slack = 2.0 * clip_voxel_at(push.clip, push.levels, hit);
        e += card_lookup(tables, hit, found.n, slack).rgb;
    }
    e = gi_stored(e * (3.14159265 / float(max(push.rays, 1u))));
    // Frames since the scene changed: a change restarts the blend, so GI follows it fast.
    float w = max(1.0 / float(max(asuint(rows[10]).z, 1u)), push.floor);
    float4 old = g_textures.tex[push.previous].Load(int3(px, 0));
    g_storage.tex[push.indirect][px] = float4(w >= 1.0 ? e : lerp(old.rgb, e, w), 1.0);
}
