// The fog medium (M9 9.8a2), `concordia_render_types::Fog` step for step: extinction falling
// exponentially with height above a base, optical depth along a ray in closed form and its inverse,
// and the Henyey–Greenstein phase function. Shared by the renderer's froxel volume and the path
// tracer, as both renderers share the Rust definition.
module fog_medium;

static const float FOG_MAX_EXPONENT = 80.0;
static const float FOG_STRAIGHT = 1e-4;
// The distance that stands for the sky (M21 21.101): finite, because Metal compiles with fast math,
// where infinities and `isinf` are undefined (the sky went unfogged there).
public static const float FOG_SKY = 1e30;

// Whether `dist` is the sky's (FOG_SKY or more, an infinity included).
public bool fog_is_sky(float dist) { return dist >= FOG_SKY; }

// density = extinction at the base height (per metre); falloff = per metre; base = metres;
// g = Henyey–Greenstein asymmetry.
public struct FogMedium {
    public float density;
    public float falloff;
    public float base;
    public float g;
};

// Extinction per metre at `height`.
public float fog_extinction(FogMedium m, float height) {
    return m.density * exp(clamp(-m.falloff * (height - m.base), -FOG_MAX_EXPONENT, FOG_MAX_EXPONENT));
}

// Optical depth from `origin` along unit `dir` over `dist` (FOG_SKY: to the sky).
public float fog_optical_depth(FogMedium m, float3 origin, float3 dir, float dist) {
    float a = fog_extinction(m, origin.y);
    float b = m.falloff * dir.y;
    if (a <= 0.0 || dist <= 0.0) { return 0.0; }
    if (fog_is_sky(dist)) { return b > 0.0 ? a / b : FOG_SKY; }
    float x = b * dist;
    // -expm1(-x) / b, accurate for small x without an expm1.
    return abs(x) < FOG_STRAIGHT ? a * dist * (1.0 - 0.5 * x) : a * (1.0 - exp(-x)) / b;
}

// The distance along unit `dir` from `origin` where optical depth reaches `depth` (-1: never).
public float fog_distance_for_depth(FogMedium m, float3 origin, float3 dir, float depth) {
    float a = fog_extinction(m, origin.y);
    float b = m.falloff * dir.y;
    if (depth <= 0.0) { return 0.0; }
    if (a <= 0.0) { return -1.0; }
    float q = depth * b / a;
    if (abs(q) < FOG_STRAIGHT) { return depth / a * (1.0 + 0.5 * q); }
    return q < 1.0 ? -log(1.0 - q) / b : -1.0;
}

// The Henyey–Greenstein phase function (per steradian) at `cos_theta` between the light's travel
// and the scattered direction.
public float fog_phase(FogMedium m, float cos_theta) {
    float g = m.g;
    float d = max(1.0 + g * g - 2.0 * g * cos_theta, 1e-6);
    return (1.0 - g * g) / (4.0 * 3.14159265358979 * d * sqrt(d));
}

// The cosine to the axis of a direction drawn with density `fog_phase` from uniform `u` (M9 9.8b1;
// `Fog::sample_phase`, which also turns it about the axis).
public float fog_sample_phase_cos(FogMedium m, float u) {
    float g = m.g;
    if (abs(g) < 1e-3) { return clamp(1.0 - 2.0 * u, -1.0, 1.0); }
    float s = (1.0 - g * g) / (1.0 - g + 2.0 * g * u);
    return clamp((1.0 + g * g - s * s) / (2.0 * g), -1.0, 1.0);
}
