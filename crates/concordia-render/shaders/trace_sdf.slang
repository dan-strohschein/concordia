// The distance-field tracer (M9 9.5a; `src/gi/photon/tracer.rs`): each pending ray sphere-traced
// through the global distance field's levels, finest first, and past the coarsest through the far
// field's instances (M9 9.8b2).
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
    float dist = r[1].w - r[0].w;
    float t = clip_trace_all(push.clip, push.levels, o, d, dist);
    if (t < 0.0 && push.far_count != 0 && push.levels != 0) {
        float voxel = clip_level(push.clip, push.levels - 1).voxel;
        t = far_trace(trace_far(push), o, d, clip_exit(push.clip, push.levels, o, d), dist, voxel);
    }
    hits[id.x] = t < 0.0 ? trace_miss(push, d) : trace_hit(push, o + d * t, r[0].w + t);
}
