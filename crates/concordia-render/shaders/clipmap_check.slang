// Test kernel (M9 9.2b, `src/gi/photon/clipmap_tests.rs`): each ray's first hit on one clipmap
// level (`clip_trace`), -1 for a miss. Rays are two float4 rows: (origin, t_min), (dir, t_max).
import bindless;
import clipmap;

struct ProbePush { uint params; uint level; uint rays; uint out; uint count; };

[shader("compute")]
[numthreads(64, 1, 1)]
void clip_probe(uint3 id : SV_DispatchThreadID, uniform ProbePush push) {
    if (id.x >= push.count) return;
    float4* r = ((float4*)g_buffers.ptr[push.rays]) + id.x * 2;
    ClipLevel l = clip_level(push.params, push.level);
    float t = clip_trace(l, r[0].xyz, normalize(r[1].xyz), r[0].w, r[1].w);
    ((float*)g_buffers.ptr[push.out])[id.x] = t;
}
