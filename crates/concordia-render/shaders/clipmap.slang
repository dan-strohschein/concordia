// The global distance field's clipmap (M9 9.2b; `src/gi/photon/clipmap_gpu.rs`): each level a 3D
// R32Float texture holding the signed distance at every world voxel's centre, addressed
// toroidally (world voxel mod the resolution, which a repeat sampler wraps), truncated to the
// level's margin. `clipmap_compose` rebuilds dirty bricks from the instances' mesh fields
// (`sdf.slang`); `clip_distance` and `clip_trace` read a level.
module clipmap;
import bindless;
import bvh;
import dispatch;
import sdf;
import wrap;

// A level's three rows: voxel (float bits), resolution, truncation (float bits), texture; the
// bounds' min; their max.
public struct ClipLevel { public float voxel; public uint res; public float trunc; public uint tex; public float3 lo; public float3 hi; };

public ClipLevel clip_level(uint params, uint k) {
    uint4* r = ((uint4*)g_buffers.ptr[params]) + k * 3;
    ClipLevel l;
    l.voxel = asfloat(r[0].x);
    l.res = r[0].y;
    l.trunc = asfloat(r[0].z);
    l.tex = r[0].w;
    l.lo = asfloat(r[1].xyz);
    l.hi = asfloat(r[2].xyz);
    return l;
}

public bool clip_holds(ClipLevel l, float3 p) { return all(p >= l.lo) && all(p <= l.hi); }

// The level's distance at `p` (trilinear; the repeat sampler wraps the toroidal texture).
public float clip_distance(ClipLevel l, float3 p) {
    float3 uvw = p / l.voxel / float(l.res);
    return g_textures.tex3d[l.tex].SampleLevel(g_textures.samplers[SAMPLER_LINEAR_REPEAT], uvw, 0.0).r;
}

// The first hit along `dir` (unit) from `origin` within (`t_min`, `t_max`) on one level: where
// the ray comes within half a voxel of a surface; -1 for a miss (or on leaving the level).
public float clip_trace(ClipLevel l, float3 origin, float3 dir, float t_min, float t_max) {
    float eps = 0.5 * l.voxel;
    float t = t_min;
    for (uint i = 0; i < 256 && t <= t_max; i++) {
        float3 p = origin + dir * t;
        if (!clip_holds(l, p)) { return -1.0; }
        float d = clip_distance(l, p);
        if (d < eps) { return t; }
        t += max(d, eps * 0.5);
    }
    return -1.0;
}

// The first hit along `dir` (unit) from `origin` within `dist` on the clipmap's `levels` (finest
// first: the march moves to a coarser level as it leaves one; beyond them all, a miss), or -1.
// The march stops within half a voxel of a surface; the hit is then moved to where the last two
// samples' distances reach zero (exact on flat surfaces, so grazing rays land on them rather than
// up to eps / sin θ short), by at most four voxels. The caller starts `origin` clear of its own
// surface.
public float clip_trace_all(uint params, uint levels, float3 origin, float3 dir, float dist) {
    float t = 0.0;
    float t_prev = -1.0;
    float d_prev = 0.0;
    for (uint k = 0; k < levels; k++) {
        ClipLevel l = clip_level(params, k);
        float eps = 0.5 * l.voxel;
        for (uint i = 0; i < 128 && t < dist; i++) {
            float3 p = origin + dir * t;
            if (!clip_holds(l, p)) { break; }
            float d = clip_distance(l, p);
            if (d < eps) {
                if (t_prev >= 0.0 && d_prev > d) {
                    t += min(d * (t - t_prev) / (d_prev - d), 8.0 * eps);
                }
                return min(t, dist);
            }
            t_prev = t;
            d_prev = d;
            t += max(d, eps);
        }
        if (t >= dist) { return -1.0; }
    }
    return -1.0;
}

