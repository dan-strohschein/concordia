// Lens effects (M16 16.6; `post/lens.rs`). Mirrors concordia_render_types::lens (the CPU
// reference; a test keeps them equal): chromatic aberration samples the pre-exposed HDR input
// before the operator, lens dirt adds the glow bloom adds through a mask, and the vignette and grain
// act on display values after the LUT.
module lens;

import bindless;

static const float LENS_CA_SCALE = 0.005;
static const float3 LENS_LUMA = float3(0.2126, 0.7152, 0.0722);

// The lens settings the tonemap pass reads (`LensConstants`); an effect at intensity 0 is off.
public struct LensSettings {
    public float vignette; public float ca_intensity; public float ca_start;
    public float grain_intensity; public float grain_response; public uint grain_size;
    public uint frame; public uint dirt; public float dirt_intensity;
};

// The normalised radius of `pixel`'s centre in a `size` image (0 centre, 1 corners).
public float lens_radius(uint2 pixel, uint2 size) {
    return 0.0;
}

// The vignette's factor at normalised radius `r`.
public float lens_vignette(float intensity, float r) {
    return 1.0;
}

// HDR texture `hdr` (`size`) at `pixel` with red and blue at their radial offsets.
public float3 lens_chromatic_aberration(LensSettings s, uint hdr, uint2 pixel, uint2 size) {
    return g_textures.tex[hdr].Load(int3(int2(pixel), 0)).rgb;
}

// Linear display value `d` with grain at `pixel`.
public float3 lens_grain(LensSettings s, float3 d, uint2 pixel) {
    return d;
}

// The dirt light for `glow` (the glow bloom adds) at `pixel` of a `size` frame.
public float3 lens_dirt(LensSettings s, float3 glow, uint2 pixel, uint2 size) {
    return float3(0.0);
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
