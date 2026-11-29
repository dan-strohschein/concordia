// The distance-field tracer (M9 9.5a; `src/gi/photon/tracer.rs`): each pending ray sphere-traced
// through the global distance field's levels, finest first (the coarser ones are the far field).
import bindless;
import clipmap;
import trace;

[shader("compute")]
[numthreads(64, 1, 1)]
void trace_sdf(uint3 id : SV_DispatchThreadID, uniform TracePush push) {
    if (id.x >= push.count) return;
    float4* hits = trace_hits(push);
    if (hits[id.x].w != TRACE_PENDING) return;
    float4* r = trace_ray(push, id.x);
    float3 d = normalize(r[1].xyz);
    float3 o = r[0].xyz + d * r[0].w;
    float t = clip_trace_all(push.clip, push.levels, o, d, r[1].w - r[0].w);
    hits[id.x] = t < 0.0 ? trace_miss(push, d) : trace_hit(push, o + d * t, r[0].w + t);
}
