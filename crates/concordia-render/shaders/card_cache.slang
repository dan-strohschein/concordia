// The surface cache's tables and hit lookup (M9 9.4b; `src/gi/photon/card_tables.rs` writes
// them). A card is eleven float4 rows: clip → world (0-3), world → clip (4-7), its square (8,
// uint), its world normal and depth extent in metres (9), its frames lit, instance and frames lit
// since the scene changed (10, uint).
// An instance is two rows: its bounds' min with its first card, their max with its card count.
module card_cache;
import bindless;

public static const uint CARD_ROWS = 11;

public struct CardTables {
    public uint cards; public uint instances; public uint instance_count;
    public uint normal; public uint radiance;
};

public float4* card_rows(CardTables t, uint card) { return ((float4*)g_buffers.ptr[t.cards]) + card * CARD_ROWS; }

// The texel of `card`'s square under world point `x`, and the card-space depth there
// (`false` when `x` projects outside the square).
public bool card_texel(float4* r, float3 x, out int2 px, out float depth) {
    float4 q = float4(x, 1.0);
    float4 c = float4(dot(r[4], q), dot(r[5], q), dot(r[6], q), dot(r[7], q));
    c /= c.w;
    px = int2(0);
    depth = 1.0 - c.z;
    if (any(abs(c.xy) > 1.0)) { return false; }
    uint4 rect = asuint(r[8]);
    float2 uv = float2(c.x * 0.5 + 0.5, 0.5 - c.y * 0.5);
    px = int2(rect.xy) + int2(min(uint2(uv * float2(rect.zw)), rect.zw - 1));
    return true;
}

public static const uint NO_CARD = 0xffffffffu;

// The card under world point `x` with normal `n` and its texel there (`NO_CARD` when none): of
// the instances whose bounds, grown by `slack` metres, hold `x`, the lit card facing most like `n`
// whose captured surface under `x` lies within `slack` of it. (Every card in the table was lit
// earlier in the frame.)
public uint card_find(CardTables t, float3 x, float3 n, float slack, out int2 texel) {
    float best = 0.0;
    uint found = NO_CARD;
    texel = int2(0);
    float4* inst = (float4*)g_buffers.ptr[t.instances];
    for (uint i = 0; i < t.instance_count; i++) {
        float4 lo = inst[i * 2];
        float4 hi = inst[i * 2 + 1];
        if (any(x < lo.xyz - slack) || any(x > hi.xyz + slack)) { continue; }
        uint first = asuint(lo.w);
        uint count = asuint(hi.w);
        for (uint c = first; c < first + count; c++) {
            float4* r = card_rows(t, c);
            float facing = dot(r[9].xyz, n);
            if (facing <= best) { continue; }
            int2 px;
            float depth;
            if (!card_texel(r, x, px, depth)) { continue; }
            float4 nd = g_textures.tex[t.normal].Load(int3(px, 0));
            if (nd.w < 0.5 || abs(depth - nd.z) * r[9].w > slack) { continue; }
            best = facing;
            found = c;
            texel = px;
        }
    }
    return found;
}

// The radiance the cards hold at world point `x` with normal `n` (w 1 when a card covers it,
// else 0): `card_find`'s card.
public float4 card_lookup(CardTables t, float3 x, float3 n, float slack) {
    return card_lookup_around(t, x, n, slack, 0);
}

// `card_lookup` averaged over the card's texels within `radius` of the one under `x` (a square,
// inside the card) that hold a surface within `slack` of that texel's depth (M9 9.7d): a
// reflection sees a hit's texel at about screen size, so its radiosity noise, which a diffuse
// gather averages away over many hits, would show in it as grain.
public float4 card_lookup_around(CardTables t, float3 x, float3 n, float slack, uint radius) {
    float3 albedo;
    float3 indirect;
    return card_light_around(t, x, n, slack, radius, NO_CARD, NO_CARD, albedo, indirect);
}

// `card_lookup_around`, with the same texels' mean albedo from texture `albedo_tex` and mean
// indirect irradiance from `indirect_tex` (radiosity's, as the card's light read it: none before
// the card's first lighting); zero for a texture that is `NO_CARD`.
public float4 card_light_around(CardTables t, float3 x, float3 n, float slack, uint radius, uint albedo_tex,
                                uint indirect_tex, out float3 albedo, out float3 indirect) {
    albedo = float3(0.0);
    indirect = float3(0.0);
    int2 px;
    uint card = card_find(t, x, n, slack, px);
    if (card == NO_CARD) { return float4(0.0); }
    float4* r = card_rows(t, card);
    uint4 rect = asuint(r[8]);
    int2 lo = int2(rect.xy);
    int2 hi = lo + int2(rect.zw) - 1;
    bool lit = asuint(r[10]).x > 0;
    float depth = g_textures.tex[t.normal].Load(int3(px, 0)).z;
    float3 sum = float3(0.0);
    float count = 0.0;
    int k = int(radius);
    for (int dy = -k; dy <= k; dy++) {
        for (int dx = -k; dx <= k; dx++) {
            int2 q = clamp(px + int2(dx, dy), lo, hi);
            float4 nd = g_textures.tex[t.normal].Load(int3(q, 0));
            if ((dx != 0 || dy != 0) && (nd.w < 0.5 || abs(nd.z - depth) * r[9].w > slack)) { continue; }
            sum += g_textures.tex[t.radiance].Load(int3(q, 0)).rgb;
            if (albedo_tex != NO_CARD) { albedo += g_textures.tex[albedo_tex].Load(int3(q, 0)).rgb; }
            if (indirect_tex != NO_CARD && lit) { indirect += g_textures.tex[indirect_tex].Load(int3(q, 0)).rgb; }
            count += 1.0;
        }
    }
    albedo /= count;
    indirect /= count;
    return float4(sum / count, 1.0);
}
