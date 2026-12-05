// Test kernel (M16 16.3a, `src/lut_check.rs`): `lut_sample` at each point, as the tonemap pass
// will sample a grading LUT.
import bindless;
import lut;

struct LutPush {
    uint lut; uint size; uint points; uint out; uint count;
    float min_r; float min_g; float min_b; float max_r; float max_g; float max_b;
};

[shader("compute")]
[numthreads(64, 1, 1)]
void lut_check(uint3 id : SV_DispatchThreadID, uniform LutPush push) {
    if (id.x >= push.count) return;
    float3 rgb = ((float4*)g_buffers.ptr[push.points])[id.x].xyz;
    LutDomain domain = { float3(push.min_r, push.min_g, push.min_b),
                         float3(push.max_r, push.max_g, push.max_b) };
    float3 v = lut_sample(push.lut, push.size, domain, rgb);
    ((float4*)g_buffers.ptr[push.out])[id.x] = float4(v, 0.0);
}
