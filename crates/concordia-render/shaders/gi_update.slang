// The probe update (M4 4.8b): trace each probe's rays through GI's scene (`bvh.slang`), shade
// the hits (sun, lights, emission and last frame's probes for more bounces), blend irradiance and
// distance moments into the atlases with adaptive hysteresis, each tile with its border, and
// relocate probes out of geometry. The CPU model is `src/gi` (`probe.rs`).
import bindless;
import dispatch;
import bvh;
import gi;
import light;
import sh;
#ifdef GI_RAY_QUERY
import raytracing;
#endif

struct Push { uint params; uint pass; uint _a; uint _b; };

float3 rotated(float4* p, float3 d) {
    return float3(dot(p[8].xyz, d), dot(p[9].xyz, d), dot(p[10].xyz, d));
}

// Ray `r` of a probe this frame.
float3 ray_dir(float4* p, uint r, uint n, bool held) {
    float3 d = gi_fibonacci(r, n);
    return held ? d : rotated(p, d);
}

// The nearest hit along `ray` (`any`: the first, for shadow rays): hardware ray queries against
// the top level in parameter row 22 when built with GI_RAY_QUERY (M4 4.8c), else the software
// BVH. Both give the instance's index and its proxy triangle's index, so what follows is shared.
BvhHit cast(uint4* u, Bvh b, BvhRay ray, bool any) {
#ifdef GI_RAY_QUERY
    RayDesc r;
    r.Origin = ray.o;
    r.Direction = ray.d;
    r.TMin = ray.tmin;
    r.TMax = ray.tmax;
    RayQuery<RAY_FLAG_FORCE_OPAQUE> q;
    q.TraceRayInline(g_accels.accel[u[22].x], any ? RAY_FLAG_ACCEPT_FIRST_HIT_AND_END_SEARCH : RAY_FLAG_NONE, 0xff, r);
    while (q.Proceed()) {}
    BvhHit h;
    h.found = q.CommittedStatus() == COMMITTED_TRIANGLE_HIT;
    h.t = h.found ? q.CommittedRayT() : 0.0;
    h.inst = h.found ? q.CommittedInstanceID() : 0;
    h.prim = h.found ? q.CommittedPrimitiveIndex() : 0;
    h.u = 0.0;
    h.w = 0.0;
    return h;
#else
    return bvh_intersect(b, ray, any);
#endif
}

bool blocked(uint4* u, Bvh b, float3 from, float3 to_light, float dist) {
    BvhRay s;
    s.o = from;
    s.d = to_light;
    s.tmin = 0.0;
    s.tmax = dist;
    return cast(u, b, s, true).found;
}

float3 sky(float4* p, uint4* u, float3 d) {
    if (u[11].x == 0) return float3(0.0);
    // SH9 holds irradiance; a sky of uniform radiance L has irradiance π L.
    return sh9_irradiance_at(p + 12, d) / 3.14159265;
}

// How near a light a hit still gets brighter, in probe spacings, for probes taking turns: few of
// their rays find the surfaces beside a lamp, and full inverse-square there makes light jump.
static const float GI_NEAREST_LIGHT = 0.5;

// Direct irradiance at `x` (normal `n`) from the sun and the lights, with shadow rays.
float3 direct(float4* p, uint4* u, Bvh b, float3 x, float3 n) {
    float3 e = float3(0.0);
    float eps = 1e-3 * (1.0 + max(abs(x.x), max(abs(x.y), abs(x.z))));
    float3 from = x + n * eps;
    if (u[3].w != 0) {
        float3 l = -normalize(p[3].xyz);
        float ndl = dot(n, l);
        if (ndl > 0.0 && !blocked(u, b, from, l, GI_MISS)) e += p[4].rgb * ndl;
    }
    float4* lights = (float4*)g_buffers.ptr[u[5].x];
    float nearest = u[25].z > 1 ? GI_NEAREST_LIGHT * p[0].w : 0.0;
    for (uint i = 0; i < u[5].y; i++) {
        LightSample s = punctual_sample(lights, i, x, n, nearest);
        if (!s.reaches) continue;
        if (s.shadowed && blocked(u, b, from, s.l, max(s.dist - max(s.near, eps), 0.0))) continue;
        e += s.e;
    }
    return e;
}

