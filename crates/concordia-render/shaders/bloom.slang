// Physically based bloom (M16 16.1, ADR-0340; `bloom.rs`). Mirrors concordia_render_types::bloom
// (the CPU reference; a test keeps them equal). Jimenez 2014: a half-resolution chain built with
// the 13-tap downsample, the first level soft-thresholded and Karis-weighted per texel (Karis
// 2014), then a 3 × 3 tent upsample at `radius`, each level added into the next larger. Levels are
// float4 texels in one buffer; every read is an integer texel read or a written-out bilinear, so
// no sampler is involved. The tonemap pass composites with `bloom_composite`.
module bloom;

import bindless;

// hdr: the pre-exposed HDR texture; buffer: the levels; first: 1 for the first level (reads hdr,
// prefilters, Karis-averages); src_*: the level read; dst_*: the level written; add_offset: the
// down level an upsample adds to; threshold, knee: the prefilter; radius: the tent's.
// cap: the luminance cap on the first level's input (0: none); add_weight / src_weight: the
// weights of the down level an upsample adds and of the level it reads (M21 21.99).
struct BloomPush {
    uint hdr; uint buffer; uint first; uint src_offset; uint src_width; uint src_height;
    uint dst_offset; uint dst_width; uint dst_height; uint add_offset;
    float threshold; float knee; float radius; float cap; float whole; float add_weight; float src_weight;
};

// The composite's inputs: the chain's result (level 0's size at `offset`), the output size, and
// the settings (`blend`: `BloomBlend::index`, M21 21.99); `hdr`, `mode` and `out` belong to the
// entry point using it.
public struct BloomCompositePush {
    public uint hdr; public uint mode; public uint buffer; public uint offset; public uint width; public uint height;
    public uint out_width; public uint out_height; public uint out;
    public float intensity; public float threshold; public float knee; public float radius; public float inv_levels;
    public uint blend; public float cap; public float whole;
};

// `BloomBlend`'s indices.
public static const uint BLOOM_MIX = 0;
public static const uint BLOOM_ADDITIVE = 1;
public static const uint BLOOM_SCREEN = 2;
public static const uint BLOOM_SOFTLIGHT = 3;
public static const uint BLOOM_REPLACE = 4;

// Whether `blend` acts on the display values, after the tonemapper.
public bool bloom_on_display(uint blend) { return blend == BLOOM_SCREEN || blend == BLOOM_SOFTLIGHT; }

// `c` scaled so its largest channel is at most `cap` (0: no cap; M21 21.99).
public float3 bloom_cap(float3 c, float cap) {
    float br = max(c.r, max(c.g, c.b));
    return cap > 0.0 && br > cap ? c * (cap / br) : c;
}

// What pixel `c` puts into the chain (`bloom::source`): capped, the part above the threshold
// plus `whole` of it (M21 21.99).
public float3 bloom_source(float3 c, float cap, float whole, float threshold, float knee) {
    c = bloom_cap(c, cap);
    float3 above = bloom_prefilter(c, threshold, knee);
    return whole > 0.0 ? above + c * whole : above;
}

public float bloom_luma(float3 c) { return dot(c, float3(0.2126, 0.7152, 0.0722)); }

// The part of `c` above the soft-knee threshold; the identity while `threshold` is 0.
public float3 bloom_prefilter(float3 c, float threshold, float knee) {
    if (threshold <= 0.0) { return c; }
    float k = threshold * knee + 1e-5;
    float br = max(c.r, max(c.g, c.b));
    float rq = clamp(br - threshold + k, 0.0, 2.0 * k);
    rq = rq * rq / (4.0 * k);
    float w = max(rq, br - threshold) / max(br, 1e-5);
    return c * w;
}

float3 level_at(uint buffer, uint offset, uint2 size, int2 p) {
    int2 q = clamp(p, int2(0, 0), int2(size) - 1);
    uint at = (offset + uint(q.y) * size.x + uint(q.x)) * 4;
    uint* b = g_buffers.ptr[buffer];
    return float3(asfloat(b[at]), asfloat(b[at + 1]), asfloat(b[at + 2]));
}

