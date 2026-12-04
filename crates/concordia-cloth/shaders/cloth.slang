// The GPU cloth solver (M8 8.8b, ADR-0182, ADR-0183): `Cloth::step` (src/solver.rs), operation
// for operation. One substep is `predict`, then each colour of stretch, bending and tethers (one
// dispatch per colour: no two threads of a dispatch move the same vertex), then `finish` (the
// backstop (8.16), max distance, colliders with friction (8.9) and the velocity update). No
// atomics; every thread writes only its own vertices.
import bindless;
import dispatch;

static const uint SKINNED = 0;
static const uint BOUNDED = 1;
static const float EPSILON = 1.1920929e-7;
// Below this a length counts as zero (src/collide.rs's TINY).
static const float TINY = 1e-7;
static const uint CONVEX = 1;

float4* rows(uint buffer) { return (float4*)g_buffers.ptr[buffer]; }

float len3(float3 v) { return sqrt(v.x * v.x + v.y * v.y + v.z * v.z); }

float dot3(float3 a, float3 b) { return a.x * b.x + a.y * b.y + a.z * b.z; }

struct PredictPush {
    uint x; uint v; uint w; uint from; uint to; uint target; uint predicted; uint count; uint accel;
    uint keep;
    float f; float h; float max_speed; float gx; float gy; float gz;
    float wx; float wy; float wz; float blend;
};

// The skin interpolated to this substep; free vertices fall under gravity and the forces
// (`accel`), take up the wind, are damped at their own rate (`keep`, speed clamped); skinned ones
// go to the skin.
[shader("compute")]
[numthreads(64, 1, 1)]
void predict(uint3 dtid : SV_DispatchThreadID, uniform PredictPush push) {
    uint idx = dispatch_index(dtid, 64);
    uint i = idx;
    if (i >= push.count) return;
    float3 t = rows(push.from)[i].xyz * (1.0 - push.f) + rows(push.to)[i].xyz * push.f;
    rows(push.target)[i] = float4(t, 0.0);
    if (((float*)g_buffers.ptr[push.w])[i] == 0.0) {
        rows(push.predicted)[i] = float4(t, 0.0);
        return;
    }
    float3 gravity = float3(push.gx, push.gy, push.gz) + rows(push.accel)[i].xyz;
    float3 velocity = rows(push.v)[i].xyz + gravity * push.h;
    if (push.blend > 0.0) velocity = velocity + (float3(push.wx, push.wy, push.wz) - velocity) * push.blend;
    velocity = velocity * ((float*)g_buffers.ptr[push.keep])[i];
    float len2 = velocity.x * velocity.x + velocity.y * velocity.y + velocity.z * velocity.z;
    if (len2 > push.max_speed * push.max_speed) velocity = push.max_speed * (velocity / sqrt(len2));
    rows(push.v)[i] = float4(velocity, 0.0);
    rows(push.predicted)[i] = float4(rows(push.x)[i].xyz + velocity * push.h, 0.0);
}

struct LinkPush { uint links; uint p; uint w; uint first; uint count; float compliance; float loose; };

// One colour of distance constraints (stretch or bending): links are `[a, b, rest, looseness]`,
// skipped below 0 (stiffness 0); a link's compliance is the solver's plus `loose` × looseness.
[shader("compute")]
[numthreads(64, 1, 1)]
void project_links(uint3 dtid : SV_DispatchThreadID, uniform LinkPush push) {
    uint idx = dispatch_index(dtid, 64);
    if (idx >= push.count) return;
    uint4 link = ((uint4*)g_buffers.ptr[push.links])[push.first + idx];
    float* w = (float*)g_buffers.ptr[push.w];
    float4* p = rows(push.p);
    float wa = w[link.x];
    float wb = w[link.y];
    float looseness = asfloat(link.w);
    if (looseness < 0.0) return;
    float total = wa + wb + (push.compliance + push.loose * looseness);
    float3 d = p[link.x].xyz - p[link.y].xyz;
    float len = len3(d);
    if (total <= 0.0 || len <= EPSILON) return;
    float3 n = d / len;
    float lambda = -(len - asfloat(link.z)) / total;
    p[link.x] = float4(p[link.x].xyz + n * (lambda * wa), 0.0);
    p[link.y] = float4(p[link.y].xyz - n * (lambda * wb), 0.0);
}

struct TetherPush { uint tethers; uint p; uint w; uint target; uint first; uint count; };

// One colour of tethers (`[vertex, anchor, length, 0]`): one-sided, to the anchor's skin.
[shader("compute")]
[numthreads(64, 1, 1)]
void project_tethers(uint3 dtid : SV_DispatchThreadID, uniform TetherPush push) {
    uint idx = dispatch_index(dtid, 64);
    if (idx >= push.count) return;
    uint4 tether = ((uint4*)g_buffers.ptr[push.tethers])[push.first + idx];
    float4* p = rows(push.p);
    float3 anchor = rows(push.target)[tether.y].xyz;
    float3 away = p[tether.x].xyz - anchor;
    float gap = len3(away);
    float length = asfloat(tether.z);
    if (gap > length && ((float*)g_buffers.ptr[push.w])[tether.x] > 0.0) {
        p[tether.x] = float4(anchor + away * (length / gap), 0.0);
    }
}

