// The GPU cloth solver (M8 8.8b, ADR-0182, ADR-0183): `Cloth::step` (src/solver.rs), operation
// for operation. One substep is `predict`, then each colour of stretch, bending and tethers (one
// dispatch per colour: no two threads of a dispatch move the same vertex), then `finish` (max
// distance and the velocity update). No atomics; every thread writes only its own vertices.
import bindless;

static const uint SKINNED = 0;
static const uint BOUNDED = 1;
static const float EPSILON = 1.1920929e-7;

float4* rows(uint buffer) { return (float4*)g_buffers.ptr[buffer]; }

float len3(float3 v) { return sqrt(v.x * v.x + v.y * v.y + v.z * v.z); }

struct PredictPush {
    uint x; uint v; uint w; uint from; uint to; uint target; uint predicted; uint count;
    float f; float h; float keep; float max_speed; float gx; float gy; float gz;
};

// The skin interpolated to this substep; free vertices fall under gravity and damping (speed
// clamped), skinned ones go to the skin.
[shader("compute")]
[numthreads(64, 1, 1)]
void predict(uint3 id : SV_DispatchThreadID, uniform PredictPush push) {
    uint i = id.x;
    if (i >= push.count) return;
    float3 t = rows(push.from)[i].xyz * (1.0 - push.f) + rows(push.to)[i].xyz * push.f;
    rows(push.target)[i] = float4(t, 0.0);
    if (((float*)g_buffers.ptr[push.w])[i] == 0.0) {
        rows(push.predicted)[i] = float4(t, 0.0);
        return;
    }
    float3 velocity = (rows(push.v)[i].xyz + float3(push.gx, push.gy, push.gz) * push.h) * push.keep;
    float len2 = velocity.x * velocity.x + velocity.y * velocity.y + velocity.z * velocity.z;
    if (len2 > push.max_speed * push.max_speed) velocity = push.max_speed * (velocity / sqrt(len2));
    rows(push.v)[i] = float4(velocity, 0.0);
    rows(push.predicted)[i] = float4(rows(push.x)[i].xyz + velocity * push.h, 0.0);
}

struct LinkPush { uint links; uint p; uint w; uint first; uint count; float compliance; };

// One colour of distance constraints (stretch or bending): links are `[a, b, rest, 0]`.
[shader("compute")]
[numthreads(64, 1, 1)]
void project_links(uint3 id : SV_DispatchThreadID, uniform LinkPush push) {
    if (id.x >= push.count) return;
    uint4 link = ((uint4*)g_buffers.ptr[push.links])[push.first + id.x];
    float* w = (float*)g_buffers.ptr[push.w];
    float4* p = rows(push.p);
    float wa = w[link.x];
    float wb = w[link.y];
    float total = wa + wb + push.compliance;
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
void project_tethers(uint3 id : SV_DispatchThreadID, uniform TetherPush push) {
    if (id.x >= push.count) return;
    uint4 tether = ((uint4*)g_buffers.ptr[push.tethers])[push.first + id.x];
    float4* p = rows(push.p);
    float3 anchor = rows(push.target)[tether.y].xyz;
    float3 away = p[tether.x].xyz - anchor;
    float gap = len3(away);
    float length = asfloat(tether.z);
    if (gap > length && ((float*)g_buffers.ptr[push.w])[tether.x] > 0.0) {
        p[tether.x] = float4(anchor + away * (length / gap), 0.0);
    }
}

struct FinishPush { uint predicted; uint x; uint v; uint target; uint limits; uint count; float h; };

// Max distance (`limits` are `[distance, kind, 0, 0]`), then velocities from the move.
[shader("compute")]
[numthreads(64, 1, 1)]
void finish(uint3 id : SV_DispatchThreadID, uniform FinishPush push) {
    uint i = id.x;
    if (i >= push.count) return;
    uint4 limit = ((uint4*)g_buffers.ptr[push.limits])[i];
    float3 p = rows(push.predicted)[i].xyz;
    float3 s = rows(push.target)[i].xyz;
    float3 away = p - s;
    float gap = len3(away);
    float max_distance = asfloat(limit.x);
    if (limit.y == SKINNED) {
        p = s;
    } else if (limit.y == BOUNDED && gap > max_distance) {
        p = s + away * (max_distance / gap);
    }
    float3 x = rows(push.x)[i].xyz;
    rows(push.predicted)[i] = float4(p, 0.0);
    rows(push.v)[i] = float4((p - x) / push.h, 0.0);
    rows(push.x)[i] = float4(p, 0.0);
}