float3 source_at(BloomPush push, int2 p) {
    if (push.first != 0) {
        int2 q = clamp(p, int2(0, 0), int2(push.src_width, push.src_height) - 1);
        float3 c = g_textures.tex[push.hdr].Load(int3(q, 0)).rgb;
        return bloom_source(c, push.cap, push.whole, push.threshold, push.knee);
    }
    return level_at(push.buffer, push.src_offset, uint2(push.src_width, push.src_height), p);
}

// The average of the 2 × 2 texels around the corner `c` (integer coordinates are texel corners),
// each weighted by 1 / (1 + luma) on the first level (Karis 2014), so a lone bright texel weighs
// almost nothing.
float3 corner(BloomPush push, int2 c) {
    int2 offsets[4] = { int2(-1, -1), int2(0, -1), int2(-1, 0), int2(0, 0) };
    float3 sum = float3(0.0);
    float weights = 0.0;
    for (int t = 0; t < 4; t++) {
        float3 texel = source_at(push, c + offsets[t]);
        float w = push.first != 0 ? 1.0 / (1.0 + bloom_luma(texel)) : 1.0;
        sum += texel * w;
        weights += w;
    }
    return sum / weights;
}

void store(uint buffer, uint at, float3 c) {
    uint* b = g_buffers.ptr[buffer];
    b[at * 4] = asuint(c.r);
    b[at * 4 + 1] = asuint(c.g);
    b[at * 4 + 2] = asuint(c.b);
    b[at * 4 + 3] = 0;
}

// One texel of a level: the 13 taps (Jimenez 2014), the inner box weighing 0.5 and each of the four
// corner boxes 0.125, written as each tap's share.
[shader("compute")]
[numthreads(8, 8, 1)]
void bloom_down(uint3 id : SV_DispatchThreadID, uniform BloomPush push) {
    if (id.x >= push.dst_width || id.y >= push.dst_height) { return; }
    int2 c = int2(id.xy) * 2 + 1;
    int2 offsets[13] = {
        int2(-1, -1), int2(1, -1), int2(-1, 1), int2(1, 1),
        int2(-2, -2), int2(0, -2), int2(2, -2),
        int2(-2, 0), int2(0, 0), int2(2, 0),
        int2(-2, 2), int2(0, 2), int2(2, 2),
    };
    float kernel[13] = {
        0.125, 0.125, 0.125, 0.125,
        0.03125, 0.0625, 0.03125,
        0.0625, 0.125, 0.0625,
        0.03125, 0.0625, 0.03125,
    };
    float3 sum = float3(0.0);
    for (int t = 0; t < 13; t++) { sum += corner(push, c + offsets[t]) * kernel[t]; }
    store(push.buffer, push.dst_offset + id.y * push.dst_width + id.x, sum);
}

// `size`'s level at continuous texel coordinate `p` (texel centres at i + 0.5), bilinearly.
public float3 bloom_bilinear(uint buffer, uint offset, uint2 size, float2 p) {
    float2 q = p - 0.5;
    float2 f0 = floor(q);
    float2 t = q - f0;
    int2 i = int2(f0);
    float3 a = level_at(buffer, offset, size, i);
    float3 b = level_at(buffer, offset, size, i + int2(1, 0));
    float3 c = level_at(buffer, offset, size, i + int2(0, 1));
    float3 d = level_at(buffer, offset, size, i + int2(1, 1));
    float3 top = a + (b - a) * t.x;
    float3 bottom = c + (d - c) * t.x;
    return top + (bottom - top) * t.y;
}

// The 3 × 3 tent (1 2 1 / 16) over `size`'s level around `p`, `radius` texels apart.
public float3 bloom_tent(uint buffer, uint offset, uint2 size, float2 p, float radius) {
    float3 sum = float3(0.0);
    for (int j = -1; j <= 1; j++) {
        for (int i = -1; i <= 1; i++) {
            float w = float((2 - abs(i)) * (2 - abs(j)));
            sum += bloom_bilinear(buffer, offset, size, p + float2(i, j) * radius) * w;
        }
    }
    return sum / 16.0;
}