// One thread per ray: radiance toward the probe and the hit distance (negative: a backface).
[shader("compute")]
[numthreads(64, 1, 1)]
void gi_trace(uint3 dtid : SV_DispatchThreadID, uniform Push push) {
    uint idx = dispatch_index(dtid, 64);
    GiVolume v = gi_volume(push.params);
    float4* p = (float4*)g_buffers.ptr[push.params];
    uint4* u = (uint4*)g_buffers.ptr[push.params];
    // A group traces one ray of each of 64 probes: parallel rays from near each other read the same
    // memory.
    uint within = idx % (64 * v.rays);
    uint probe = gi_traced(v, u, idx / (64 * v.rays), within % 64);
    if (probe >= gi_probe_count(v)) return;
    uint r = within / 64;
    idx = probe * v.rays + r;
    if (skipped(v, u, probe)) return;
    Bvh b = bvh_from_rows(u[6], u[7]);
    BvhRay ray;
    ray.o = gi_probe_position(v, probe);
    ray.d = ray_dir(p, r, v.rays, gi_held(v, u, probe));
    ray.tmin = 0.0;
    ray.tmax = GI_MISS;
    BvhHit h = cast(u, b, ray, false);
    if (!h.found) {
        gi_rays(v)[idx] = float4(sky(p, u, ray.d), GI_MISS);
        return;
    }
    float3 n = bvh_face_normal(bvh_meshes(b), bvh_tris(b), bvh_insts(b), h.inst, h.prim);
    if (dot(n, ray.d) > 0.0) {
        gi_rays(v)[idx] = float4(0.0, 0.0, 0.0, -GI_BACKFACE * h.t);
        return;
    }
    float3 x = ray.o + ray.d * h.t;
    uint* looks_of = (uint*)g_buffers.ptr[u[5].w];
    float4* looks = (float4*)g_buffers.ptr[u[5].z];
    uint look = looks_of[h.inst];
    float3 albedo = looks[look * 2].rgb;
    float3 emission = looks[look * 2 + 1].rgb;
    float3 e = direct(p, u, b, x, n) + gi_irradiance(v, x, n, -ray.d);
    gi_rays(v)[idx] = float4(albedo / 3.14159265 * e + emission, h.t);
}

// Whether a light appeared within reach of `probe` this update (event rows with w = 0).
bool light_event(GiVolume v, uint4* u, uint probe) {
    float4* events = (float4*)g_buffers.ptr[u[11].y];
    float3 at = gi_probe_position(v, probe);
    for (uint i = 0; i < u[11].z; i++) {
        float3 d = events[i].xyz - at;
        if (events[i].w == 0.0 && dot(d, d) <= 4.0 * v.spacing * v.spacing) return true;
    }
    return false;
}

// Whether a light that reaches `probe` (event rows with its range in w) lately switched on or off.
bool light_changed(GiVolume v, uint4* u, uint probe) {
    float4* events = (float4*)g_buffers.ptr[u[11].y];
    float3 at = gi_probe_position(v, probe);
    for (uint i = 0; i < u[11].z; i++) {
        float3 d = events[i].xyz - at;
        if (dot(d, d) < events[i].w * events[i].w) return true;
    }
    return false;
}

// How much of its light a probe with held rays keeps each update.
static const float GI_HELD_HYSTERESIS = 0.3;

// Whether `probe` keeps the same ray directions this update: one that takes turns, for its first
// updates after a light near it switched. Its few rays then see the same surfaces each time, so its
// light fades to the new level instead of jumping about as chance hits come and go.
bool gi_held(GiVolume v, uint4* u, uint probe) {
    return u[25].z > 1 && u[7].w == 0 && light_changed(v, u, probe);
}