// Whether nothing lies along `dir` from `origin` within `dist` (shadow rays).
public bool clip_visible(uint params, uint levels, float3 origin, float3 dir, float dist) {
    return clip_trace_all(params, levels, origin, dir, dist) < 0.0;
}

// The voxel of the finest level holding `p` (the coarsest's beyond them all).
public float clip_voxel_at(uint params, uint levels, float3 p) {
    for (uint k = 0; k < levels; k++) {
        ClipLevel l = clip_level(params, k);
        if (clip_holds(l, p)) { return l.voxel; }
    }
    return clip_level(params, max(levels, 1u) - 1).voxel;
}

// The distance at `p` on the finest level holding it, or `far` beyond them all (Sparx's
// `scene_sdf`, M11 11.10).
public float clip_distance_at(uint params, uint levels, float3 p, float far) {
    for (uint k = 0; k < levels; k++) {
        ClipLevel l = clip_level(params, k);
        if (clip_holds(l, p)) { return clip_distance(l, p); }
    }
    return far;
}

// The surface normal near `p`: the distance's gradient on the finest level holding it.
public float3 clip_normal(uint params, uint levels, float3 p) {
    for (uint k = 0; k < levels; k++) {
        ClipLevel l = clip_level(params, k);
        if (!clip_holds(l, p)) { continue; }
        float h = 0.5 * l.voxel;
        float3 g = float3(
            clip_distance(l, p + float3(h, 0, 0)) - clip_distance(l, p - float3(h, 0, 0)),
            clip_distance(l, p + float3(0, h, 0)) - clip_distance(l, p - float3(0, h, 0)),
            clip_distance(l, p + float3(0, 0, h)) - clip_distance(l, p - float3(0, 0, h)));
        return length(g) > 0.0 ? normalize(g) : float3(0.0, 1.0, 0.0);
    }
    return float3(0.0, 1.0, 0.0);
}

// Rows per instance (`src/gi/photon/clipmap_gpu.rs`): world → instance (3), (min, smallest scale),
// (max, field record), (largest scale), the mesh's bounds' min and max, instance → world's linear
// part (3); the bounds are its field's, in the world.
public static const uint CLIP_INSTANCE_ROWS = 11;

// Instance rows `at`'s distance at world point `p`, untruncated, as
// `concordia_photon::clipmap::instance_distance`: outside the field's bounds, the world distance
// to the mesh's own bounds; inside, the field's distance divided by how much the placement
// stretches its gradient there (|Rᵀ n|, between the smallest and largest axis scale).
public float clip_instance_distance(float4* rows, uint at, uint fields, uint tables, uint atlas, float3 p) {
    float4 lo = rows[at + 3];
    float4 hi = rows[at + 4];
    float4 q = float4(p, 1.0);
    float3 local = float3(dot(rows[at], q), dot(rows[at + 1], q), dot(rows[at + 2], q));
    SdfField f = sdf_field(fields, asuint(hi.w));
    if (any(local < f.origin) || any(local > f.far)) {
        float3 gap = local - clamp(local, rows[at + 6].xyz, rows[at + 7].xyz);
        return length(float3(dot(rows[at + 8].xyz, gap), dot(rows[at + 9].xyz, gap), dot(rows[at + 10].xyz, gap)));
    }
    float dl = sdf_distance(f, tables, atlas, local);
    // The same scale along every axis: no gradient needed.
    if (rows[at + 5].x <= lo.w * 1.0001) { return dl * lo.w; }
    float h = f.voxel;
    float3 g = float3(
        sdf_distance(f, tables, atlas, local + float3(h, 0, 0)) - sdf_distance(f, tables, atlas, local - float3(h, 0, 0)),
        sdf_distance(f, tables, atlas, local + float3(0, h, 0)) - sdf_distance(f, tables, atlas, local - float3(0, h, 0)),
        sdf_distance(f, tables, atlas, local + float3(0, 0, h)) - sdf_distance(f, tables, atlas, local - float3(0, 0, h)));
    float3 n = length(g) > 0.0 ? normalize(g) : float3(0.0);
    float stretch = length(rows[at].xyz * n.x + rows[at + 1].xyz * n.y + rows[at + 2].xyz * n.z);
    float k = stretch > 0.0 ? clamp(1.0 / stretch, lo.w, rows[at + 5].x) : lo.w;
    return dl * k;
}

