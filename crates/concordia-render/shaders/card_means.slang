// The means reflections read at their hits (M9 9.7d, M7 7.0d; `src/gi/photon/card_light.rs`): for
// each texel of each card lit this frame, the radiance, the indirect irradiance it was lit with and
// the albedo, averaged over the card's texels within `radius` (a square, inside the card) that hold
// a surface within two voxels of that texel's depth. Once a texel, not once a ray.
import bindless;
import card_cache;
import clipmap;

struct MeansPush {
    uint cards; uint count; uint work; uint normal; uint radiance; uint albedo; uint indirect;
    uint means; uint side; uint clip; uint levels; uint radius;
};

[shader("compute")]
[numthreads(8, 8, 1)]
void card_means(uint3 id : SV_DispatchThreadID, uniform MeansPush push) {
    if (id.z >= push.count) return;
    float4* rows = ((float4*)g_buffers.ptr[push.cards]) + g_buffers.ptr[push.work][id.z] * CARD_ROWS;
    uint4 rect = asuint(rows[8]);
    if (id.x >= rect.z || id.y >= rect.w) return;
    int2 px = int2(rect.xy + id.xy);
    float4 own = g_textures.tex[push.normal].Load(int3(px, 0));
    if (own.w < 0.5) return;
    float slack = 2.0 * clip_voxel_at(push.clip, push.levels, card_texel_position(rows, id.xy, own.z));
    int2 lo = int2(rect.xy);
    int2 hi = lo + int2(rect.zw) - 1;
    bool lit = push.indirect != NO_CARD && asuint(rows[10]).x > 0;
    CardMeans sum;
    sum.radiance = float3(0.0);
    sum.indirect = float3(0.0);
    sum.albedo = float3(0.0);
    float count = 0.0;
    int k = int(push.radius);
    for (int dy = -k; dy <= k; dy++) {
        for (int dx = -k; dx <= k; dx++) {
            int2 q = clamp(px + int2(dx, dy), lo, hi);
            float4 nd = g_textures.tex[push.normal].Load(int3(q, 0));
            if (nd.w < 0.5 || abs(nd.z - own.z) * rows[9].w > slack) { continue; }
            sum.radiance += g_textures.tex[push.radiance].Load(int3(q, 0)).rgb;
            sum.albedo += g_textures.tex[push.albedo].Load(int3(q, 0)).rgb;
            if (lit) { sum.indirect += g_textures.tex[push.indirect].Load(int3(q, 0)).rgb; }
            count += 1.0;
        }
    }
    sum.radiance /= count;
    sum.indirect /= count;
    sum.albedo /= count;
    card_means_write(push.means, uint(px.y) * push.side + uint(px.x), sum);
}
