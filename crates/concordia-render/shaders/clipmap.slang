// The global distance field's clipmap (M9 9.2b; `src/gi/photon/clipmap_gpu.rs`): each level a 3D
// R32Float texture holding the signed distance at every world voxel's centre, addressed
// toroidally (world voxel mod the resolution, which a repeat sampler wraps), truncated to the
// level's margin. `clipmap_compose` rebuilds dirty bricks from the instances' mesh fields
// (`sdf.slang`); `clip_distance` and `clip_trace` read a level.
module clipmap;
import bindless;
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
// The caller starts `origin` clear of its own surface.
public float clip_trace_all(uint params, uint levels, float3 origin, float3 dir, float dist) {
    float t = 0.0;
    for (uint k = 0; k < levels; k++) {
        ClipLevel l = clip_level(params, k);
        float eps = 0.5 * l.voxel;
        for (uint i = 0; i < 128 && t < dist; i++) {
            float3 p = origin + dir * t;
            if (!clip_holds(l, p)) { break; }
            float d = clip_distance(l, p);
            if (d < eps) { return t; }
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

struct ComposePush {
    uint params; uint level; uint instances; uint first_instance; uint instance_count;
    uint fields; uint tables; uint atlas; uint bricks; uint first_brick; uint brick_count; uint brick;
};

// One thread per voxel of the listed bricks: the minimum over the instances whose bounds (grown
// by the truncation) hold the voxel, of the field's distance in instance space times its scale,
// clamped to ± the truncation. Instance rows: world → instance (3 rows), (min, scale),
// (max, field record).
[shader("compute")]
[numthreads(64, 1, 1)]
void clipmap_compose(uint3 id : SV_DispatchThreadID, uniform ComposePush push) {
    uint per = push.brick * push.brick * push.brick;
    uint b = id.x / per;
    if (b >= push.brick_count) return;
    uint v = id.x % per;
    int3 brick = ((int4*)g_buffers.ptr[push.bricks])[push.first_brick + b].xyz;
    int3 w = brick * int(push.brick) + int3(v % push.brick, (v / push.brick) % push.brick, v / (push.brick * push.brick));
    ClipLevel l = clip_level(push.params, push.level);
    float3 p = (float3(w) + 0.5) * l.voxel;
    float d = l.trunc;
    float4* rows = (float4*)g_buffers.ptr[push.instances];
    for (uint i = 0; i < push.instance_count; i++) {
        uint at = (push.first_instance + i) * 5;
        float4 lo = rows[at + 3];
        float4 hi = rows[at + 4];
        if (any(p < lo.xyz - l.trunc) || any(p > hi.xyz + l.trunc)) { continue; }
        float4 q = float4(p, 1.0);
        float3 local = float3(dot(rows[at], q), dot(rows[at + 1], q), dot(rows[at + 2], q));
        SdfField f = sdf_field(push.fields, asuint(hi.w));
        d = min(d, sdf_distance(f, push.tables, push.atlas, local) * lo.w);
    }
    g_storage.tex3d[l.tex][wrap(w, int3(int(l.res)))] = float4(clamp(d, -l.trunc, l.trunc), 0.0, 0.0, 0.0);
}
