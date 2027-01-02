// Dynamic diffuse GI from probes (M4 4.8; Majercik et al. 2019 and 2021): the probe volume, its
// atlases and sampling, shared by the probe update (`gi_update.slang`) and the forward pass. Every
// rule mirrors `src/gi` (`octa.rs`, `probe.rs`), whose CPU tests pin it.
module gi;
import bindless;
import wrap;

// Interior texels per probe and with the one-texel border (irradiance, distance).
public static const uint GI_IRR = 8;
public static const uint GI_IRR_TILE = 10;
public static const uint GI_DIST = 16;
public static const uint GI_DIST_TILE = 18;
// A ray that hit nothing stores this distance.
public static const float GI_MISS = 1e30;
// Backface hits store -GI_BACKFACE × t (Majercik et al. 2021).
public static const float GI_BACKFACE = 0.2;

// The parameter block (`src/gi/gpu.rs`, `Params::rows`), one float4/uint4 per row:
//  0 origin.xyz, spacing          1 counts.xyz, rays per probe
//  2 probes, rays, irradiance, distance (buffer indices)
//  3 sun direction.xyz, has sun   4 sun illuminance.xyz, frame
//  5 lights, light count, looks, instance looks (buffer indices)
//  6-7 the BVH's rows (`bvh_from_rows`; 7.w: relocate probes this update)
//  8-10 the rays' rotation (rows)  11 has sky, events, event count, reset
//  12-20 the sky's SH9 irradiance  21 base hysteresis, max distance, normal bias, view bias
//  22 the top level's acceleration-structure index (ray queries, M4 4.8c), 1 when used
//  23 the old origin cell (int xyz) and 1 when the lattice scrolled this update (M4 4.8d)
//  24 the origin cell (int xyz), rounded once on the CPU (M9 9.0b5)
//  25 the probes near moved bounds (buffer index, any; one bit a slot) (M9 9.0b5); the updates
//     the probes share the work over, and 1 when only this one's probes are dispatched (M19)
//  26 the tiles as textures (`tiles.rs`): irradiance (× GI_TILE_SCALE), distance; columns, rows
//  27 the rays near each distance texel (`gi_update.slang`, `gi_near`; buffer index)
public struct GiVolume {
    public float3 origin; public float spacing;
    // The world cell of probe (0, 0, 0) (row 24): never rounded here, so the CPU agrees.
    public int3 origin_cell;
    public uint3 counts; public uint rays;
    // Bindless indices (structs passed by value must not hold pointers on Vulkan).
    public uint probes; public uint rays_buf; public uint irr; public uint dist;
    public uint irr_tiles; public uint dist_tiles; public uint2 tiles;
    public float max_distance; public float normal_bias; public float view_bias; public float base_hysteresis;
};

public GiVolume gi_volume(uint params) {
    float4* p = (float4*)g_buffers.ptr[params];
    uint4* u = (uint4*)g_buffers.ptr[params];
    GiVolume v = {
        p[0].xyz, p[0].w, int3(asint(u[24].x), asint(u[24].y), asint(u[24].z)), u[1].xyz, u[1].w,
        u[2].x, u[2].y, u[2].z, u[2].w,
        u[26].x, u[26].y, u[26].zw,
        p[21].y, p[21].z, p[21].w, p[21].x,
    };
    return v;
}

public float4* gi_probes(GiVolume v) { return (float4*)g_buffers.ptr[v.probes]; }
public float4* gi_rays(GiVolume v) { return (float4*)g_buffers.ptr[v.rays_buf]; }
public float4* gi_irr(GiVolume v) { return (float4*)g_buffers.ptr[v.irr]; }
public float2* gi_dist(GiVolume v) { return (float2*)g_buffers.ptr[v.dist]; }

public uint gi_probe_count(GiVolume v) { return v.counts.x * v.counts.y * v.counts.z; }

public uint gi_probe_index(GiVolume v, uint3 c) { return c.x + v.counts.x * (c.y + v.counts.y * c.z); }

public uint3 gi_probe_cell(GiVolume v, uint index) {
    return uint3(index % v.counts.x, (index / v.counts.x) % v.counts.y, index / (v.counts.x * v.counts.y));
}