// Whether it's `probe`'s turn: one in `turns` (row 25) updates each frame, spread over all three
// axes. At 4 the canyon's update fell from about 16 to 4.9 ms, but the thin-wall test's leak rose
// from 1.9% to 2.25% at steady state (bound 2%), cause not yet found (M4 4.8c; 4.8d), so only low
// quality takes turns (M19).
bool gi_turn(GiVolume v, uint4* u, uint probe) {
    uint at = probe + probe / v.counts.x + probe / (v.counts.x * v.counts.y);
    return at % u[25].z == u[4].w % u[25].z;
}

// The probe that dispatched slot `k` updates: `k` itself, or the `k`th place among those whose turn
// it is (`gi_turn`) when only they are dispatched (row 25's w; `turn_slots` counts the places). A
// place past its row's end gives an index past every probe.
uint gi_dispatched(GiVolume v, uint4* u, uint k) {
    if (u[25].w == 0) return k;
    uint turns = u[25].z;
    uint per_row = (v.counts.x + turns - 1) / turns;
    uint row = k / per_row;
    if (row >= v.counts.y * v.counts.z) return 0xffffffff;
    uint before = (row * (v.counts.x + 1) + row / v.counts.y) % turns;
    uint x = (u[4].w % turns + turns - before) % turns + (k % per_row) * turns;
    return x < v.counts.x ? row * v.counts.x + x : 0xffffffff;
}

// Probe `i` of the 64 that block `block` of the trace holds: a 4 x 4 x 4 brick of the lattice, or
// the places in order when only this turn's probes are dispatched (`trace_places` counts them).
// Past the lattice, an index past every probe.
uint gi_traced(GiVolume v, uint4* u, uint block, uint i) {
    if (u[25].w != 0) return gi_dispatched(v, u, block * 64 + i);
    uint3 bricks = (v.counts + 3) / 4;
    uint3 brick = uint3(block % bricks.x, block / bricks.x % bricks.y, block / (bricks.x * bricks.y));
    uint3 cell = brick * 4 + uint3(i % 4, i / 4 % 4, i / 16);
    return all(cell < v.counts) ? gi_probe_index(v, cell) : 0xffffffff;
}

// Whether probe `index`'s grid point lies within moved bounds grown by a spacing (row 25's mask,
// `gi/moved.rs`).
bool gi_near_moved(uint4* u, uint index) {
    if (u[25].y == 0) return false;
    uint* mask = (uint*)g_buffers.ptr[u[25].x];
    return ((mask[index / 32] >> (index % 32)) & 1) != 0;
}

// All probes update while a lattice settles, and any near a light that just appeared; the rest take
// turns. Probes buried in geometry or seeing nothing stay inactive until the lattice settles again
// or something moves near them (only then does relocation run), so they aren't traced or blended.
bool skipped(GiVolume v, uint4* u, uint probe) {
    if (u[7].w != 0 || u[11].w != 0 || gi_probe_fresh(v, probe)) return false;
    // Probes near moved geometry trace active or not, so relocation reads fresh rays.
    if (!gi_probe_active(v, probe) && !gi_near_moved(u, probe)) return true;
    return !gi_turn(v, u, probe) && !light_event(v, u, probe);
}

float luminance(float3 c) { return dot(c, float3(0.2126, 0.7152, 0.0722)); }

// Each irradiance texel's (old, fresh) luminance, for the probe's mean.
groupshared float2 g_luma[64];

// The border texels that repeat interior texel `t` of an `n`-wide interior (octahedral wrap): beside
// its left or right edge, above or below it, and the corner opposite, where it `has` them.
struct Repeats { bool3 has; uint2 side; uint2 end; uint2 corner; };
Repeats repeats(uint2 t, uint n) {
    uint last = n + 1;
    bool side = t.x == 1 || t.x == n;
    bool end = t.y == 1 || t.y == n;
    Repeats b;
    b.has = bool3(side, end, side && end);
    b.side = uint2(t.x == 1 ? 0 : last, last - t.y);
    b.end = uint2(last - t.x, t.y == 1 ? 0 : last);
    b.corner = uint2(t.x == 1 ? last : 0, t.y == 1 ? last : 0);
    return b;
}

