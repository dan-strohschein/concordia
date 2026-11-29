// The distance-field tracer (M9 9.5a; `src/gi/photon/tracer.rs`): each pending ray sphere-traced
// through the global distance field's levels, finest first (the coarser ones are the far field);
// a hit is lit from the surface cache's cards under it, a miss sees the sky's SH9.
import bindless;
import card_cache;
import clipmap;
import sh;

static const float TRACE_PENDING = -1.0;
static const float TRACE_MISS = -2.0;

struct TracePush {
    uint rays; uint hits; uint count; uint clip; uint levels; uint cards;
    uint instances; uint instance_count; uint normal; uint radiance; uint sky; uint _pad;
};

[shader("compute")]
[numthreads(64, 1, 1)]
void trace_sdf(uint3 id : SV_DispatchThreadID, uniform TracePush push) {
    if (id.x >= push.count) return;
    float4* hits = (float4*)g_buffers.ptr[push.hits];
    if (hits[id.x].w != TRACE_PENDING) return;
    float4* r = ((float4*)g_buffers.ptr[push.rays]) + id.x * 2;
    float3 d = normalize(r[1].xyz);
    float3 o = r[0].xyz + d * r[0].w;
    float t = clip_trace_all(push.clip, push.levels, o, d, r[1].w - r[0].w);
    if (t < 0.0) {
        float3 sky = push.sky != 0xffffffffu ? sh9_irradiance_at((float4*)g_buffers.ptr[push.sky], d) / 3.14159265 : float3(0.0);
        hits[id.x] = float4(sky, TRACE_MISS);
        return;
    }
    float3 x = o + d * t;
    CardTables tables;
    tables.cards = push.cards;
    tables.instances = push.instances;
    tables.instance_count = push.instance_count;
    tables.normal = push.normal;
    tables.radiance = push.radiance;
    // The hit is within half a voxel of the surface on whichever level found it; allow two of
    // that level's voxels, as radiosity does on the finest.
    float slack = 2.0 * clip_voxel_at(push.clip, push.levels, x);
    float4 lit = card_lookup(tables, x, clip_normal(push.clip, push.levels, x), slack);
    hits[id.x] = float4(lit.rgb, r[0].w + t);
}
