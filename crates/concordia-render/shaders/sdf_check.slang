// Test kernel (M9 9.1b, `src/gi/photon/sdf_atlas.rs`): field 0's distance at each point, from its
// level 0 and level 1, as `sdf.slang` samples them.
import bindless;
import sdf;

struct ProbePush { uint fields; uint tables; uint atlas; uint points; uint out; uint count; };

[shader("compute")]
[numthreads(64, 1, 1)]
void sdf_probe(uint3 id : SV_DispatchThreadID, uniform ProbePush push) {
    if (id.x >= push.count) return;
    float3 p = ((float4*)g_buffers.ptr[push.points])[id.x].xyz;
    float* out = (float*)g_buffers.ptr[push.out];
    for (uint level = 0; level < 2; level++) {
        SdfField f = sdf_field(push.fields, level);
        out[id.x * 2 + level] = sdf_distance(f, push.tables, push.atlas, p);
    }
}