// Toroidal addressing (M4 4.8d): a probe's slot is its world cell modulo the counts, so moving the
// lattice by whole cells keeps every probe still inside in its slot.


// The world cell the probe in slot `index` stands for.
public int3 gi_world_cell(GiVolume v, uint index) {
    int3 o = v.origin_cell;
    int3 n = int3(v.counts);
    return o + wrap(int3(gi_probe_cell(v, index)) - o, n);
}

// The slot of world cell `w` (inside the lattice).
public uint gi_slot(GiVolume v, int3 w) {
    uint3 c = uint3(wrap(w, int3(v.counts)));
    return gi_probe_index(v, c);
}

// Probe `index`'s position: its world cell's grid point (keeping the origin's offset within a
// cell, so origins needn't sit on multiples of the spacing) plus its relocation offset.
public float3 gi_probe_position(GiVolume v, uint index) {
    float3 within = v.origin - float3(v.origin_cell) * v.spacing;
    return float3(gi_world_cell(v, index)) * v.spacing + within + gi_probes(v)[index].xyz;
}

// Probe states (`.w` of the probe buffer): 0 inactive, 1 active, 2 fresh (entered by a scroll:
// traced, blended from scratch and relocated before it's sampled).
public bool gi_probe_active(GiVolume v, uint index) {
    return gi_is_active(gi_probes(v)[index].w);
}
bool gi_is_active(float state) { return state > 0.5 && state < 1.5; }

public bool gi_probe_fresh(GiVolume v, uint index) { return gi_probes(v)[index].w > 1.5; }

float2 gi_sign(float2 p) { return float2(p.x >= 0.0 ? 1.0 : -1.0, p.y >= 0.0 ? 1.0 : -1.0); }

// Octahedral mapping (Cigolle et al. 2014; `octa.rs`).
public float2 gi_octa_encode(float3 d) {
    float l1 = abs(d.x) + abs(d.y) + abs(d.z);
    if (!(l1 > 0.0)) return float2(0.0);
    float3 n = d / l1;
    return n.z >= 0.0 ? n.xy : (1.0 - abs(n.yx)) * gi_sign(n.xy);
}

public float3 gi_octa_decode(float2 p) {
    p = clamp(p, -1.0, 1.0);
    float z = 1.0 - abs(p.x) - abs(p.y);
    float2 xy = z >= 0.0 ? p : (1.0 - abs(p.yx)) * gi_sign(p);
    return normalize(float3(xy, z));
}

// `light` as a 16-bit float texture can hold it, one step below the largest. Past its range some
// GPUs store infinity, which blending with earlier frames would never lose.
public static const float GI_STORED_MAX = 65472.0;
public float3 gi_stored(float3 light) { return min(light, GI_STORED_MAX); }

// Ray `i` of `n`: a spherical Fibonacci direction.
public float3 gi_fibonacci(uint i, uint n) {
    float phi = 6.28318530718 * frac(float(i) * 0.61803398875);
    float z = 1.0 - (2.0 * float(i) + 1.0) / float(n);
    float r = sqrt(saturate(1.0 - z * z));
    return float3(cos(phi) * r, sin(phi) * r, z);
}

// The blend weight of the old value (`probe.rs` `hysteresis`).
public float gi_hysteresis(float old, float sample, float base, bool light_event) {
    float scale = max(max(abs(old), abs(sample)), 1e-4);
    float change = abs(sample - old) / scale;
    float t = saturate((change - 0.08) / (0.2 - 0.08));
    float s = t * t * (3.0 - 2.0 * t);
    float h = lerp(base, min(0.3, base), s);
    return light_event ? min(h, 0.5) : h;
}

// Visibility from moments (`probe.rs` `chebyshev`).
public float gi_chebyshev(float2 m, float d) {
    if (d <= m.x) return 1.0;
    float variance = abs(m.y - m.x * m.x);
    float x = d - m.x;
    float w = variance / (variance + x * x);
    return saturate(w * w * w);
}

// The irradiance tiles hold this much of the light, so 16-bit floats reach direct sunlight's.
static const float GI_TILE_SCALE = 1.0 / 8.0;