// The rays within cos⁻¹ 0.9 of each distance texel's direction and their weights, the same for every
// probe this frame: every texel's count, then every texel's first (ray, weight), and so on, so that
// texels side by side read memory side by side; first for turning rays, then for held ones (M7 7.0d).
static const uint NEAR_TEXELS = GI_DIST * GI_DIST;
uint near_row(uint rays) { return rays / 8 + 8; }
uint2* near_rays(uint4* u, uint rays, bool held, uint texel) {
    return (uint2*)g_buffers.ptr[u[27].x] + (held ? NEAR_TEXELS * near_row(rays) : 0) + texel;
}

// The most rays a probe has here: the group's memory for more leaves room for fewer groups at once.
#ifdef GI_MANY_RAYS
static const uint GI_MAX_RAYS = 512;
#else
static const uint GI_MAX_RAYS = 256;
#endif
// The probe's rays, loaded once per group (M4 4.8c: every texel reads every ray): the direction and
// whether the ray counts (1, or 0 for a backface), and the radiance (black for a backface).
groupshared float4 g_ray[GI_MAX_RAYS];
groupshared float3 g_light[GI_MAX_RAYS];

// One group per probe, one thread per interior irradiance texel.
[shader("compute")]
[numthreads(8, 8, 1)]
void gi_blend_irradiance(uint3 group : SV_GroupID, uint3 tid : SV_GroupThreadID, uniform Push push) {
    GiVolume v = gi_volume(push.params);
    float4* p = (float4*)g_buffers.ptr[push.params];
    uint4* u = (uint4*)g_buffers.ptr[push.params];
    uint probe = gi_dispatched(v, u, dispatch_group(group));
    if (probe >= gi_probe_count(v)) return;
    if (skipped(v, u, probe)) return;
    bool held = gi_held(v, u, probe);
    for (uint r = tid.y * GI_IRR + tid.x; r < v.rays; r += GI_IRR * GI_IRR) {
        float4 ray = gi_rays(v)[probe * v.rays + r];
        g_ray[r] = float4(ray_dir(p, r, v.rays, held), ray.w < 0.0 ? 0.0 : 1.0);
        g_light[r] = ray.rgb;
    }
    GroupMemoryBarrierWithGroupSync();
    float3 td = gi_octa_decode((float2(tid.xy) + 0.5) / float(GI_IRR) * 2.0 - 1.0);
    float3 sum = float3(0.0);
    float wsum = 0.0;
    for (uint r = 0; r < v.rays; r++) {
        float4 ray = g_ray[r];
        float w = max(dot(td, ray.xyz), 0.0);
        sum += g_light[r] * w;
        wsum += ray.w * w;
    }
    // The cosine-weighted mean radiance is irradiance / π.
    float3 fresh = wsum > 0.0 ? sum / wsum * 3.14159265 : float3(0.0);
    uint at = probe * GI_IRR_TILE * GI_IRR_TILE + (tid.y + 1) * GI_IRR_TILE + tid.x + 1;
    float3 old = gi_irr(v)[at].rgb;
    // Judge change on the probe's mean luminance: one texel's estimate is noisy (a small bright
    // emitter is hit by few rays), and noise taken for change would keep hysteresis low.
    g_luma[tid.y * GI_IRR + tid.x] = float2(luminance(old), luminance(fresh));
    GroupMemoryBarrierWithGroupSync();
    float2 mean = float2(0.0);
    for (uint k = 0; k < GI_IRR * GI_IRR; k++) { mean += g_luma[k]; }
    mean /= float(GI_IRR * GI_IRR);
    float h = gi_hysteresis(mean.x, mean.y, v.base_hysteresis, light_event(v, u, probe));
    // Probes taking turns have few rays: beside a lamp their chance hits look like change every
    // update, and light would jump. Once settled they average evenly, and fade when a light changes.
    if (u[25].z > 1 && u[7].w == 0) h = gi_held(v, u, probe) ? GI_HELD_HYSTERESIS : v.base_hysteresis;
    if (u[11].w != 0 || gi_probe_fresh(v, probe)) h = 0.0;
    float3 light = lerp(fresh, old, h);
    gi_irr(v)[at] = float4(light, 1.0);
    gi_store_irr(v, probe, tid.xy + 1, light);
    Repeats b = repeats(tid.xy + 1, GI_IRR);
    if (b.has.x) gi_store_irr(v, probe, b.side, light);
    if (b.has.y) gi_store_irr(v, probe, b.end, light);
    if (b.has.z) gi_store_irr(v, probe, b.corner, light);
}