// The far field (M9 9.8b2): the instances reaching past the clipmap's coarsest level, in rows as
// the composition's (for that level), traced in their own fields beyond the clipmap.
public struct FarField { public uint rows; public uint count; public uint fields; public uint tables; public uint atlas; };

// A far field from its push words: instance rows and count, the atlas's records, tables, texture.
public FarField far_field(uint rows, uint count, uint fields, uint tables, uint atlas) {
    FarField f;
    f.rows = rows;
    f.count = count;
    f.fields = fields;
    f.tables = tables;
    f.atlas = atlas;
    return f;
}

// Whether `p` lies within the clipmap's coarsest level.
public bool clip_reaches(uint params, uint levels, float3 p) {
    return levels != 0 && clip_holds(clip_level(params, levels - 1), p);
}

// Where the ray from `origin` (inside) along `dir` (unit) leaves the clipmap's coarsest level.
public float clip_exit(uint params, uint levels, float3 origin, float3 dir) {
    ClipLevel l = clip_level(params, max(levels, 1u) - 1);
    float3 inv = 1.0 / select(abs(dir) > 1e-8, dir, float3(1e-8));
    float3 far = max((l.lo - origin) * inv, (l.hi - origin) * inv);
    return max(min(far.x, min(far.y, far.z)), 0.0);
}

// The far field's hierarchy over its instances' bounds (M7 7.0d), after the instance rows and a
// spare instance's: its leaf order, four words to a row, then its nodes.
uint* far_order(FarField f) { return (uint*)(((float4*)g_buffers.ptr[f.rows]) + (f.count + 1) * CLIP_INSTANCE_ROWS); }
float4* far_nodes(FarField f) {
    return ((float4*)g_buffers.ptr[f.rows]) + (f.count + 1) * CLIP_INSTANCE_ROWS + (f.count + 3) / 4;
}

// The distance from `p` to far instance `i`.
public float far_distance(FarField f, uint i, float3 p) {
    return clip_instance_distance((float4*)g_buffers.ptr[f.rows], i * CLIP_INSTANCE_ROWS, f.fields, f.tables, f.atlas, p);
}

// The first hit along `dir` from `origin` within (`t0`, `t1`) on far instance `i`, sphere traced
// inside its bounds to within `eps`; -1 for a miss.
public float far_instance_trace(FarField f, uint i, float3 origin, float3 dir, float t0, float t1, float eps) {
    float4* rows = ((float4*)g_buffers.ptr[f.rows]) + i * CLIP_INSTANCE_ROWS;
    float3 inv = 1.0 / select(abs(dir) > 1e-8, dir, float3(1e-8));
    float3 a = (rows[3].xyz - origin) * inv;
    float3 b = (rows[4].xyz - origin) * inv;
    float3 near = min(a, b);
    float3 far = max(a, b);
    float t = max(max(near.x, max(near.y, near.z)), t0);
    float leave = min(min(far.x, min(far.y, far.z)), t1);
    for (uint s = 0; s < 128 && t <= leave; s++) {
        float d = far_distance(f, i, origin + dir * t);
        if (d < eps) { return t; }
        t += max(d, eps);
    }
    return -1.0;
}

// The nearest hit of the far instances the hierarchy finds along a ray.
struct FarSearch : IBvhRayVisitor {
    FarField f; float3 origin; float3 dir; float t0; float eps;
    float best; uint traced;

    [mutating] void visit(uint i, inout float tmax) {
        traced++;
        float t = far_instance_trace(f, i, origin, dir, t0, tmax, eps);
        if (t >= 0.0) { best = t; tmax = t; }
    }
};

