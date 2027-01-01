// Test kernel (M7 7.0d, `src/gi/photon/far_field_tests.rs`): each ray (rows: origin and t_min,
// direction and t_max) through the far field by its hierarchy and by testing every instance, as
// two rows: (hit, every instance's hit, instances traced, _) and the normals' (agreement, _, _, _)
// at the hit.
import bindless;
import clipmap;

struct FarPush { uint far; uint far_count; uint fields; uint tables; uint atlas; uint rays; uint out; uint count; float voxel; };

// `far_trace` over every instance in turn.
float trace_all(FarField f, float3 o, float3 d, float t0, float t1, float eps) {
    float best = -1.0;
    for (uint i = 0; i < f.count; i++) {
        float t = far_instance_trace(f, i, o, d, t0, best < 0.0 ? t1 : best, eps);
        if (t >= 0.0) { best = t; }
    }
    return best;
}

// The instance nearest `p` of them all.
uint nearest_of_all(FarField f, float3 p) {
    uint at = 0;
    float nearest = 1e30;
    for (uint i = 0; i < f.count; i++) {
        float d = far_distance(f, i, p);
        if (d < nearest) { nearest = d; at = i; }
    }
    return at;
}

[shader("compute")]
[numthreads(64, 1, 1)]
void far_probe(uint3 id : SV_DispatchThreadID, uniform FarPush push) {
    if (id.x >= push.count) return;
    FarField f = far_field(push.far, push.far_count, push.fields, push.tables, push.atlas);
    float4* r = ((float4*)g_buffers.ptr[push.rays]) + id.x * 2;
    float4* out = ((float4*)g_buffers.ptr[push.out]) + id.x * 2;
    float3 o = r[0].xyz;
    float3 d = normalize(r[1].xyz);
    uint traced;
    float t = far_trace_counted(f, o, d, r[0].w, r[1].w, push.voxel, traced);
    float all = trace_all(f, o, d, r[0].w, r[1].w, 0.5 * push.voxel);
    out[0] = float4(t, all, float(traced), 0.0);
    float agree = 1.0;
    if (t >= 0.0) {
        float3 p = o + d * t;
        agree = dot(far_normal(f, p, push.voxel), far_instance_normal(f, nearest_of_all(f, p), p, push.voxel));
    }
    out[1] = float4(agree, 0.0, 0.0, 0.0);
}
