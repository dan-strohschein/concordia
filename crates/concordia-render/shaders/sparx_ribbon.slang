// Sparx ribbons (M11 11.9, ADR-0241): each instance slice's alive particles ordered by
// (`ribbon_id`, `spawn_index`) through `sparx_sort.slang`'s bitonic steps (this file only makes
// the keys), then one strip record per sorted entry: the strip's two edge points at that particle,
// its u along the ribbon, its color and normal, and whether it joins the next entry. `DrawIndirect`
// draws one two-triangle segment per entry from these (`sparx_draw.slang`'s `sparx_ribbon_vs`);
// `concordia_render::sparx::ribbon` mirrors the records (`Strip`).
import bindless;
import sparx_sim;

struct SparxRibbonPush
{
    uint attributes; // the pool's attribute regions
    uint counters; // SPARX_COUNTER_WORDS per slice
    uint alive; // the current alive lists
    uint sim_draws; // the simulation's DrawIndirect arguments (instances 0: hidden)
    uint instances; // per slice: its world matrix (4 float4 columns)
    uint keys; // 2 words per entry
    uint values; // the sorted slots, `padded` per slice
    uint strips; // RIBBON_STRIP_WORDS per entry
    uint draws; // this ribbon's DrawIndirect arguments, 4 words per slice
    uint capacity;
    uint padded;
    uint pool_words;
    uint slices;
    uint position; // word offsets in a slice's region (SPARX_NO_ATTRIBUTE: unwritten)
    uint ribbon_id;
    uint spawn_index;
    uint width;
    uint width_words; // 1 (F32) or 2 (Float2: its first component)
    uint color;
    uint flags; // RIBBON_TILE, RIBBON_AXIS
    uint max_segments;
    float tile; // metres per u (Tile)
    float max_gap;
    float axis_x;
    float axis_y;
    float axis_z;
    float eye_x;
    float eye_y;
    float eye_z;
};

static const uint SPARX_NO_ATTRIBUTE = 0xffffffffu;
static const uint SPARX_SORT_LAST = 0xffffffffu;
static const uint RIBBON_TILE = 1u;
static const uint RIBBON_AXIS = 2u;
static const uint RIBBON_STRIP_WORDS = 16u;
// What an unwritten width reads (`ribbon::FALLBACK_WIDTH`).
static const float RIBBON_FALLBACK_WIDTH = 0.1;

uint ribbon_word(uint* pool, uint at, uint slot, uint fallback)
{
    return at == SPARX_NO_ATTRIBUTE ? fallback : pool[at + slot];
}

// `sparx_ribbon_keys`: one thread per entry; a listed particle's key is (ribbon, spawn index), so
// ascending keys run ribbon by ribbon, oldest first. Entries past the alive count sort last.
[shader("compute")]
[numthreads(64, 1, 1)]
void sparx_ribbon_keys(uint3 tid : SV_DispatchThreadID, uniform SparxRibbonPush push)
{
    uint t = sparx_thread(tid);
    if (t >= push.slices * push.padded)
    {
        return;
    }
    uint s = t / push.padded;
    uint i = t - s * push.padded;
    uint* keys = sparx_buffer(push.keys);
    uint* values = sparx_buffer(push.values);
    if (i >= sparx_buffer(push.counters)[s * SPARX_COUNTER_WORDS + SPARX_ALIVE] || i >= push.capacity)
    {
        keys[t * 2u] = SPARX_SORT_LAST;
        keys[t * 2u + 1u] = SPARX_SORT_LAST;
        values[t] = SPARX_SORT_LAST;
        return;
    }
    uint slot = sparx_buffer(push.alive)[s * push.capacity + i];
    uint* pool = sparx_buffer(push.attributes) + s * push.pool_words;
    keys[t * 2u] = ribbon_word(pool, push.ribbon_id, slot, 0u);
    keys[t * 2u + 1u] = ribbon_word(pool, push.spawn_index, slot, slot);
    values[t] = slot;
}

float4 ribbon_column(uint4* m, uint c) { return asfloat(m[c]); }

// Sorted entry `i` of slice `s`: its world position.
float3 ribbon_point(SparxRibbonPush push, uint s, uint i)
{
    uint slot = sparx_buffer(push.values)[s * push.padded + i];
    uint* pool = sparx_buffer(push.attributes) + s * push.pool_words;
    uint w = push.position + slot * 4u;
    float3 p = asfloat(uint3(pool[w], pool[w + 1u], pool[w + 2u]));
    uint4* m = ((uint4*)g_buffers.ptr[push.instances]) + s * 4u;
    return (ribbon_column(m, 0) * p.x + ribbon_column(m, 1) * p.y + ribbon_column(m, 2) * p.z + ribbon_column(m, 3)).xyz;
}

uint ribbon_of(SparxRibbonPush push, uint s, uint i)
{
    return sparx_buffer(push.keys)[(s * push.padded + i) * 2u];
}

// The first sorted entry of slice `s` (of `n`) whose ribbon is greater than `r` (`above`) or at
// least `r`: a binary search over the sorted keys.
uint ribbon_bound(SparxRibbonPush push, uint s, uint n, uint r, bool above)
{
    uint lo = 0u;
    uint hi = n;
    while (lo < hi)
    {
        uint mid = (lo + hi) / 2u;
        uint k = ribbon_of(push, s, mid);
        if (above ? k <= r : k < r)
        {
            lo = mid + 1u;
        }
        else
        {
            hi = mid;
        }
    }
    return lo;
}