// The first texel of `probe`'s tile of `tile` texels a side.
public uint2 gi_tile_at(GiVolume v, uint probe, uint tile) {
    return uint2(probe % v.tiles.x, probe / v.tiles.x) * tile;
}

// Texture `tiles` at direction `d` in the bordered tile at column and row `at`, bilinear.
float4 gi_tile(GiVolume v, uint tiles, uint2 at, float3 d, uint inner) {
    uint tile = inner + 2;
    float2 t = (gi_octa_encode(d) * 0.5 + 0.5) * float(inner) + 1.0;
    float2 uv = (float2(at * tile) + t) / float2(v.tiles * tile);
    return g_textures.tex[tiles].SampleLevel(g_textures.samplers[SAMPLER_LINEAR_CLAMP], uv, 0.0);
}

// Writes texel `t` of `probe`'s tiles.
public void gi_store_irr(GiVolume v, uint probe, uint2 t, float3 light) {
    g_storage.tex[v.irr_tiles][gi_tile_at(v, probe, GI_IRR_TILE) + t] = float4(gi_stored(light * GI_TILE_SCALE), 1.0);
}
public void gi_store_dist(GiVolume v, uint probe, uint2 t, float2 moments) {
    g_storage.tex[v.dist_tiles][gi_tile_at(v, probe, GI_DIST_TILE) + t] = float4(moments, 0.0, 0.0);
}

// Irradiance (physical) at `p` with normal `n`, `to_eye` toward the viewer: the eight surrounding
// probes, trilinear, weighted by facing and by Chebyshev visibility from their depth moments.
public float3 gi_irradiance(GiVolume v, float3 p, float3 n, float3 to_eye) {
    float3 bias = (n * v.normal_bias + to_eye * v.view_bias) * v.spacing;
    float3 q = p + bias;
    float3 rel = (q - v.origin) / v.spacing;
    int3 last = max(int3(v.counts) - 2, int3(0));
    int3 base = clamp(int3(floor(rel)), int3(0), last);
    float3 alpha = saturate(rel - float3(base));
    // What the eight share is worked out once: integer division is slow. A cell's slot is its
    // world cell wrapped.
    int3 next = min(base + 1, int3(v.counts) - 1);
    int3 slot = wrap(v.origin_cell + base, int3(v.counts));
    int3 next_slot = wrap(v.origin_cell + next, int3(v.counts));
    float3 within = v.origin - float3(v.origin_cell) * v.spacing;
    float3 sum = float3(0.0);
    float wsum = 0.0;
    // A probe that can't see `p` has next to no weight, so its light isn't fetched, unless none can:
    // then a second round takes the mean of all of them.
    for (uint round = 0; round < 2 && wsum == 0.0; round++) {
        for (uint k = 0; k < 8; k++) {
            uint3 o = uint3(k & 1, (k >> 1) & 1, (k >> 2) & 1);
            int3 cell = select(o == 1, next, base);
            uint probe = gi_probe_index(v, uint3(select(o == 1, next_slot, slot)));
            float4 placed = gi_probes(v)[probe];
            if (!gi_is_active(placed.w)) continue;
            uint2 tile = uint2(probe % v.tiles.x, probe / v.tiles.x);
            float w = 1.0;
            if (round == 0) {
                float3 at = float3(v.origin_cell + cell) * v.spacing + within + placed.xyz;
                float3 tri = select(o == 1, alpha, 1.0 - alpha);
                float facing = (dot(normalize(at - p), n) + 1.0) * 0.5;
                float3 from_probe = q - at;
                float d = length(from_probe);
                w = tri.x * tri.y * tri.z * (facing * facing + 0.2);
                w *= gi_chebyshev(gi_tile(v, v.dist_tiles, tile, from_probe / max(d, 1e-6), GI_DIST).rg, d);
                if (w <= 1e-7) continue;
            }
            sum += gi_tile(v, v.irr_tiles, tile, n, GI_IRR).rgb / GI_TILE_SCALE * w;
            wsum += w;
        }
    }
    return wsum > 0.0 ? sum / wsum : float3(0.0);
}