// `far_trace`, also giving how many instances it sphere traced.
public float far_trace_counted(FarField f, float3 origin, float3 dir, float t0, float t1, float voxel, out uint traced) {
    traced = 0;
    if (f.count == 0) { return -1.0; }
    FarSearch s;
    s.f = f; s.origin = origin; s.dir = dir; s.t0 = t0; s.eps = 0.5 * voxel; s.best = -1.0; s.traced = 0;
    BvhRay r = { origin, dir, t0, t1 };
    bvh_ray_walk(far_nodes(f), far_order(f), r, s);
    traced = s.traced;
    return s.best;
}

// The first hit along `dir` (unit) from `origin` within (`t0`, `t1`) on the far field, to within
// half of `voxel`: the instances whose bounds the ray crosses, found through the hierarchy, each
// sphere traced alone; -1 for a miss.
public float far_trace(FarField f, float3 origin, float3 dir, float t0, float t1, float voxel) {
    uint traced;
    return far_trace_counted(f, origin, dir, t0, t1, voxel, traced);
}

// The far instance nearest a point, of those the hierarchy finds round it.
struct FarNearest : IBvhPointVisitor {
    FarField f; float3 p;
    float nearest; uint found;

    [mutating] void visit(uint i) {
        float d = far_distance(f, i, p);
        if (d < nearest) { nearest = d; found = i; }
    }
};

// Far instance `i`'s surface normal near `p`: its distance's gradient over `voxel`.
public float3 far_instance_normal(FarField f, uint i, float3 p, float voxel) {
    float h = 0.5 * voxel;
    float3 g = float3(
        far_distance(f, i, p + float3(h, 0, 0)) - far_distance(f, i, p - float3(h, 0, 0)),
        far_distance(f, i, p + float3(0, h, 0)) - far_distance(f, i, p - float3(0, h, 0)),
        far_distance(f, i, p + float3(0, 0, h)) - far_distance(f, i, p - float3(0, 0, h)));
    return length(g) > 0.0 ? normalize(g) : float3(0.0, 1.0, 0.0);
}

// The far field's surface normal near `p`, a hit: that of the nearest instance whose bounds lie
// within `voxel` of it (up when none do).
public float3 far_normal(FarField f, float3 p, float voxel) {
    FarNearest s;
    s.f = f; s.p = p; s.nearest = 1e30; s.found = 0xffffffffu;
    if (f.count > 0) { bvh_point_walk(far_nodes(f), far_order(f), p, voxel, s); }
    return s.found != 0xffffffffu ? far_instance_normal(f, s.found, p, voxel) : float3(0.0, 1.0, 0.0);
}

// `clip_trace_all` continued past the coarsest level through the far field `f` (M9 9.8b2; the
// cards' rays since M10 10.7): from where the ray leaves the clipmap, or from its start when that
// lies beyond it (nothing within the clipmap is traced from there). -1 for a miss.
public float clip_trace_far(uint params, uint levels, FarField f, float3 origin, float3 dir, float dist) {
    float t = clip_trace_all(params, levels, origin, dir, dist);
    if (t >= 0.0 || f.count == 0 || levels == 0) { return t; }
    float t0 = clip_reaches(params, levels, origin) ? clip_exit(params, levels, origin, dir) : 0.0;
    return far_trace(f, origin, dir, t0, dist, clip_level(params, levels - 1).voxel);
}

// Whether nothing lies along `dir` from `origin` within `dist`, the far field included.
public bool clip_visible_far(uint params, uint levels, FarField f, float3 origin, float3 dir, float dist) {
    return clip_trace_far(params, levels, f, origin, dir, dist) < 0.0;
}

// The surface normal near hit `x`: the clipmap's gradient, or beyond it the far field's (gradient
// step `voxel`).
public float3 clip_normal_far(uint params, uint levels, FarField f, float3 x, float voxel) {
    if (f.count == 0 || clip_reaches(params, levels, x)) { return clip_normal(params, levels, x); }
    return far_normal(f, x, voxel);
}