// Any unit vector across `v`.
float3 ribbon_perpendicular(float3 v)
{
    float3 a = abs(v.x) < 0.9 ? float3(1.0, 0.0, 0.0) : float3(0.0, 1.0, 0.0);
    return normalize(cross(v, a));
}

// `sparx_ribbon_strip`: one thread per sorted entry. Entry `i` joins entry `i + 1` when both are on
// one ribbon, `i` is among its newest `max_segments` segments, and they are at most `max_gap`
// apart; the strip's width at `i` runs across its tangent and the view (or the axis).
[shader("compute")]
[numthreads(64, 1, 1)]
void sparx_ribbon_strip(uint3 tid : SV_DispatchThreadID, uniform SparxRibbonPush push)
{
    uint t = sparx_thread(tid);
    if (t >= push.slices * push.padded)
    {
        return;
    }
    uint s = t / push.padded;
    uint i = t - s * push.padded;
    uint n = min(sparx_buffer(push.counters)[s * SPARX_COUNTER_WORDS + SPARX_ALIVE], push.capacity);
    uint* strip = sparx_buffer(push.strips) + t * RIBBON_STRIP_WORDS;
    if (i == 0u)
    {
        // Six vertices per segment; no segments for a hidden slice (the simulation drew none).
        uint drawn = sparx_buffer(push.sim_draws)[s * 4u + 1u];
        uint* d = sparx_buffer(push.draws) + s * 4u;
        d[0] = SPARX_VERTICES;
        d[1] = (drawn == 0u || n == 0u) ? 0u : n - 1u;
        d[2] = 0u;
        d[3] = s * push.padded;
    }
    if (i >= n)
    {
        for (uint k = 0u; k < RIBBON_STRIP_WORDS; k++)
        {
            strip[k] = 0u;
        }
        return;
    }
    uint r = ribbon_of(push, s, i);
    uint last = ribbon_bound(push, s, n, r, true) - 1u;
    uint first = max(ribbon_bound(push, s, n, r, false), last >= push.max_segments ? last - push.max_segments : 0u);
    float3 p = ribbon_point(push, s, i);
    bool drawn = i >= first;
    bool joined = drawn && i < last && distance(p, ribbon_point(push, s, i + 1u)) <= push.max_gap;
    bool joined_before = drawn && i > first && distance(p, ribbon_point(push, s, i - 1u)) <= push.max_gap;
    float3 ahead = joined ? ribbon_point(push, s, i + 1u) : p;
    float3 behind = joined_before ? ribbon_point(push, s, i - 1u) : p;
    float3 tangent = ahead - behind;
    float3 eye = float3(push.eye_x, push.eye_y, push.eye_z);
    float3 facing = (push.flags & RIBBON_AXIS) != 0u ? float3(push.axis_x, push.axis_y, push.axis_z) : eye - p;
    float3 across = cross(tangent, facing);
    if (dot(tangent, tangent) < 1e-12)
    {
        across = ribbon_perpendicular(facing);
    }
    else if (dot(across, across) < 1e-12 * dot(tangent, tangent) * dot(facing, facing))
    {
        across = ribbon_perpendicular(tangent);
    }
    across = normalize(across);
    float3 normal = normalize(cross(across, dot(tangent, tangent) < 1e-12 ? ribbon_perpendicular(across) : tangent));
    if (dot(normal, eye - p) < 0.0)
    {
        normal = -normal;
    }
    uint slot = sparx_buffer(push.values)[s * push.padded + i];
    uint* pool = sparx_buffer(push.attributes) + s * push.pool_words;
    float width = push.width == SPARX_NO_ATTRIBUTE ? RIBBON_FALLBACK_WIDTH : asfloat(pool[push.width + slot * push.width_words]);
    float4 color = float4(1.0, 1.0, 1.0, 1.0);
    if (push.color != SPARX_NO_ATTRIBUTE)
    {
        uint w = push.color + slot * 4u;
        color = asfloat(uint4(pool[w], pool[w + 1u], pool[w + 2u], pool[w + 3u]));
    }
    // u: Stretch over the drawn points, or metres along the strip from its oldest drawn point.
    float u = 0.0;
    if ((push.flags & RIBBON_TILE) != 0u)
    {
        float along = 0.0;
        float3 prev = ribbon_point(push, s, first);
        for (uint k = first + 1u; k <= i && drawn; k++)
        {
            float3 q = ribbon_point(push, s, k);
            along += distance(prev, q);
            prev = q;
        }
        u = along / max(push.tile, 1e-6);
    }
    else if (drawn && last > first)
    {
        u = float(i - first) / float(last - first);
    }
    float3 left = p - across * (0.5 * width);
    float3 right = p + across * (0.5 * width);
    strip[0] = asuint(left.x);
    strip[1] = asuint(left.y);
    strip[2] = asuint(left.z);
    strip[3] = asuint(u);
    strip[4] = asuint(right.x);
    strip[5] = asuint(right.y);
    strip[6] = asuint(right.z);
    strip[7] = joined ? 1u : 0u;
    strip[8] = asuint(color.x);
    strip[9] = asuint(color.y);
    strip[10] = asuint(color.z);
    strip[11] = asuint(color.w);
    strip[12] = asuint(normal.x);
    strip[13] = asuint(normal.y);
    strip[14] = asuint(normal.z);
    strip[15] = r;
}
