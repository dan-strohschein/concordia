// Whether light reaches a surface GI lights (`card_light.slang`, `card_loose.slang`).
import bindless;
import clipmap;
#ifdef TRACE_RAY_QUERY
import raytracing;
#endif

// Whether nothing lies along `dir` from `origin` within `dist`: a ray query on the top level `tlas`
// where built with them (`0xffffffff`: none), else the distance field and the far field.
public bool gi_clear(uint tlas, uint clip, uint levels, FarField far, float3 origin, float3 dir, float dist) {
#ifdef TRACE_RAY_QUERY
    if (tlas != 0xffffffffu) {
        RayDesc r;
        r.Origin = origin;
        r.Direction = dir;
        r.TMin = 0.0;
        r.TMax = dist;
        RayQuery<RAY_FLAG_FORCE_OPAQUE | RAY_FLAG_ACCEPT_FIRST_HIT_AND_END_SEARCH> q;
        q.TraceRayInline(g_accels.accel[tlas], RAY_FLAG_NONE, 0xff, r);
        while (q.Proceed()) {}
        return q.CommittedStatus() != COMMITTED_TRIANGLE_HIT;
    }
#endif
    return clip_visible_far(clip, levels, far, origin, dir, dist);
}
