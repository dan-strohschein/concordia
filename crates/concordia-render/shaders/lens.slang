// Lens effects (M16 16.6; `post/lens.rs`). Mirrors concordia_render_types::lens (the CPU
// reference; a test keeps them equal): chromatic aberration samples the pre-exposed HDR input
// before the operator, lens dirt adds the glow bloom adds through a mask, and the vignette and grain
// act on display values after the LUT.
module lens;

import bindless;
import grade;

static const float LENS_CA_SCALE = 0.005;
static const float3 LENS_LUMA = float3(0.2126, 0.7152, 0.0722);

// The lens settings the tonemap pass reads (`LensConstants`); an effect at intensity 0 is off.
public struct LensSettings {
    public float vignette; public float ca_intensity; public float ca_start;
    public float grain_intensity; public float grain_response; public uint grain_size;
    public uint frame; public uint dirt; public float dirt_intensity;
};

// Pixel `pixel`'s centre minus the centre `c` of a `size` image.
float2 lens_offset(uint2 pixel, uint2 size, out float2 c) {
    c = float2(size) * 0.5;
    return float2(pixel) + 0.5 - c;
}

// The normalised radius of `pixel`'s centre in a `size` image (0 centre, 1 corners).
public float lens_radius(uint2 pixel, uint2 size) {
    float2 c;
    float2 d = lens_offset(pixel, size, c);
    return sqrt((d.x * d.x + d.y * d.y) / (c.x * c.x + c.y * c.y));
}

// The vignette's factor at normalised radius `r`.
public float lens_vignette(float intensity, float r) {
    float k = 1.0 + r * r;
    return 1.0 - intensity * (1.0 - 1.0 / (k * k));
}

// Texel `p` of `tex` clamped to its `size`.
float3 lens_texel(uint tex, uint2 size, int2 p) {
    return g_textures.tex[tex].Load(int3(clamp(p, int2(0), int2(size) - 1), 0)).rgb;
}

// `tex` sampled bilinearly at continuous pixel position `p` (texel centres at x + 0.5), clamped
// to the edges; exact arithmetic, no filtering hardware, so it equals the CPU reference.
float3 lens_bilinear(uint tex, uint2 size, float2 p) {
    float2 q = p - 0.5;
    float2 b = floor(q);
    float2 f = q - b;
    int2 i = int2(b);
    float3 a = lens_texel(tex, size, i);
    float3 top = a + (lens_texel(tex, size, i + int2(1, 0)) - a) * f.x;
    float3 c = lens_texel(tex, size, i + int2(0, 1));
    float3 bottom = c + (lens_texel(tex, size, i + int2(1, 1)) - c) * f.x;
    return top + (bottom - top) * f.y;
}

// HDR texture `hdr` (`size`) at `pixel` with red and blue at their radial offsets.
public float3 lens_chromatic_aberration(LensSettings s, uint hdr, uint2 pixel, uint2 size) {
    float2 c;
    float2 d = lens_offset(pixel, size, c);
    float ramp = saturate((lens_radius(pixel, size) - s.ca_start) / max(1.0 - s.ca_start, 1e-6));
    float k = s.ca_intensity * LENS_CA_SCALE * ramp;
    float green = g_textures.tex[hdr].Load(int3(int2(pixel), 0)).g;
    return float3(lens_bilinear(hdr, size, c + d * (1.0 - k)).r, green,
                  lens_bilinear(hdr, size, c + d * (1.0 + k)).b);
}

// The pcg3d hash (Jarzynski & Olano 2020).
uint3 lens_pcg3d(uint3 v) {
    v = v * 1664525u + 1013904223u;
    v.x += v.y * v.z; v.y += v.z * v.x; v.z += v.x * v.y;
    v ^= v >> 16u;
    v.x += v.y * v.z; v.y += v.z * v.x; v.z += v.x * v.y;
    return v;
}

// The grain noise in [-0.5, 0.5) of `pixel` at frame `frame` with cells of `size` pixels.
float lens_noise(uint2 pixel, uint frame, uint size) {
    uint3 h = lens_pcg3d(uint3(pixel / max(size, 1u), frame));
    return float(h.x >> 8u) * (1.0 / 16777216.0) - 0.5;
}

// Linear display value `d` with grain at `pixel`.
public float3 lens_grain(LensSettings s, float3 d, uint2 pixel) {
    float3 e = grade_srgb_encode(d);
    float y = saturate(dot(e, LENS_LUMA));
    float amplitude = s.grain_intensity * (1.0 - s.grain_response * y);
    float n = lens_noise(pixel, s.frame, s.grain_size) * amplitude;
    return grade_srgb_decode(e + n);
}

// The dirt light for `glow` (the glow bloom adds) at `pixel` of a `size` frame.
public float3 lens_dirt(LensSettings s, float3 glow, uint2 pixel, uint2 size) {
    float2 uv = (float2(pixel) + 0.5) / float2(size);
    SamplerState linear_clamp = g_textures.samplers[SAMPLER_LINEAR_CLAMP];
    float3 mask = g_textures.tex[s.dirt].SampleLevel(linear_clamp, uv, 0.0).rgb;
    return glow * mask * s.dirt_intensity;
}

// Test kernel (`post/lens.rs`): per pixel of `hdr`, three float4s into `out`: chromatic
// aberration with the vignette factor in w; grain on the saturated HDR value; the dirt light for a
// glow of the HDR value.
public struct LensCheckPush {
    public uint hdr; public uint out; public uint width; public uint height;
    public float vignette; public float ca_intensity; public float ca_start;
    public float grain_intensity; public float grain_response; public uint grain_size;
    public uint frame; public uint dirt; public float dirt_intensity;
};

[shader("compute")]
[numthreads(8, 8, 1)]
void lens_check(uint3 id : SV_DispatchThreadID, uniform LensCheckPush push) {
    uint2 size = uint2(push.width, push.height);
    if (id.x >= size.x || id.y >= size.y) { return; }
    LensSettings s = { push.vignette, push.ca_intensity, push.ca_start, push.grain_intensity,
                       push.grain_response, push.grain_size, push.frame, push.dirt, push.dirt_intensity };
    uint2 pixel = id.xy;
    float3 hdr = g_textures.tex[push.hdr].Load(int3(int2(pixel), 0)).rgb;
    float4* out = (float4*)g_buffers.ptr[push.out];
    uint at = (pixel.y * size.x + pixel.x) * 3;
    out[at] = float4(lens_chromatic_aberration(s, push.hdr, pixel, size),
                     lens_vignette(s.vignette, lens_radius(pixel, size)));
    out[at + 1] = float4(lens_grain(s, saturate(hdr), pixel), 0.0);
    out[at + 2] = float4(lens_dirt(s, hdr, pixel, size), 0.0);
}
