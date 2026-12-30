// Light for the surface cache's cards (M9 9.4a, 9.4b; `src/gi/photon/card_light.rs`): one thread
// per texel of each card the scheduler picked (group z indexes the work list, 9.4c; cards are
// `card_cache.slang`'s table), its world
// position rebuilt from the card's clip → world rows and the captured depth, lit by the sun and
// the punctual lights, shadowed through the global distance field and past it the far field
// (M10 10.7), plus the indirect irradiance radiosity gathered; writes albedo / π · irradiance +
// emission.
import bindless;
import card_cache;
import clipmap;
import gi;
import light;

struct LightPush {
    uint cards; uint count; uint albedo; uint normal; uint emission; uint radiance;
    uint lights; uint light_count; uint sun; uint clip; uint levels; uint indirect;
    uint work;
    // The far field (`clipmap.slang`'s `FarField`): its instance rows and count, and the atlas.
    uint far; uint far_count; uint fields; uint tables; uint atlas; uint _a; uint _b;
};

FarField light_far(LightPush push) {
    return far_field(push.far, push.far_count, push.fields, push.tables, push.atlas);
}

[shader("compute")]
[numthreads(8, 8, 1)]
void card_light(uint3 id : SV_DispatchThreadID, uniform LightPush push) {
    if (id.z >= push.count) return;
    uint card = g_buffers.ptr[push.work][id.z];
    float4* rows = ((float4*)g_buffers.ptr[push.cards]) + card * CARD_ROWS;
    uint4 rect = asuint(rows[8]);
    if (id.x >= rect.z || id.y >= rect.w) return;
    int2 px = int2(rect.xy + id.xy);
    float4 nd = g_textures.tex[push.normal].Load(int3(px, 0));
    if (nd.w < 0.5) {
        g_storage.tex[push.radiance][px] = float4(0.0);
        return;
    }
    float4 clip = float4((float(id.x) + 0.5) / float(rect.z) * 2.0 - 1.0,
                         1.0 - (float(id.y) + 0.5) / float(rect.w) * 2.0, 1.0 - nd.z, 1.0);
    float4 h = float4(dot(rows[0], clip), dot(rows[1], clip), dot(rows[2], clip), dot(rows[3], clip));
    float3 x = h.xyz / h.w;
    float3 n = gi_octa_decode(nd.xy);
    // Shadow rays start clear of the surface by two voxels of the level holding it (the
    // coarsest's beyond the clipmap): the march stops half that voxel from a surface.
    float3 from = x + n * (2.0 * clip_voxel_at(push.clip, push.levels, x));
    FarField far = light_far(push);
    float3 e = float3(0.0);
    float4* sun = (float4*)g_buffers.ptr[push.sun];
    if (sun[0].w > 0.5) {
        float3 l = -normalize(sun[0].xyz);
        float ndl = dot(n, l);
        if (ndl > 0.0 && clip_visible_far(push.clip, push.levels, far, from, l, 1e4)) { e += sun[1].rgb * ndl; }
    }
    float4* lights = (float4*)g_buffers.ptr[push.lights];
    for (uint i = 0; i < push.light_count; i++) {
        LightSample s = punctual_sample(lights, i, x, n, 0.0);
        if (!s.reaches) continue;
        float3 to_light = x + s.l * s.dist - from;
        if (s.shadowed && !clip_visible_far(push.clip, push.levels, far, from, normalize(to_light), length(to_light))) continue;
        e += s.e;
    }
    // Radiosity's indirect irradiance, gathered last frame (none before a card's first gather).
    if (push.indirect != 0xffffffffu && asuint(rows[10]).x > 0) {
        e += g_textures.tex[push.indirect].Load(int3(px, 0)).rgb;
    }
    float3 albedo = g_textures.tex[push.albedo].Load(int3(px, 0)).rgb;
    float3 emission = g_textures.tex[push.emission].Load(int3(px, 0)).rgb;
    g_storage.tex[push.radiance][px] = float4(gi_stored(albedo / 3.14159265 * e + emission), 1.0);
}