[shader("compute")]
[numthreads(64, 1, 1)]
void gi_near(uint3 dtid : SV_DispatchThreadID, uniform Push push) {
    const uint texels = GI_DIST * GI_DIST;
    float4* p = (float4*)g_buffers.ptr[push.params];
    uint rays = asuint(p[1]).w;
    if (dtid.x >= 2 * texels) return;
    uint texel = dtid.x % texels;
    bool held = dtid.x >= texels;
    float3 td = gi_octa_decode((float2(texel % GI_DIST, texel / GI_DIST) + 0.5) / float(GI_DIST) * 2.0 - 1.0);
    uint2* near = near_rays((uint4*)p, rays, held, texel);
    uint count = 0;
    for (uint r = 0; r < rays; r++) {
        float c = dot(td, ray_dir(p, r, rays, held));
        // cos⁵⁰ is under 0.5% below 0.9.
        if (c < 0.9 || count + 1 >= near_row(rays)) continue;
        count++;
        near[count * NEAR_TEXELS] = uint2(r, asuint(pow(c, 50.0)));
    }
    near[0] = uint2(count, 0);
}

groupshared float g_reach[512];

// One group per probe, one thread per interior distance texel.
[shader("compute")]
[numthreads(16, 16, 1)]
void gi_blend_distance(uint3 group : SV_GroupID, uint3 tid : SV_GroupThreadID, uniform Push push) {
    GiVolume v = gi_volume(push.params);
    uint4* u = (uint4*)g_buffers.ptr[push.params];
    uint probe = gi_dispatched(v, u, dispatch_group(group));
    if (probe >= gi_probe_count(v)) return;
    if (skipped(v, u, probe)) return;
    uint texel = tid.y * GI_DIST + tid.x;
    for (uint r = texel; r < v.rays; r += GI_DIST * GI_DIST) {
        g_reach[r] = min(abs(gi_rays(v)[probe * v.rays + r].w), v.max_distance);
    }
    GroupMemoryBarrierWithGroupSync();
    uint2* near = near_rays(u, v.rays, gi_held(v, u, probe), texel);
    float2 sum = float2(0.0);
    float wsum = 0.0;
    uint count = near[0].x;
    for (uint k = 1; k <= count; k++) {
        uint2 ray = near[k * NEAR_TEXELS];
        float w = asfloat(ray.y);
        float d = g_reach[ray.x];
        sum += float2(d, d * d) * w;
        wsum += w;
    }
    uint at = probe * GI_DIST_TILE * GI_DIST_TILE + (tid.y + 1) * GI_DIST_TILE + tid.x + 1;
    float2 old = gi_dist(v)[at];
    float2 fresh = wsum > 0.0 ? sum / wsum : old;
    // Distance moments blend steadily: each narrow texel sees few rays a frame, and that noise
    // taken for change would keep visibility noisy (light leaks).
    float h = u[11].w != 0 || gi_probe_fresh(v, probe) ? 0.0 : (light_event(v, u, probe) ? min(v.base_hysteresis, 0.5) : v.base_hysteresis);
    float2 moments = lerp(fresh, old, h);
    gi_dist(v)[at] = moments;
    gi_store_dist(v, probe, tid.xy + 1, moments);
    Repeats b = repeats(tid.xy + 1, GI_DIST);
    if (b.has.x) gi_store_dist(v, probe, b.side, moments);
    if (b.has.y) gi_store_dist(v, probe, b.end, moments);
    if (b.has.z) gi_store_dist(v, probe, b.corner, moments);
}