struct ComposePush {
    uint params; uint level; uint instances; uint first_instance; uint instance_count;
    uint fields; uint tables; uint atlas; uint bricks; uint first_brick; uint brick_count; uint brick;
};

// Instances a group culls at a time (a bit each), and its voxels' box: of the instances near it,
// each voxel then tests its own.
static const uint COMPOSE_CHUNK = 2048;
groupshared uint g_near[COMPOSE_CHUNK / 32];
groupshared int g_lo[3];
groupshared int g_hi[3];

// Whether instance rows `at`'s bounds, grown by `reach`, meet the box `lo`..`hi`.
bool compose_near(float4* rows, uint at, float3 lo, float3 hi, float reach) {
    return all(hi >= rows[at + 3].xyz - reach) && all(lo <= rows[at + 4].xyz + reach);
}

// One thread per voxel of the listed bricks: the minimum over the instances whose bounds (grown
// by the truncation) hold the voxel, of `clip_instance_distance`, clamped to ± the truncation.
[shader("compute")]
[numthreads(64, 1, 1)]
void clipmap_compose(uint3 dtid : SV_DispatchThreadID, uint lane : SV_GroupIndex, uniform ComposePush push) {
    uint idx = dispatch_index(dtid, 64);
    uint per = push.brick * push.brick * push.brick;
    uint b = idx / per;
    bool used = b < push.brick_count;
    uint v = idx % per;
    int3 brick = used ? ((int4*)g_buffers.ptr[push.bricks])[push.first_brick + b].xyz : int3(0);
    int3 w = brick * int(push.brick) + int3(v % push.brick, (v / push.brick) % push.brick, v / (push.brick * push.brick));
    if (lane < 3) { g_lo[lane] = 0x7fffffff; g_hi[lane] = -0x7fffffff; }
    GroupMemoryBarrierWithGroupSync();
    for (uint a = 0; a < 3 && used; a++) {
        InterlockedMin(g_lo[a], w[a]);
        InterlockedMax(g_hi[a], w[a]);
    }
    GroupMemoryBarrierWithGroupSync();
    ClipLevel l = clip_level(push.params, push.level);
    float3 p = (float3(w) + 0.5) * l.voxel;
    float3 lo = (float3(g_lo[0], g_lo[1], g_lo[2]) + 0.5) * l.voxel;
    float3 hi = (float3(g_hi[0], g_hi[1], g_hi[2]) + 0.5) * l.voxel;
    float d = l.trunc;
    float4* rows = (float4*)g_buffers.ptr[push.instances];
    for (uint first = 0; first < push.instance_count; first += COMPOSE_CHUNK) {
        uint count = min(push.instance_count - first, COMPOSE_CHUNK);
        g_near[lane] = 0;
        GroupMemoryBarrierWithGroupSync();
        for (uint i = lane; i < count; i += 64) {
            uint at = (push.first_instance + first + i) * CLIP_INSTANCE_ROWS;
            if (compose_near(rows, at, lo, hi, l.trunc)) { InterlockedOr(g_near[i / 32], 1u << (i % 32)); }
        }
        GroupMemoryBarrierWithGroupSync();
        for (uint k = 0; k < (count + 31) / 32 && used; k++) {
            for (uint bits = g_near[k]; bits != 0; bits &= bits - 1) {
                uint at = (push.first_instance + first + k * 32 + firstbitlow(bits)) * CLIP_INSTANCE_ROWS;
                if (!compose_near(rows, at, p, p, l.trunc)) { continue; }
                d = min(d, clip_instance_distance(rows, at, push.fields, push.tables, push.atlas, p));
            }
        }
        GroupMemoryBarrierWithGroupSync();
    }
    if (used) { g_storage.tex3d[l.tex][wrap(w, int3(int(l.res)))] = float4(clamp(d, -l.trunc, l.trunc), 0.0, 0.0, 0.0); }
}
