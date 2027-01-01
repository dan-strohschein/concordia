// The surface cache's tables and hit lookup (M9 9.4b; `src/gi/photon/card_tables.rs` writes
// them). A card is eleven float4 rows: clip → world (0-3), world → clip (4-7), its square (8,
// uint), its world normal and depth extent in metres (9), its frames lit, instance and frames lit
// since the scene changed (10, uint).
// An instance is two rows: its bounds' min with its first card, their max with its card count.
// After the instances' 2N rows come a hierarchy over their bounds (M7 7.0d): its leaf order (N
// words, packed four to a row) and then its nodes (`GpuBvh::tree_rows`, two rows each).
// A loose instance (M7 7.0d: one without lit cards of its own, `LOOSE` set in its count) names a
// record after those instead of its first card: world → the space its donor's cards were captured
// in (3 rows); the donor's first card, its card count (0: no donor), the faces' light's buffer and
// the loose instance's index there (uint); the atlas's albedo and emission textures (uint) and
// that space's scale; its mean albedo; its mean emission.
module card_cache;
import bindless;
import bvh;
import gi;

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
static const uint LOOSE = 0x80000000u;
// Faces of a loose instance's box that are lit (+x, -x, +y, -y, +z, -z).
public static const uint LOOSE_FACES = 6;

float3 linear(float4* m, float3 v) { return float3(dot(m[0].xyz, v), dot(m[1].xyz, v), dot(m[2].xyz, v)); }

// `n` through `m`'s inverse transpose (its cofactors: any positive scale).
float3 normal_through(float4* m, float3 n) {
    float3 c = float3(dot(cross(m[1].xyz, m[2].xyz), n), dot(cross(m[2].xyz, m[0].xyz), n), dot(cross(m[0].xyz, m[1].xyz), n));
    return normalize(c);
}

// The irradiance of loose record `m`'s instance facing `n`.
float3 loose_irradiance(float4* m, float3 n) {
    uint4 at = asuint(m[3]);
    float4* faces = ((float4*)g_buffers.ptr[at.z]) + at.w * LOOSE_FACES;
    float3 w = n * n;
    return w.x * faces[n.x >= 0.0 ? 0 : 1].rgb + w.y * faces[n.y >= 0.0 ? 2 : 3].rgb + w.z * faces[n.z >= 0.0 ? 4 : 5].rgb;
}

// The share of its worth a card loses whose surface is a whole slack away: a panel close to a wall
// wins over the wall.
static const float FAR_LOSS = 0.25;

// The search `card_find` runs over the instances the hierarchy finds round a point.
struct CardSearch : IBvhPointVisitor {
    CardTables t; float3 x; float3 n; float slack;
    float best; uint found; int2 texel;
    // The loose instance's record row, when that is what was found (`found` is then its donor's
    // card, or `NO_CARD` without one).
    uint loose;

    // Instance `i`'s lit card facing most like `n` (better than `best`) whose captured surface
    // under `x` lies within `slack` of it.
    [mutating] void visit(uint i) {
        float4* inst = (float4*)g_buffers.ptr[t.instances];
        float4 lo = inst[i * 2];
        float4 hi = inst[i * 2 + 1];
        if (any(x < lo.xyz - slack) || any(x > hi.xyz + slack)) { return; }
        if ((asuint(hi.w) & LOOSE) == 0) {
            search(asuint(lo.w), asuint(hi.w), x, n, slack, 1.0, NO_CARD);
            return;
        }
        uint record = asuint(lo.w);
        float4* m = inst + record;
        uint4 at = asuint(m[3]);
        if (at.y > 0) {
            float3 held = linear(m, x) + float3(m[0].w, m[1].w, m[2].w);
            // A hair behind, so cards of its own win.
            search(at.x, at.y, held, normal_through(m, n), slack * m[4].z, 0.99, record);
            return;
        }
        // No surface to match: of such boxes, the one whose face along `n` is nearest. Less than
        // any card's.
        float3 half = (hi.xyz - lo.xyz) * 0.5;
        float gap = abs(dot(x - (lo.xyz + half), n) - dot(half, abs(n)));
        float close = 1e-3 / (1.0 + gap);
        if (close > best) {
            best = close;
            found = NO_CARD;
            loose = record;
        }
    }

