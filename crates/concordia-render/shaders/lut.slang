// 3D colour LUTs (M16 16.3a): the GPU twin of `concordia_assets::LutData::sample`, which a test
// (`src/lut_check.rs`) keeps it equal to. `lut` is a `tex3d` index uploaded by `Uploads::lut`.
module lut;
import bindless;

// The input range the LUT's first and last entries map from, per channel (`.cube` DOMAIN_MIN/MAX).
public struct LutDomain { public float3 min; public float3 max; };

// Trilinear sample of a `size`³ LUT at `rgb`: each channel mapped through `domain` to 0..1 and
// clamped (NaN reads as the minimum), then onto texel centres so 0 and 1 hit the end entries.
public float3 lut_sample(uint lut, uint size, LutDomain domain, float3 rgb) {
    float3 t = (rgb - domain.min) / (domain.max - domain.min);
    t = select(isnan(t), float3(0.0), saturate(t));
    float n = float(size);
    float3 uvw = (t * (n - 1.0) + 0.5) / n;
    return g_textures.tex3d[lut]
        .SampleLevel(g_textures.samplers[SAMPLER_LINEAR_CLAMP], uvw, 0.0).rgb;
}