struct FinishPush {
    uint predicted; uint x; uint v; uint target; uint limits; uint count;
    uint colliders; uint collider_count; uint planes; uint normals;
    float h; float thickness; float friction;
};

// A sphere's signed distance from `p` and its outward normal (`fallback` at the centre).
float sphere_contact(float3 p, float3 centre, float r, float3 fallback, out float3 n) {
    float3 away = p - centre;
    float d = len3(away);
    n = d > TINY ? away / d : fallback;
    return d - r;
}

// Collider `i`'s signed distance from `p` and its outward normal (src/collide.rs, operation for
// operation). Five rows each: [a, ra], [b, rb], [axis, length], [across, k],
// [c, kind, first plane, planes]; planes are [normal, offset].
float contact(uint colliders, uint planes, uint i, float3 p, out float3 n) {
    float4* r = rows(colliders);
    float4 a = r[5 * i];
    float4 b = r[5 * i + 1];
    float4 axis = r[5 * i + 2];
    float4 across = r[5 * i + 3];
    float4 last = r[5 * i + 4];
    if (asuint(last.y) == CONVEX) {
        float4* plane = rows(planes);
        uint first = asuint(last.z);
        float4 q = plane[first];
        float best = dot3(q.xyz, p) - q.w;
        n = q.xyz;
        for (uint k = 1; k < asuint(last.w); k++) {
            q = plane[first + k];
            float d = dot3(q.xyz, p) - q.w;
            if (d > best) { best = d; n = q.xyz; }
        }
        return best;
    }
    if (axis.w == 0.0) return sphere_contact(p, a.xyz, a.w, across.xyz, n);
    float3 rel = p - a.xyz;
    float x = dot3(rel, axis.xyz);
    float3 radial = rel - axis.xyz * x;
    float y = len3(radial);
    float3 out_dir = y > TINY ? radial / y : across.xyz;
    float k = across.w;
    float c = last.x;
    float s = x * c - y * k;
    if (s < 0.0) return sphere_contact(p, a.xyz, a.w, out_dir, n);
    if (s > axis.w * c) return sphere_contact(p, b.xyz, b.w, out_dir, n);
    n = axis.xyz * k + out_dir * c;
    return x * k + y * c - a.w;
}

// Pushes `p` (at `from` when the substep began) out to the thickness from each collider in
// turn, taking friction off its sliding (src/collide.rs's `collide`).
float3 collide(FinishPush push, float3 p, float3 from) {
    for (uint i = 0; i < push.collider_count; i++) {
        float3 n;
        float d = contact(push.colliders, push.planes, i, p, n);
        if (d >= push.thickness) continue;
        float depth = push.thickness - d;
        p = p + n * depth;
        float3 moved = p - from;
        float3 slide = moved - n * dot3(moved, n);
        float length = len3(slide);
        if (length > TINY) p = p - slide * min(push.friction * depth / length, 1.0);
    }
    return p;
}

// `p` pushed out of the sphere of `radius` centred `behind` + `radius` behind the skin `s` along
// `normal` (src/solver.rs's `backstop`).
float3 backstop(float3 p, float3 s, float3 normal, float behind, float radius) {
    float3 centre = s - normal * (behind + radius);
    float3 away = p - centre;
    float d = len3(away);
    if (d >= radius) return p;
    float3 out_dir = d > TINY ? away / d : normal;
    return centre + out_dir * radius;
}

// The backstop and max distance (`limits` are `[distance, kind, behind, radius]`), then the
// colliders (not for skinned vertices), then velocities from the move.
[shader("compute")]
[numthreads(64, 1, 1)]
void finish(uint3 dtid : SV_DispatchThreadID, uniform FinishPush push) {
    uint idx = dispatch_index(dtid, 64);
    uint i = idx;
    if (i >= push.count) return;
    uint4 limit = ((uint4*)g_buffers.ptr[push.limits])[i];
    float3 p = rows(push.predicted)[i].xyz;
    float3 s = rows(push.target)[i].xyz;
    float radius = asfloat(limit.w);
    if (limit.y != SKINNED && radius > 0.0) {
        p = backstop(p, s, rows(push.normals)[i].xyz, asfloat(limit.z), radius);
    }
    float3 away = p - s;
    float gap = len3(away);
    float max_distance = asfloat(limit.x);
    if (limit.y == SKINNED) {
        p = s;
    } else if (limit.y == BOUNDED && gap > max_distance) {
        p = s + away * (max_distance / gap);
    }
    float3 x = rows(push.x)[i].xyz;
    if (limit.y != SKINNED) p = collide(push, p, x);
    rows(push.predicted)[i] = float4(p, 0.0);
    rows(push.v)[i] = float4((p - x) / push.h, 0.0);
    rows(push.x)[i] = float4(p, 0.0);
}