    // Of cards `first` on, the one facing most like `n` (times `worth`, better than `best`) whose
    // captured surface under `x` lies within `slack` of it; of those facing alike, the nearest.
    [mutating] void search(uint first, uint count, float3 x, float3 n, float slack, float worth, uint record) {
        for (uint c = first; c < first + count; c++) {
            float4* r = card_rows(t, c);
            float facing = dot(r[9].xyz, n) * worth;
            if (facing <= best) { continue; }
            int2 px;
            float depth;
            if (!card_texel(r, x, px, depth)) { continue; }
            float4 nd = g_textures.tex[t.normal].Load(int3(px, 0));
            float gap = abs(depth - nd.z) * r[9].w;
            if (nd.w < 0.5 || gap > slack) { continue; }
            float score = facing * (1.0 - FAR_LOSS * gap / slack);
            if (score <= best) { continue; }
            best = score;
            found = c;
            texel = px;
            loose = record;
        }
    }
};

// The instance whose light a ray query's hit on `inst` takes, from buffer `owners` (`NO_CARD`:
// not known).
public uint card_owner(uint owners, uint inst) {
    return owners == NO_CARD ? NO_CARD : ((uint*)g_buffers.ptr[owners])[inst];
}

// The search at `x`, and how many hierarchy nodes it visited: in instance `owner` if it is known
// and has a surface there, else in all near `x`.
CardSearch card_search(CardTables t, float3 x, float3 n, float slack, uint owner, out uint visited) {
    CardSearch s;
    s.t = t; s.x = x; s.n = n; s.slack = slack;
    s.best = 0.0; s.found = NO_CARD; s.texel = int2(0); s.loose = NO_CARD;
    visited = 0;
    if (owner != NO_CARD) {
        s.visit(owner);
        if (s.found != NO_CARD || s.loose != NO_CARD) { return s; }
    }
    if (t.instance_count > 0) {
        uint* order = ((uint*)g_buffers.ptr[t.instances]) + t.instance_count * 8;
        float4* nodes = ((float4*)g_buffers.ptr[t.instances]) + t.instance_count * 2 + (t.instance_count + 3) / 4;
        visited = bvh_point_walk(nodes, order, x, slack, s);
    }
    return s;
}

// `card_find`, also giving how many hierarchy nodes the search visited (M7 7.0d: logarithmic in
// the instance count, not linear).
public uint card_find_counted(CardTables t, float3 x, float3 n, float slack, out int2 texel, out uint visited) {
    CardSearch s = card_search(t, x, n, slack, NO_CARD, visited);
    texel = s.texel;
    return s.found;
}

// The mean of texture `tex` over the texels within `radius` of `px`, inside card `r`, whose
// surface lies within `slack` of that of `px`.
float3 card_mean(CardTables t, float4* r, uint tex, int2 px, int radius, float slack) {
    uint4 rect = asuint(r[8]);
    int2 lo = int2(rect.xy);
    int2 hi = lo + int2(rect.zw) - 1;
    float depth = g_textures.tex[t.normal].Load(int3(px, 0)).z;
    float3 sum = float3(0.0);
    float count = 0.0;
    for (int dy = -radius; dy <= radius; dy++) {
        for (int dx = -radius; dx <= radius; dx++) {
            int2 q = clamp(px + int2(dx, dy), lo, hi);
            float4 nd = g_textures.tex[t.normal].Load(int3(q, 0));
            if ((dx != 0 || dy != 0) && (nd.w < 0.5 || abs(nd.z - depth) * r[9].w > slack)) { continue; }
            sum += g_textures.tex[tex].Load(int3(q, 0)).rgb;
            count += 1.0;
        }
    }
    return sum / count;
}

// The radiance of the loose instance `s` found, facing `n`: its donor's surface (else its mean
// look) in its own light.
float3 loose_radiance(CardSearch s, float3 n, float slack, int radius, out float3 albedo) {
    float4* m = ((float4*)g_buffers.ptr[s.t.instances]) + s.loose;
    albedo = m[5].rgb;
    float3 emission = m[6].rgb;
    if (s.found != NO_CARD) {
        uint2 tex = asuint(m[4]).xy;
        float4* r = card_rows(s.t, s.found);
        albedo = card_mean(s.t, r, tex.x, s.texel, radius, slack * m[4].z);
        emission = card_mean(s.t, r, tex.y, s.texel, radius, slack * m[4].z);
    }
    return gi_stored(albedo / 3.14159265 * loose_irradiance(m, n) + emission);
}