// One thread per probe: move it out of geometry and decide whether it's active (`relocate`; fresh
// probes; probes near moved geometry, M9 9.0b5).
[shader("compute")]
[numthreads(64, 1, 1)]
void gi_relocate(uint3 dtid : SV_DispatchThreadID, uniform Push push) {
    GiVolume v = gi_volume(push.params);
    uint4* u = (uint4*)g_buffers.ptr[push.params];
    uint idx = gi_dispatched(v, u, dispatch_index(dtid, 64));
    if (idx >= gi_probe_count(v)) return;
    bool moved = gi_near_moved(u, idx) && gi_turn(v, u, idx);
    if (u[7].w == 0 && !gi_probe_fresh(v, idx) && !moved) return;
    float4* p = (float4*)g_buffers.ptr[push.params];
    uint backs = 0, hits = 0;
    bool held = gi_held(v, (uint4*)p, idx);
    float near_back = GI_MISS, near_front = GI_MISS;
    float3 back_dir = float3(0.0), front_dir = float3(0.0);
    for (uint r = 0; r < v.rays; r++) {
        float w = gi_rays(v)[idx * v.rays + r].w;
        if (w >= GI_MISS * 0.5) continue;
        hits++;
        float3 d = ray_dir(p, r, v.rays, held);
        if (w < 0.0) {
            backs++;
            float t = -w / GI_BACKFACE;
            if (t < near_back) { near_back = t; back_dir = d; }
        } else if (w < near_front) {
            near_front = w;
            front_dir = d;
        }
    }
    float3 offset = gi_probes(v)[idx].xyz;
    if (backs * 4 > v.rays) {
        offset += back_dir * (near_back + 0.05 * v.spacing);
    } else if (near_front < 0.2 * v.spacing) {
        offset -= front_dir * (0.2 * v.spacing - near_front);
    }
    float most = 0.45 * v.spacing;
    float len = length(offset);
    if (len > most) offset *= most / len;
    bool active = hits > 0 && backs < v.rays;
    gi_probes(v)[idx] = float4(offset, active ? 1.0 : 0.0);
}

// One thread per probe, after the lattice scrolled (M4 4.8d): a probe whose world cell wasn't in
// the lattice before (row 23: the old origin cell) starts over: its tiles are cleared and it's
// marked fresh.
[shader("compute")]
[numthreads(64, 1, 1)]
void gi_scroll(uint3 dtid : SV_DispatchThreadID, uniform Push push) {
    uint idx = dispatch_index(dtid, 64);
    GiVolume v = gi_volume(push.params);
    if (idx >= gi_probe_count(v)) return;
    uint4* u = (uint4*)g_buffers.ptr[push.params];
    int3 old = int3(asint(u[23].x), asint(u[23].y), asint(u[23].z));
    int3 w = gi_world_cell(v, idx);
    int3 rel = w - old;
    if (all(rel >= 0) && all(rel < int3(v.counts))) return;
    gi_probes(v)[idx] = float4(0.0, 0.0, 0.0, 2.0);
    uint irr = idx * GI_IRR_TILE * GI_IRR_TILE;
    for (uint k = 0; k < GI_IRR_TILE * GI_IRR_TILE; k++) { gi_irr(v)[irr + k] = float4(0.0); }
    uint dist = idx * GI_DIST_TILE * GI_DIST_TILE;
    for (uint k = 0; k < GI_DIST_TILE * GI_DIST_TILE; k++) { gi_dist(v)[dist + k] = float2(0.0); }
}
