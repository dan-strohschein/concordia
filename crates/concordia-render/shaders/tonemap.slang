// HDR → display. Mirrors concordia_render::tonemap (CPU reference; a test keeps them equal):
// 0 AgX (Sobotka; minimal analytic fit), 1 Khronos PBR Neutral, 2 ACES fitted (Narkowicz), 3 linear clamp,
// 4 Hable's filmic curve (GDC 2010), its white point a half float in the mode's top 16 bits.
// Two entry points over `display`: `tonemap`, the plain frame (every post effect off, bit for bit),
// and `tonemap_post`, one family specialised by `#define`s (`post/grade.rs`' `TonemapFeatures`): bloom's
// composite (M16 16.1), white balance and the grade before the operator, the LUT after it (16.3b),
// and the lens effects (16.6): chromatic aberration on the HDR input, dirt in bloom's composite,
// vignette and grain after the LUT; and the `bloom` view's chain (`bloom_glow`) alone in place of
// the frame (16.7a).
import bindless;
import bloom;
import grade;
import lens;

#ifndef TONEMAP_BLOOM
#define TONEMAP_BLOOM 0
#endif
#ifndef TONEMAP_GRADE
#define TONEMAP_GRADE 0
#endif
#ifndef TONEMAP_LUT
#define TONEMAP_LUT 0
#endif
#ifndef TONEMAP_LENS
#define TONEMAP_LENS 0
#endif
#ifndef TONEMAP_BLOOM_VIEW
#define TONEMAP_BLOOM_VIEW 0
#endif
#ifndef TONEMAP_ADJUST
#define TONEMAP_ADJUST 0
#endif

struct TonemapPush { uint hdr; uint mode; };

// `tonemap_post`'s push: bloom's composite inputs (as `BloomCompositePush`), the grade buffer and
// the lens settings (as `LensSettings`).
struct TonemapPostPush {
    uint hdr; uint mode; uint buffer; uint offset; uint width; uint height;
    uint out_width; uint out_height; uint out;
    float intensity; float threshold; float knee; float radius; float inv_levels;
    uint grade;
    float vignette; float ca_intensity; float ca_start;
    float grain_intensity; float grain_response; uint grain_size;
    uint frame; uint dirt; float dirt_intensity;
    uint blend; float cap; float whole;
};
struct VsOut { float4 position : SV_Position; };

[shader("vertex")]
VsOut fullscreen(uint vid : SV_VertexID) {
    float2 uv = float2((vid << 1) & 2, vid & 2);
    VsOut o;
    o.position = float4(uv * 2.0 - 1.0, 0.0, 1.0);
    return o;
}

float3 pbr_neutral(float3 color) {
    const float start = 0.8 - 0.04;
    const float desaturation = 0.15;
    float x = min(color.r, min(color.g, color.b));
    float offset = x < 0.08 ? x - 6.25 * x * x : 0.04;
    color -= offset;
    float peak = max(color.r, max(color.g, color.b));
    if (peak < start) { return color; }
    float d = 1.0 - start;
    float new_peak = 1.0 - d * d / (peak + d - start);
    color *= new_peak / peak;
    float g = 1.0 - 1.0 / (desaturation * (peak - new_peak) + 1.0);
    return lerp(color, float3(new_peak), g);
}

static const float AGX_MIN_EV = -12.47393;
static const float AGX_MAX_EV = 4.026069;

float3 mul_rows(float3 r0, float3 r1, float3 r2, float3 v) { return float3(dot(r0, v), dot(r1, v), dot(r2, v)); }

float agx_contrast(float x) {
    float x2 = x * x;
    float x4 = x2 * x2;
    return 15.5 * x4 * x2 - 40.14 * x4 * x + 31.96 * x4 - 6.868 * x2 * x + 0.4298 * x2 + 0.1191 * x - 0.00232;
}

float3 agx(float3 c) {
    float3 v = mul_rows(float3(0.84247906, 0.0784336, 0.079223745), float3(0.042328242, 0.8784686, 0.07916613),
                        float3(0.042375655, 0.0784336, 0.87914297), c);
    v = clamp(log2(max(v, 1e-10)), AGX_MIN_EV, AGX_MAX_EV);
    v = (v - AGX_MIN_EV) / (AGX_MAX_EV - AGX_MIN_EV);
    v = float3(agx_contrast(v.x), agx_contrast(v.y), agx_contrast(v.z));
    v = mul_rows(float3(1.196879, -0.09802088, -0.09902974), float3(-0.05289685, 1.1519031, -0.09896118),
                 float3(-0.052971635, -0.09804345, 1.1510737), v);
    return min(pow(max(v, 0.0), 2.2), 1.0);
}

float3 aces(float3 x) {
    x = max(x, 0.0);
    return (x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14);
}

// Hable's curve with the GDC 2010 constants; 0 at 0.
float3 hable(float3 x) {
    const float A = 0.22, B = 0.30, C = 0.10, D = 0.20, E = 0.01, F = 0.30;
    return (x * (A * x + C * B) + D * E) / (x * (A * x + B) + D * F) - E / F;
}

