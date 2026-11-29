// Test kernel (M9 9.2b, `src/gi/photon/clipmap_tests.rs`): each ray's first hit on one clipmap
// level (`clip_trace`), -1 for a miss. Rays are two float4 rows: (origin, t_min), (dir, t_max);
// the level's bounds are its resolution round the origin cell the camera set (read back by the
// caller): here the whole level, so bounds are wide.
import bindless;
import clipmap;

struct ProbePush { uint params; uint level; uint rays; uint out; uint count; };

[shader("compute")]
[numthreads(64, 1, 1)]
void clip_probe(uint3 id : SV_DispatchThreadID, uniform ProbePush push) {
    if (id.x >= push.count) return;
    float4* r = ((float4*)g_buffers.ptr[push.rays]) + id.x * 2;
    ClipLevel l = clip_level(push.params, push.level);
    float half_extent = 0.5 * float(l.res) * l.voxel;
    float3 lo = float3(-half_extent);
    float3 hi = float3(half_extent);
    float t = clip_trace(l, lo, hi, r[0].xyz, normalize(r[1].xyz), r[0].w, r[1].w);
    ((float*)g_buffers.ptr[push.out])[id.x] = t;
}