// Where large texel `pixel`'s centre falls in a level of `small` texels.
public float2 bloom_scaled(uint2 pixel, uint2 large, uint2 small) {
    return (float2(pixel) + 0.5) * (float2(small) / float2(large));
}

// One texel of a larger level: its down texel plus the smaller level's tent.
[shader("compute")]
[numthreads(8, 8, 1)]
void bloom_up(uint3 id : SV_DispatchThreadID, uniform BloomPush push) {
    if (id.x >= push.dst_width || id.y >= push.dst_height) { return; }
    uint2 small = uint2(push.src_width, push.src_height);
    uint2 large = uint2(push.dst_width, push.dst_height);
    float2 p = bloom_scaled(id.xy, large, small);
    float3 up = bloom_tent(push.buffer, push.src_offset, small, p, push.radius) * push.src_weight;
    float3 down = level_at(push.buffer, push.add_offset, large, int2(id.xy)) * push.add_weight;
    store(push.buffer, push.dst_offset + id.y * push.dst_width + id.x, down + up);
}

// The chain's glow at output pixel `pixel` (upsampled, divided by the level count).
public float3 bloom_glow(BloomCompositePush push, uint2 pixel) {
    uint2 size = uint2(push.width, push.height);
    float2 p = bloom_scaled(pixel, uint2(push.out_width, push.out_height), size);
    return bloom_tent(push.buffer, push.offset, size, p, push.radius) * push.inv_levels;
}

// The composited HDR colour at output `pixel`: hdr + intensity · (bloom − prefilter(hdr)), which
// is lerp(hdr, bloom, intensity) while the threshold is 0.
public float3 bloom_composite(BloomCompositePush push, float3 hdr, uint2 pixel) {
    return bloom_mix(push, hdr, bloom_glow(push, pixel));
}

// `hdr` composited with the chain's `glow` at its pixel (`bloom::hdr_blend`): the mix, additive
// or replace; the display blends leave it for `bloom_display_blend`.
public float3 bloom_mix(BloomCompositePush push, float3 hdr, float3 glow) {
    if (push.blend == BLOOM_ADDITIVE) { return hdr + glow * push.intensity; }
    if (push.blend == BLOOM_REPLACE) { return glow * push.intensity; }
    if (bloom_on_display(push.blend)) { return hdr; }
    float3 bright = bloom_source(hdr, push.cap, push.whole, push.threshold, push.knee);
    return hdr + (glow - bright) * push.intensity;
}

// Display value `d` blended with the tonemapped glow `g` (`bloom::display_blend`): screen or soft
// light (M21 21.99); else `d`.
public float3 bloom_display_blend(uint blend, float3 d, float3 g) {
    if (blend == BLOOM_SCREEN) { return d + g - d * g; }
    if (blend == BLOOM_SOFTLIGHT) { return (1.0 - 2.0 * g) * d * d + 2.0 * g * d; }
    return d;
}

// Test kernel (`bloom.rs`): the composite of every output pixel into buffer `out` (float4 each).
[shader("compute")]
[numthreads(8, 8, 1)]
void bloom_composite_check(uint3 id : SV_DispatchThreadID, uniform BloomCompositePush push) {
    if (id.x >= push.out_width || id.y >= push.out_height) { return; }
    float3 hdr = g_textures.tex[push.hdr].Load(int3(int2(id.xy), 0)).rgb;
    float3 glow = bloom_glow(push, id.xy);
    float3 c = bloom_mix(push, hdr, glow);
    // The display blends under the linear-clamp tonemapper (`bloom::composite_pixel`).
    if (bloom_on_display(push.blend)) { c = bloom_display_blend(push.blend, saturate(c), saturate(glow * push.intensity)); }
    store(push.out, id.y * push.out_width + id.x, c);
}
