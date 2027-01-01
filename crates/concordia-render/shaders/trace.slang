// What every tracer of the chain shares (M9 9.5; `src/gi/photon/tracer.rs`): the push layout, the
// ray and hit rows, and the shading of hits (from the surface cache's cards) and misses (the sky).
module trace;
import bindless;
import card_cache;
import clipmap;
import sh;
import radiance_cache;

public static const float TRACE_PENDING = -1.0;
public static const float TRACE_MISS = -2.0;

// `hit_texels`: the card texels round a hit its radiance averages, as a radius (0: its own);
// `hit_cache`: the radiance cache's table + 1 that lights a hit's indirect light in place of the
// card's radiosity (0: the card's), with `means`, the card texels' means (`card_means.slang`), in
// an atlas `side` texels wide (M9 9.7d, reflections).
public struct TracePush {
    public uint rays; public uint hits; public uint count; public uint clip; public uint levels; public uint cards;
    public uint instances; public uint instance_count; public uint normal; public uint radiance; public uint sky; public uint tlas;
    public uint hit_texels; public uint hit_cache; public uint means; public uint side;
    // The far field (M9 9.8b2): its instance rows and count, and the distance-field atlas.
    public uint far; public uint far_count; public uint fields; public uint tables; public uint atlas;
    // GI's proxies' meshes, triangles and instances (`bvh_face_normal`; M7 7.0d), for ray queries.
    public uint meshes; public uint tris; public uint insts;
    // Whose light a hit on each of those instances takes (`card_owner`).
    public uint owners;
};

public FarField trace_far(TracePush push) {
    return far_field(push.far, push.far_count, push.fields, push.tables, push.atlas);
}

// The surface normal near hit `x`: the clipmap's gradient, or beyond it the far field's.
public float3 trace_normal(TracePush push, float3 x, float voxel) {
    return clip_normal_far(push.clip, push.levels, trace_far(push), x, voxel);
}

public float4* trace_hits(TracePush push) { return (float4*)g_buffers.ptr[push.hits]; }
public float4* trace_ray(TracePush push, uint i) { return ((float4*)g_buffers.ptr[push.rays]) + i * 2; }

// A miss along `d`: the sky's radiance.
public float4 trace_miss(TracePush push, float3 d) {
    float3 sky = push.sky != 0xffffffffu ? sh9_irradiance_at((float4*)g_buffers.ptr[push.sky], d) / 3.14159265 : float3(0.0);
    return float4(sky, TRACE_MISS);
}

// A hit at `x`, `t` along the ray, its normal from the distance field's gradient (the far
// field's beyond the clipmap): `trace_hit_facing`.
public float4 trace_hit(TracePush push, float3 x, float t) {
    if (push.levels == 0) { return float4(0.0, 0.0, 0.0, t); }
    return trace_hit_facing(push, x, trace_normal(push, x, clip_voxel_at(push.clip, push.levels, x)), t, NO_CARD);
}

// A hit at `x` on a surface facing `n` of card instance `owner` (`NO_CARD`: not known), `t` along the ray: the radiance of the card under it,
// averaged over the push's `hit_texels` (two of the hit level's voxels of slack); black without a scene. With `hit_cache`,
// where the radiance cache covers the hit, its indirect light is the larger of the cache's
// irradiance there and the card's radiosity (M9 9.7d: both fall short, in different places:
// radiosity where bounce light comes from afar, as in a shadow; the probes at contact. A
// reflection shows the hit's light directly, so it shows either).
public float4 trace_hit_facing(TracePush push, float3 x, float3 n, float t, uint owner) {
    if (push.levels == 0) { return float4(0.0, 0.0, 0.0, t); }
    CardTables tables;
    tables.cards = push.cards;
    tables.instances = push.instances;
    tables.instance_count = push.instance_count;
    tables.normal = push.normal;
    tables.radiance = push.radiance;
    float slack = 2.0 * clip_voxel_at(push.clip, push.levels, x);
    CardMeans around;
    float4 lit = card_light_around(tables, x, n, slack, owner, push.hit_texels, push.means, push.side, around);
    if (push.hit_cache == 0 || push.means == NO_CARD || push.hit_texels == 0) { return float4(lit.rgb, t); }
    float3 at = x + n * slack;
    if (lit.w == 1.0 && cache_covers(push.hit_cache - 1, at)) {
        float3 cached = cache_radiance(push.hit_cache - 1, at, -n);
        lit.rgb += around.albedo * max(cached - around.indirect / 3.14159265, float3(0.0));
    }
    return float4(lit.rgb, t);
}
