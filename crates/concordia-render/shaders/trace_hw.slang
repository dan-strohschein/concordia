// The hardware tracer (M9 9.5b; `src/gi/photon/tracer.rs`): each pending ray queried against
// GI's proxy scene's top level (exact on the proxies). Built with TRACE_RAY_QUERY on devices with
// ray queries; without it the kernel leaves rays pending (so every build compiles).
import bindless;
import trace;
#ifdef TRACE_RAY_QUERY
import raytracing;
#endif

[shader("compute")]
[numthreads(64, 1, 1)]
void trace_hw(uint3 id : SV_DispatchThreadID, uniform TracePush push) {
    if (id.x >= push.count) return;
    float4* hits = trace_hits(push);
    if (hits[id.x].w != TRACE_PENDING) return;
#ifdef TRACE_RAY_QUERY
    float4* r = trace_ray(push, id.x);
    RayDesc ray;
    ray.Origin = r[0].xyz;
    ray.Direction = normalize(r[1].xyz);
    ray.TMin = r[0].w;
    ray.TMax = r[1].w;
    RayQuery<RAY_FLAG_FORCE_OPAQUE> q;
    q.TraceRayInline(g_accels.accel[push.tlas], RAY_FLAG_NONE, 0xff, ray);
    while (q.Proceed()) {}
    if (q.CommittedStatus() != COMMITTED_TRIANGLE_HIT) {
        hits[id.x] = trace_miss(push, ray.Direction);
        return;
    }
    float t = q.CommittedRayT();
    hits[id.x] = trace_hit(push, ray.Origin + ray.Direction * t, t);
#endif
}
