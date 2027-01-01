// Light falloff shared by the forward pass and GI's hit shading (M4 4.8b; moved from forward).
module light;
import shadow_near;

// Inverse-square falloff windowed to zero at the range (Karis 2013).
public float distance_attenuation(float d2, float range) {
    float r = d2 / (range * range);
    float w = saturate(1.0 - r * r);
    return w * w / max(d2, 1e-4);
}

// Falloff by distance^-exponent windowed to zero at the range (M21 21.78; 2 is
// `distance_attenuation`, 0 an even brightness out to the window, Godot's attenuation).
public float distance_attenuation_pow(float d2, float range, float exponent) {
    if (exponent == 2.0) { return distance_attenuation(d2, range); }
    float r = d2 / (range * range);
    float w = saturate(1.0 - r * r);
    return w * w * pow(max(d2, 1e-4), -0.5 * exponent);
}

// A spot's cone: saturate(cos · scale + offset)² (points: scale 0, offset 1); a negative scale is
// Godot's eased cone (M21 21.99, `SpotCone::eased`): 1 − t^offset, t = (1 − cos) · −scale.
public float spot_attenuation(float cos_angle, float scale, float offset) {
    if (scale < 0.0) { return 1.0 - pow(saturate((1.0 - cos_angle) * -scale), offset); }
    float a = saturate(cos_angle * scale + offset);
    return a * a;
}

// Light `i` of a GI light buffer (`gi::gpu::light_rows`: position and range; axis; intensity;
// spot scale, offset, the shadows' `ray_near` (0: none) and falloff exponent) at `x` with normal `n`, unshadowed: whether it reaches (in
// range, in front, inside the cone), its irradiance, the unit direction and distance to it,
// whether it casts shadows, and how far from it along `l` things cast none. Probe GI and the surface cache share it (M9 9.4a).
public struct LightSample { public bool reaches; public float3 e; public float3 l; public float dist; public bool shadowed; public float near; };

// Falloff stops rising within `nearest` metres of the light (0: never), for sparse samples that
// would otherwise flicker as they hit or miss the bright surfaces beside it.
public LightSample punctual_sample(float4* lights, uint i, float3 x, float3 n, float nearest) {
    LightSample s;
    s.reaches = false;
    s.e = float3(0.0);
    s.l = float3(0.0, 1.0, 0.0);
    s.dist = 0.0;
    s.shadowed = false;
    s.near = 0.0;
    float4 pr = lights[i * 4];
    float3 to_light = pr.xyz - x;
    float d2 = dot(to_light, to_light);
    if (d2 >= pr.w * pr.w) return s;
    s.l = to_light * rsqrt(max(d2, 1e-8));
    float ndl = dot(n, s.l);
    if (ndl <= 0.0) return s;
    float4 spot = lights[i * 4 + 3];
    float att = distance_attenuation_pow(max(d2, nearest * nearest), pr.w, spot.w) * spot_attenuation(dot(-s.l, lights[i * 4 + 1].xyz), spot.x, spot.y);
    if (att <= 0.0) return s;
    s.reaches = true;
    s.dist = sqrt(d2);
    s.shadowed = spot.z != 0.0;
    s.near = near_reach(spot.z, s.l, lights[i * 4 + 1].xyz);
    s.e = lights[i * 4 + 2].rgb * att * ndl;
    return s;
}
