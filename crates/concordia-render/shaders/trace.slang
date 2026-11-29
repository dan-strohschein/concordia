// What every tracer of the chain shares (M9 9.5; `src/gi/photon/tracer.rs`): the push layout, the
// ray and hit rows, and the shading of hits (from the surface cache's cards) and misses (the sky).
module trace;
import bindless;
import card_cache;
import clipmap;
import sh;

public static const float TRACE_PENDING = -1.0;
public static const float TRACE_MISS = -2.0;

public struct TracePush {
    public uint rays; public uint hits; public uint count; public uint clip; public uint levels; public uint cards;
    public uint instances; public uint instance_count; public uint normal; public uint radiance; public uint sky; public uint tlas;
};

public float4* trace_hits(TracePush push) { return (float4*)g_buffers.ptr[push.hits]; }
public float4* trace_ray(TracePush push, uint i) { return ((float4*)g_buffers.ptr[push.rays]) + i * 2; }

// A miss along `d`: the sky's radiance.
public float4 trace_miss(TracePush push, float3 d) {
    float3 sky = push.sky != 0xffffffffu ? sh9_irradiance_at((float4*)g_buffers.ptr[push.sky], d) / 3.14159265 : float3(0.0);
    return float4(sky, TRACE_MISS);
}

// A hit at `x`, `t` along the ray: the radiance of the card under it (the normal from the
// distance field's gradient; two of the hit level's voxels of slack); black without a scene.
public float4 trace_hit(TracePush push, float3 x, float t) {
    if (push.levels == 0) { return float4(0.0, 0.0, 0.0, t); }
    CardTables tables;
    tables.cards = push.cards;
    tables.instances = push.instances;
    tables.instance_count = push.instance_count;
    tables.normal = push.normal;
    tables.radiance = push.radiance;
    float slack = 2.0 * clip_voxel_at(push.clip, push.levels, x);
    float4 lit = card_lookup(tables, x, clip_normal(push.clip, push.levels, x), slack);
    return float4(lit.rgb, t);
}