// The card under world point `x` with normal `n` and its texel there (`NO_CARD` when none; a loose
// instance's is its donor's): of
// the instances whose bounds, grown by `slack` metres, hold `x` (found through the hierarchy over
// their bounds), the lit card facing most like `n` whose captured surface under `x` lies within
// `slack` of it. (Every card in the table was lit earlier in the frame.)
public uint card_find(CardTables t, float3 x, float3 n, float slack, out int2 texel) {
    uint visited;
    return card_find_counted(t, x, n, slack, texel, visited);
}

// The radiance the cards hold at world point `x` with normal `n` (w 1 when a card covers it,
// else 0): `card_find`'s card, or a loose instance's own light (w 2).
public float4 card_lookup(CardTables t, float3 x, float3 n, float slack) {
    return card_lookup_on(t, x, n, slack, NO_CARD);
}

// `card_lookup` on what is known to be instance `owner` (`card_owner`).
public float4 card_lookup_on(CardTables t, float3 x, float3 n, float slack, uint owner) {
    CardMeans around;
    return card_light_around(t, x, n, slack, owner, 0, NO_CARD, 0, around);
}

// The world position of texel `at` of the card with rows `r`, at captured depth `depth`.
public float3 card_texel_position(float4* r, uint2 at, float depth) {
    uint4 rect = asuint(r[8]);
    float4 clip = float4((float(at.x) + 0.5) / float(rect.z) * 2.0 - 1.0,
                         1.0 - (float(at.y) + 0.5) / float(rect.w) * 2.0, 1.0 - depth, 1.0);
    float4 h = float4(dot(r[0], clip), dot(r[1], clip), dot(r[2], clip), dot(r[3], clip));
    return h.xyz / h.w;
}

// A texel's means over the card's texels round it (`card_means.slang`; M9 9.7d): a reflection sees
// a hit's texel at about screen size, so its radiosity noise, which a diffuse gather averages away
// over many hits, would show in it as grain.
public struct CardMeans { public float3 radiance; public float3 indirect; public float3 albedo; };

// Two rows a texel: radiance and packed albedo, then indirect irradiance.
public void card_means_write(uint means, uint at, CardMeans m) {
    float4* rows = ((float4*)g_buffers.ptr[means]) + at * 2;
    uint3 tint = uint3(round(saturate(m.albedo) * 1023.0));
    rows[0] = float4(m.radiance, asfloat(tint.x | tint.y << 10 | tint.z << 20));
    rows[1] = float4(m.indirect, 0.0);
}

CardMeans card_means_read(uint means, uint at) {
    float4* rows = ((float4*)g_buffers.ptr[means]) + at * 2;
    uint tint = asuint(rows[0].w);
    CardMeans m;
    m.radiance = rows[0].rgb;
    m.indirect = rows[1].rgb;
    m.albedo = float3(uint3(tint, tint >> 10, tint >> 20) & 1023) / 1023.0;
    return m;
}

// `card_lookup` with the means round the texel from buffer `means`, an atlas `side` texels wide
// (`NO_CARD`: the texel's own light, and neither albedo nor indirect light). A loose instance's
// light averages its donor's look over `radius` texels; with w 2, it has the radiance cache's
// already.
public float4 card_light_around(CardTables t, float3 x, float3 n, float slack, uint owner, uint radius, uint means, uint side,
                                out CardMeans around) {
    around.radiance = float3(0.0);
    around.indirect = float3(0.0);
    around.albedo = float3(0.0);
    uint visited;
    CardSearch s = card_search(t, x, n, slack, owner, visited);
    if (s.loose != NO_CARD) { return float4(loose_radiance(s, n, slack, int(radius), around.albedo), 2.0); }
    if (s.found == NO_CARD) { return float4(0.0); }
    if (means == NO_CARD || radius == 0) { return float4(g_textures.tex[t.radiance].Load(int3(s.texel, 0)).rgb, 1.0); }
    around = card_means_read(means, uint(s.texel.y) * side + uint(s.texel.x));
    return float4(around.radiance, 1.0);
}