// The filmic curve under exposure bias 2 on the colour and white point `white` (clamped on the CPU).
float3 filmic(float3 c, float white) {
    const float bias = 2.0;
    return hable(bias * max(c, 0.0)) / hable(float3(bias * white)).x;
}

// Mode bits beside the tonemapper (M21 21.86, after-tonemapping post-process materials): write the
// display colour sRGB-encoded (their input); read encoded colour and show it (their output).
static const uint MODE_ENCODED = 0x100;
static const uint MODE_DECODE = 0x200;

// `d` as written: encoded when `mode` asks.
float4 shown(float4 d, uint mode) {
    return (mode & MODE_ENCODED) != 0 ? float4(grade_srgb_encode(d.rgb), d.a) : d;
}

// IEEE half bits `h` as a float, in 32-bit integer and float ops only: `f16tof32` makes slangc
// declare the Int16 and Float16 SPIR-V capabilities, which the Vulkan device doesn't enable.
float half_bits_to_float(uint h) {
    uint e = (h >> 10) & 0x1f;
    float m = float(h & 0x3ff);
    float v = e == 0 ? m * exp2(-24.0) : (1.0 + m / 1024.0) * exp2(float(e) - 15.0);
    return (h & 0x8000) != 0 ? -v : v;
}

// The display colour of pre-exposed HDR `c` under tonemapper `mode`.
float4 display(float3 c, uint mode) {
    float white = half_bits_to_float(mode >> 16);
    mode = mode & 0xff;
    float3 mapped = c;
    if (mode == 0) { mapped = agx(c); }
    else if (mode == 1) { mapped = pbr_neutral(c); }
    else if (mode == 2) { mapped = aces(c); }
    else if (mode == 4) { mapped = filmic(c, white); }
    return float4(saturate(mapped), 1.0);
}

[shader("fragment")]
float4 tonemap(VsOut i, uniform TonemapPush push) : SV_Target {
    float3 c = g_textures.tex[push.hdr].Load(int3(int2(i.position.xy), 0)).rgb;
    if ((push.mode & MODE_DECODE) != 0) { return float4(grade_srgb_decode(c), 1.0); }
    return shown(display(c, push.mode), push.mode);
}

// Bloom's composite inputs out of the family's push.
BloomCompositePush bloom_inputs(TonemapPostPush p) {
    BloomCompositePush b = { p.hdr, p.mode, p.buffer, p.offset, p.width, p.height,
                             p.out_width, p.out_height, p.out,
                             p.intensity, p.threshold, p.knee, p.radius, p.inv_levels, p.blend, p.cap, p.whole };
    return b;
}

// The lens settings out of the family's push.
LensSettings lens_inputs(TonemapPostPush p) {
    LensSettings s = { p.vignette, p.ca_intensity, p.ca_start, p.grain_intensity, p.grain_response,
                       p.grain_size, p.frame, p.dirt, p.dirt_intensity };
    return s;
}

[shader("fragment")]
float4 tonemap_post(VsOut i, uniform TonemapPostPush push) : SV_Target {
    uint2 pixel = uint2(i.position.xy);
#if TONEMAP_LENS
    // The HDR input is at output size (bloom's out_* fields are set only with bloom).
    uint2 size;
    g_textures.tex[push.hdr].GetDimensions(size.x, size.y);
    LensSettings lens = lens_inputs(push);
    float3 c = lens.ca_intensity > 0.0 ? lens_chromatic_aberration(lens, push.hdr, pixel, size)
                                       : g_textures.tex[push.hdr].Load(int3(int2(pixel), 0)).rgb;
#else
    float3 c = g_textures.tex[push.hdr].Load(int3(int2(pixel), 0)).rgb;
#endif
#if TONEMAP_BLOOM_VIEW
    c = bloom_glow(bloom_inputs(push), pixel);
#elif TONEMAP_BLOOM
    BloomCompositePush b = bloom_inputs(push);
    float3 glow = bloom_glow(b, pixel);
    c = bloom_mix(b, c, glow);
    // Screen and soft light act on the display values (M21 21.99): the tonemapped glow.
    float3 shown_glow = bloom_on_display(b.blend) ? display(glow * b.intensity, push.mode).rgb : float3(0.0);
#if TONEMAP_LENS
    if (lens.dirt_intensity > 0.0) { c += lens_dirt(lens, glow * b.intensity, pixel, size); }
#endif
#endif
#if TONEMAP_GRADE
    c = grade_hdr(push.grade, c);
#endif
    float4 d = display(c, push.mode);
#if TONEMAP_BLOOM && !TONEMAP_BLOOM_VIEW
    if (bloom_on_display(b.blend)) { d.rgb = bloom_display_blend(b.blend, d.rgb, shown_glow); }
#endif
#if TONEMAP_LUT
    d.rgb = grade_lut(push.grade, d.rgb);
#endif
#if TONEMAP_ADJUST
    d.rgb = grade_display(push.grade, d.rgb);
#endif
#if TONEMAP_LENS
    if (lens.vignette > 0.0) { d.rgb *= lens_vignette(lens.vignette, lens_radius(pixel, size)); }
    if (lens.grain_intensity > 0.0) { d.rgb = lens_grain(lens, d.rgb, pixel); }
#endif
    return shown(d, push.mode);
}

