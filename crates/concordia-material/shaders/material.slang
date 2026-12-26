// The slab BSDF and the closure-program combinators: the GPU mirror of `concordia-material`
// (`bsdf.rs`, `film.rs`, `program.rs`), line for line. Shared by the renderer's `forward.slang`
// and the GPU path tracer (M4 4.1b). No renderer types: callers fill `Closure`s (textures applied)
// and provide the albedo tables through `IAlbedoTables`.

static const float PI = 3.14159265;
static const float TAU = 6.28318531;
static const uint FEATURE_HAZE = 1;
static const uint FEATURE_FUZZ = 2;
static const uint FEATURE_SUBSURFACE = 4;
static const uint FEATURE_THIN_FILM = 8;
// A custom-lit slab (M21 21.16): rows 4–6 hold its light model (`rows::light_words`).
static const uint FEATURE_LIGHT = 16;
// Mean free path (metres) at which the subsurface wrap reaches one half (`SSS_SCALE`).
static const float SSS_SCALE = 0.01;

float max3(float3 c) { return max(c.x, max(c.y, c.z)); }

// The light being evaluated's specular share (M21 21.78: Unreal's Specular Scale, Godot's
// `light_specular`): `eval_slab` scales its GGX lobes by it. Callers that light per light set it
// around each light; 1 otherwise.
static float g_specular_scale = 1.0;

// The albedo tables (`dfg`): the direct lobe's (A, B) and the sheen albedo at (N·V, roughness).
interface IAlbedoTables {
    float2 direct_albedo(float nov, float roughness);
    float sheen_albedo(float nov, float roughness);
};

// ---- One slab, its textures applied by the caller (the CPU reference takes factors only).
struct Closure {
    float3 base; float alpha;
    float3 emissive; float metallic;
    float3 transmittance; float specular;
    float roughness; float occlusion; uint features;
    float haze_roughness; float haze_weight; float film_thickness; float film_ior;
    float3 fuzz; float fuzz_roughness;
    float3 mfp;
    float3 n;
    // View-only terms, computed once per pixel: |N·V| + 1e-5, the diffuse share 1 − E_spec(N·V),
    // the sheen albedo at N·V, the transmittance toward the view and each GGX lobe's
    // multiple-scattering gain (M21 21.130).
    float nov; float3 diffuse_weight; float sheen_e; float3 tv; float3 spec_gain; float3 haze_gain;
    // Light-independent factors: F0, the GGX alphas, and diffuse albedo × its share / π.
    float3 f0; float a; float haze_a; float3 diffuse;
};

bool has(Closure c, uint feature) { return (c.features & feature) != 0; }

// ---- The slab BSDF (`bsdf.rs`).
float alpha_of(float roughness) { float r = clamp(roughness, 0.045, 1.0); return r * r; }

float3 f0_of(Closure c) { return lerp(float3(0.08 * c.specular), c.base, c.metallic); }

float d_ggx(float noh, float a) {
    float a2 = a * a;
    float f = noh * noh * (a2 - 1.0) + 1.0;
    return a2 / (PI * f * f);
}

float v_smith(float nov, float nol, float a) {
    float a2 = a * a;
    float gv = nol * sqrt(nov * nov * (1.0 - a2) + a2);
    float gl = nov * sqrt(nol * nol * (1.0 - a2) + a2);
    return 0.5 / max(gv + gl, 1e-5);
}

// Unpolarized Airy reflectance: air → film (n1, d nm) → base (n2), at lambda nm (`film.rs`).
float airy(float cos0, float n1, float n2, float d, float lambda) {
    float sin0 = sqrt(max(1.0 - cos0 * cos0, 0.0));
    float cos1 = sqrt(max(1.0 - (sin0 / n1) * (sin0 / n1), 0.0));
    float cos2 = sqrt(max(1.0 - (sin0 / n2) * (sin0 / n2), 0.0));
    float r01s = (cos0 - n1 * cos1) / (cos0 + n1 * cos1);
    float r01p = (n1 * cos0 - cos1) / (n1 * cos0 + cos1);
    float r12s = (n1 * cos1 - n2 * cos2) / (n1 * cos1 + n2 * cos2);
    float r12p = (n2 * cos1 - n1 * cos2) / (n2 * cos1 + n1 * cos2);
    float phase = cos(4.0 * PI * n1 * d * cos1 / lambda);
    float rs = (r01s * r01s + r12s * r12s + 2.0 * r01s * r12s * phase) / (1.0 + r01s * r01s * r12s * r12s + 2.0 * r01s * r12s * phase);
    float rp = (r01p * r01p + r12p * r12p + 2.0 * r01p * r12p * phase) / (1.0 + r01p * r01p * r12p * r12p + 2.0 * r01p * r12p * phase);
    return saturate(0.5 * (rs + rp));
}

// Thin-film reflectance at 630, 532 and 465 nm over a base whose IOR comes from F0.
float3 thin_film(float3 f0, float cos_theta, float thickness, float ior) {
    float c = saturate(cos_theta);
    float n1 = max(ior, 1.0);
    float d = max(thickness, 0.0);
    float3 s = min(sqrt(saturate(f0)), 0.99);
    float3 n2 = (1.0 + s) / (1.0 - s);
    return float3(airy(c, n1, n2.x, d, 630.0), airy(c, n1, n2.y, d, 532.0), airy(c, n1, n2.z, d, 465.0));
}

float3 fresnel(Closure c, float voh) {
    float3 f0 = c.f0;
    if (has(c, FEATURE_THIN_FILM)) { return thin_film(f0, voh, c.film_thickness, c.film_ior); }
    return f0 + (1.0 - f0) * pow(1.0 - voh, 5.0);
}

// Multiple-scattering energy compensation of a GGX lobe with single-scatter albedo (A, B):
// 1 + F0 (1 / (A + B) − 1) (Turquin 2019; `dfg::multiscatter_gain`).
float3 multiscatter_gain(float3 f0, float2 ab) { return 1.0 + f0 * (1.0 / max(ab.x + ab.y, 1e-3) - 1.0); }

// The closure's reflectance at cosine mu: F0, or its thin film's reflectance (`effective_f0`).
float3 effective_f0(Closure c, float mu) {
    if (has(c, FEATURE_THIN_FILM)) { return thin_film(c.f0, mu, c.film_thickness, c.film_ior); }
    return c.f0;
}

// Directional albedo of the slab's specular lobes at cosine mu (the direct-lobe table, with the
// multiple-scattering gain).
float3 specular_energy<T : IAlbedoTables>(T tables, Closure c, float mu) {
    float3 f0 = effective_f0(c, mu);
    float2 ab = tables.direct_albedo(mu, c.roughness);
    float3 e = (f0 * ab.x + ab.y) * multiscatter_gain(f0, ab);
    if (has(c, FEATURE_HAZE)) {
        float2 hz = tables.direct_albedo(mu, c.haze_roughness);
        e = lerp(e, (f0 * hz.x + hz.y) * multiscatter_gain(f0, hz), c.haze_weight);
    }
    return e;
}

// Energy-conserving wrapped diffuse per channel: max(cos + w, 0) / (1 + w)², w = mfp / (mfp + scale).
float3 wrap(float cos_l, float3 mfp) {
    float3 m = max(mfp, 0.0);
    float3 w = m / (m + SSS_SCALE);
    return max(cos_l + w, 0.0) / ((1.0 + w) * (1.0 + w));
}

// Estevez–Kulla Λ for the sheen visibility.
float sheen_lambda(float cos_theta, float a) {
    float t = (1.0 - a) * (1.0 - a);
    float p0 = lerp(21.5473, 25.3245, t);
    float p1 = lerp(3.82987, 3.32435, t);
    float p2 = lerp(0.19823, 0.16801, t);
    float p3 = lerp(-1.97760, -1.27393, t);
    float p4 = lerp(-4.32054, -4.85967, t);
    float l_half = p0 / (1.0 + p1 * pow(0.5, p2)) + p3 * 0.5 + p4;
    float x = cos_theta < 0.5 ? cos_theta : 1.0 - cos_theta;
    float l = p0 / (1.0 + p1 * pow(x, p2)) + p3 * x + p4;
    return cos_theta < 0.5 ? exp(l) : exp(2.0 * l_half - l);
}

// The Charlie sheen lobe × N·L.
float sheen_lobe(float nov, float nol, float noh, float roughness) {
    if (nol <= 0.0 || nov <= 0.0) { return 0.0; }
    nov = min(nov, 1.0);
    nol = min(nol, 1.0);
    float a = alpha_of(roughness);
    float d = (2.0 + 1.0 / a) * pow(max(1.0 - noh * noh, 0.0), 0.5 / a) / TAU;
    return d / (4.0 * nov * (1.0 + sheen_lambda(nov, a) + sheen_lambda(nol, a)));
}

// One GGX lobe (Schlick) × N·L of a slab without optional features (`bsdf::specular_lobe`).
float3 plain_specular(Closure c, float3 v, float3 l) {
    float3 h = normalize(v + l);
    float nol = max(dot(c.n, l), 0.0);
    float noh = saturate(dot(c.n, h));
    float voh = saturate(dot(v, h));
    float3 f = c.f0 + (1.0 - c.f0) * pow(1.0 - voh, 5.0);
    return f * c.spec_gain * (d_ggx(noh, c.a) * v_smith(c.nov, nol, c.a)) * nol;
}

// `eval_slab` for a slab without optional features: one GGX lobe (Schlick) and diffuse.
float3 eval_plain(Closure c, float3 v, float3 l) {
    return plain_specular(c, v, l) * g_specular_scale + c.diffuse * max(dot(c.n, l), 0.0);
}

// BSDF × N·L of one closure for view v and light l (`eval_slab`).
float3 eval_slab(Closure c, float3 v, float3 l) {
    if (c.features == 0 && dot(v + l, v + l) > 0.0) { return eval_plain(c, v, l); }
    float3 n = c.n;
    float3 vl = v + l;
    float3 h = dot(vl, vl) > 0.0 ? normalize(vl) : float3(0.0);
    float nov = c.nov;
    float nol_raw = dot(n, l);
    float nol = max(nol_raw, 0.0);
    float noh = saturate(dot(n, h));
    float voh = saturate(dot(v, h));
    // Below the horizon the lobe is multiplied by N·L = 0 (no branch; every factor is finite).
    float3 lobe = d_ggx(noh, c.a) * v_smith(nov, nol, c.a) * c.spec_gain;
    if (has(c, FEATURE_HAZE)) {
        lobe = (1.0 - c.haze_weight) * lobe + c.haze_weight * d_ggx(noh, c.haze_a) * v_smith(nov, nol, c.haze_a) * c.haze_gain;
    }
    float3 specular = fresnel(c, voh) * lobe * nol * g_specular_scale;
    float3 term = float3(nol);
    if (has(c, FEATURE_SUBSURFACE)) { term = wrap(nol_raw, c.mfp); }
    float3 diffuse = c.diffuse * term;
    float3 result = specular + diffuse;
    if (has(c, FEATURE_FUZZ)) {
        float e = c.sheen_e;
        float3 sheen = c.fuzz * sheen_lobe(nov, nol, noh, c.fuzz_roughness) / max(e, 1.0);
        result = sheen + (1.0 - max3(c.fuzz) * min(e, 1.0)) * result;
    }
    return result;
}

// Light passing through a closure toward a direction at cosine `cos_theta` (`slab_transmittance`).
float3 transmittance<T : IAlbedoTables>(T tables, Closure c, float cos_theta) {
    float mu = clamp(abs(cos_theta), 1e-4, 1.0);
    float3 medium = pow(saturate(c.transmittance), 1.0 / mu);
    float sheen = 1.0;
    if (has(c, FEATURE_FUZZ)) { sheen = 1.0 - max3(c.fuzz) * min(tables.sheen_albedo(mu, c.fuzz_roughness), 1.0); }
    return saturate((1.0 - specular_energy(tables, c, mu)) * medium * sheen);
}

// What a blended surface of unlit `color` and coverage `alpha` lets a shadow ray through (M10
// 10.3, `blended_transmittance`): its hue (colour over its brightest channel; white when black)
// × (1 − alpha).
float3 blended_transmittance(float3 color, float alpha) {
    float top = max3(color);
    float3 hue = top > 0.0 ? color / top : float3(1.0);
    return hue * (isnan(alpha) ? 0.0 : saturate(1.0 - alpha));
}

// Diffuse albedo seen head-on: the medium's share of a dielectric, or a metal's base color.
float3 albedo_of(Closure c) { return c.base * lerp(1.0 - c.transmittance, float3(1.0), c.metallic); }

// ---- The closure program (`program.rs`): postfix ops over a stack of entries.
struct Entry { float3 color; float3 emissive; float alpha; float3 tv; float3 tl; };

Entry nothing() {
    Entry e;
    e.color = float3(0.0);
    e.emissive = float3(0.0);
    e.alpha = 0.0;
    e.tv = float3(1.0);
    e.tl = float3(1.0);
    return e;
}

Entry layer(Entry top, Entry bottom) {
    Entry e;
    e.color = top.color + top.tv * top.tl * bottom.color;
    e.emissive = top.emissive + top.tv * bottom.emissive;
    e.alpha = 1.0 - (1.0 - top.alpha) * (1.0 - bottom.alpha);
    e.tv = top.tv * bottom.tv;
    e.tl = top.tl * bottom.tl;
    return e;
}

Entry mix_entries(Entry a, Entry b, float t) {
    Entry e;
    e.color = lerp(a.color, b.color, t);
    e.emissive = lerp(a.emissive, b.emissive, t);
    e.alpha = a.alpha + (b.alpha - a.alpha) * t;
    e.tv = lerp(a.tv, b.tv, t);
    e.tl = lerp(a.tl, b.tl, t);
    return e;
}

Entry cover(Entry x, float coverage) { return mix_entries(nothing(), x, coverage); }

// ---- A closure from its slab's rows (`rows.rs`): the factors alone; callers multiply in their
// texture samples, then call `finish_closure`.
Closure closure_factors(uint4* r, uint features) {
    Closure c = {};
    float4 base = asfloat(r[0]);
    c.base = base.rgb;
    c.alpha = base.a;
    c.emissive = asfloat(r[1].xyz);
    c.metallic = asfloat(r[1].w);
    c.transmittance = asfloat(r[2].xyz);
    c.specular = asfloat(r[2].w);
    c.roughness = asfloat(r[3].x);
    c.occlusion = 1.0;
    c.features = features;
    float4 haze_film = asfloat(r[4]);
    c.haze_roughness = haze_film.x;
    c.haze_weight = haze_film.y;
    c.film_thickness = haze_film.z;
    c.film_ior = haze_film.w;
    float4 fuzz = asfloat(r[5]);
    c.fuzz = fuzz.rgb;
    c.fuzz_roughness = fuzz.w;
    c.mfp = asfloat(r[6].xyz);
    return c;
}

// Sampled texels applied to a slab's factors (`MaterialProgram::textured`): base × rgb, alpha ×
// a, emission × rgb, metallic × b and roughness × g (saturated). Callers pass 1 for no texture.
void apply_texels(inout Closure c, float4 base, float4 emissive, float4 mr) {
    c.base *= base.rgb;
    c.alpha *= base.a;
    c.emissive *= emissive.rgb;
    c.metallic = saturate(c.metallic * mr.b);
    c.roughness = saturate(c.roughness * mr.g);
}

// ---- Shader-graph drives (ADR-0386): field codes (`rows::DRIVE_FIELDS`) and a driven slab
// factor, as `MaterialProgram::driven` sets it on the CPU.
static const uint DRIVE_BASE = 0, DRIVE_METALLIC = 1, DRIVE_ROUGHNESS = 2, DRIVE_SPECULAR = 3,
                  DRIVE_OCCLUSION = 4, DRIVE_NORMAL = 5, DRIVE_EMISSIVE = 6, DRIVE_STRENGTH = 7,
                  DRIVE_TRANSMITTANCE = 8, DRIVE_MIX = 9, DRIVE_COVERAGE = 10;

float drive_unit(float x) { return isfinite(x) ? saturate(x) : 0.0; }
float drive_positive(float x) { return isfinite(x) ? max(x, 0.0) : 0.0; }

// Sets closure `c`'s factor `field` (a slab field other than occlusion and normal) from `d`; a
// driven emission (before strength) or strength goes to `e` or `strength` and sets `emission`.
void drive_factor(inout Closure c, uint field, float4 d, inout float3 e, inout float strength, inout bool emission) {
    if (field == DRIVE_BASE) {
        c.base = float3(drive_unit(d.x), drive_unit(d.y), drive_unit(d.z));
        c.alpha = drive_unit(d.w);
    } else if (field == DRIVE_METALLIC) {
        c.metallic = drive_unit(d.x);
    } else if (field == DRIVE_ROUGHNESS) {
        c.roughness = drive_unit(d.x);
    } else if (field == DRIVE_SPECULAR) {
        c.specular = drive_unit(d.x);
    } else if (field == DRIVE_EMISSIVE) {
        e = float3(drive_positive(d.x), drive_positive(d.y), drive_positive(d.z));
        emission = true;
    } else if (field == DRIVE_STRENGTH) {
        strength = drive_positive(d.x);
        emission = true;
    } else if (field == DRIVE_TRANSMITTANCE) {
        c.transmittance = float3(drive_unit(d.x), drive_unit(d.y), drive_unit(d.z));
    }
}

// The terms that follow from a closure's values, normal `n` and view `v`: F0, the GGX alphas,
// the diffuse share and albedo, the sheen albedo and (when layered) the transmittance toward v.
void finish_closure<T : IAlbedoTables>(inout Closure c, T tables, float3 n, float3 v, bool layered) {
    c.metallic = saturate(c.metallic);
    c.roughness = saturate(c.roughness);
    c.n = n;
    c.nov = abs(dot(c.n, v)) + 1e-5;
    c.f0 = f0_of(c);
    c.a = alpha_of(c.roughness);
    c.haze_a = alpha_of(c.haze_roughness);
    float mu = min(c.nov, 1.0);
    float3 f0 = effective_f0(c, mu);
    c.spec_gain = multiscatter_gain(f0, tables.direct_albedo(mu, c.roughness));
    c.haze_gain = has(c, FEATURE_HAZE) ? multiscatter_gain(f0, tables.direct_albedo(mu, c.haze_roughness)) : float3(1.0);
    c.diffuse_weight = 1.0 - specular_energy(tables, c, mu);
    c.diffuse = c.diffuse_weight * (1.0 - c.metallic) * c.base * (1.0 - c.transmittance) / PI;
    c.sheen_e = has(c, FEATURE_FUZZ) ? tables.sheen_albedo(c.nov, c.fuzz_roughness) : 0.0;
    c.tv = layered ? transmittance(tables, c, dot(c.n, v)) : float3(1.0);
}

// ---- Texture coordinates (`uv.rs`, M5 5.0): each slot's UV set and KHR_texture_transform, or
// its slab's triplanar projection (Golus's axes and normal blends).
static const uint NO_UV = 0xffffffff;
static const uint TRIPLANAR_ON = 1;
static const uint TRIPLANAR_OBJECT = 2;
static const uint TRIPLANAR_RNM = 4;

// Where a surface point is (`UvPoint`): both UV sets, its position and normal in world and object
// space, and the mesh's vertex colour (white without one).
struct UvPoint { float2 uv0; float2 uv1; float3 world; float3 world_normal; float3 object; float3 object_normal; float4 tangent; float4 color; float4 custom0; float4 custom1; float4 custom2; float4 custom3; };

// A point with one UV set and no object of its own (particles): the set twice, world as object,
// white as its vertex colour.
UvPoint flat_point(float2 uv, float3 world, float3 n) {
    UvPoint p;
    p.color = float4(1.0);
    p.custom0 = float4(0.0);
    p.custom1 = float4(0.0);
    p.custom2 = float4(0.0);
    p.custom3 = float4(0.0);
    p.uv0 = uv;
    p.uv1 = uv;
    p.world = world;
    p.world_normal = n;
    p.object = world;
    p.object_normal = n;
    p.tangent = float4(0.0);
    return p;
}

// A slot's transform (`uv_matrix`, uv' = (m0 · (u, v, 1), m1 · (u, v, 1))) and UV set.
struct SlotUv { float3 m0; float3 m1; uint set; };

// The UV entry at row `entry` of the material at `rows` (`rows.rs`); NO_UV: uv0, untransformed.
SlotUv slot_uv(uint4* rows, uint entry) {
    SlotUv s;
    s.m0 = float3(1.0, 0.0, 0.0);
    s.m1 = float3(0.0, 1.0, 0.0);
    s.set = 0;
    if (entry != NO_UV) {
        uint4 a = rows[entry];
        s.m0 = asfloat(a.xyz);
        s.m1 = asfloat(rows[entry + 1].xyz);
        s.set = a.w;
    }
    return s;
}

// `transform_uv`.
float2 transform_uv(SlotUv s, float2 uv) {
    float3 h = float3(uv, 1.0);
    return float2(dot(s.m0, h), dot(s.m1, h));
}

// A slab's projection (`Triplanar`; row 9 of its rows): TRIPLANAR_* flags (0: UV sets), scale and
// sharpness.
struct Projection { uint flags; float scale; float sharpness; };

Projection projection_of(uint4* r) {
    Projection p;
    p.flags = r[9].y;
    p.scale = asfloat(r[9].z);
    p.sharpness = asfloat(r[9].w);
    return p;
}

// No projection (mix textures read their UV set).
Projection no_projection() {
    Projection p;
    p.flags = 0;
    p.scale = 1.0;
    p.sharpness = 1.0;
    return p;
}

bool projected(Projection pr) { return (pr.flags & TRIPLANAR_ON) != 0; }
float3 projection_position(Projection pr, UvPoint p) { return (pr.flags & TRIPLANAR_OBJECT) != 0 ? p.object : p.world; }
float3 projection_normal(Projection pr, UvPoint p) { return (pr.flags & TRIPLANAR_OBJECT) != 0 ? p.object_normal : p.world_normal; }

// `triplanar_weights`: |n|^sharpness, summing to one (even for a zero normal).
float3 triplanar_weights(float3 n, float sharpness) {
    float3 w = pow(abs(n), float3(max(sharpness, 0.0)));
    float sum = w.x + w.y + w.z;
    return sum > 1e-12 ? w / sum : float3(1.0 / 3.0);
}

// `triplanar_coords`: the X, Y and Z projections (z, y), (x, z) and (x, y) at `scale`.
struct Projected { float2 x; float2 y; float2 z; };
Projected triplanar_coords(float3 p, float scale) {
    float3 q = p * scale;
    Projected o;
    o.x = q.zy;
    o.y = q.xz;
    o.z = q.xy;
    return o;
}

// A texture source: the caller's sampler (the renderer's bindless one, the path tracer's own).
interface ITexels { float4 texel(uint tex, float2 uv); };

// `sample_slot`: texture `tex` (present) at `p` through slot `s`, or blended over the projection.
float4 read_slot<T : ITexels>(T texels, uint tex, SlotUv s, Projection pr, UvPoint p) {
    if (!projected(pr)) { return texels.texel(tex, transform_uv(s, s.set == 1 ? p.uv1 : p.uv0)); }
    float3 w = triplanar_weights(projection_normal(pr, p), pr.sharpness);
    Projected c = triplanar_coords(projection_position(pr, p), pr.scale);
    return texels.texel(tex, transform_uv(s, c.x)) * w.x + texels.texel(tex, transform_uv(s, c.y)) * w.y
         + texels.texel(tex, transform_uv(s, c.z)) * w.z;
}

// Reoriented normal mapping of `detail` onto `base` (`rnm`).
float3 rnm(float3 base, float3 detail) {
    float3 b = base + float3(0.0, 0.0, 1.0);
    float3 d = detail * float3(-1.0, -1.0, 1.0);
    return b * dot(b, d) / b.z - d;
}

float sign_or_one(float c) { return c < 0.0 ? -1.0 : 1.0; }

// `triplanar_normal`: three unpacked tangent-space maps (X, Y, Z) blended with `n` by `w`.
float3 triplanar_normal(float3 n, float3 tx, float3 ty, float3 tz, float3 w, bool reoriented) {
    if (reoriented) {
        float3 a = abs(n);
        tx = rnm(float3(n.z, n.y, a.x), tx);
        ty = rnm(float3(n.x, n.z, a.y), ty);
        tz = rnm(float3(n.x, n.y, a.z), tz);
        tx.z *= sign_or_one(n.x);
        ty.z *= sign_or_one(n.y);
        tz.z *= sign_or_one(n.z);
    } else {
        tx = float3(tx.x + n.z, tx.y + n.y, abs(tx.z) * n.x);
        ty = float3(ty.x + n.x, ty.y + n.z, abs(ty.z) * n.y);
        tz = float3(tz.x + n.x, tz.y + n.y, abs(tz.z) * n.z);
    }
    float3 sum = tx.zyx * w.x + ty.xzy * w.y + tz.xyz * w.z;
    float len = length(sum);
    return len > 0.0 ? sum / len : normalize(n);
}

// ---- Custom lighting (M21 21.16, `light.rs`): a custom-lit slab's response to one light,
// `diffuse × base × (1 − metallic) + specular + rim`, with the light's colour and attenuation in
// each term. Kinds are `rows::LIGHT_DIFFUSE_KINDS` and `LIGHT_SPECULAR_KINDS`.
static const uint LIGHT_LAMBERT = 0, LIGHT_WRAP = 1, LIGHT_TOON = 2, LIGHT_RAMP = 3,
                  LIGHT_FUNCTION = 4, LIGHT_STANDARD = 6, LIGHT_BURLEY = 7;
// Burley's F90 = 0.5 + BURLEY_RETRO × roughness × (L·H)² (`light::BURLEY_RETRO`).
static const float BURLEY_RETRO = 2.0;
static const uint SPEC_GGX = 0, SPEC_TOON = 1, SPEC_FUNCTION = 2;
static const uint LIGHT_RIM = 256;

// A light model from its slab's rows (`rows::light_words`).
struct LightModel {
    uint kinds; float wrap; float bands; float smoothness;
    uint ramp; float size; float highlight; float rim;
    float rim_power; float rim_tint;
};

LightModel light_model_of(uint4* r) {
    LightModel m;
    m.kinds = r[4].x;
    m.wrap = asfloat(r[4].y);
    m.bands = asfloat(r[4].z);
    m.smoothness = asfloat(r[4].w);
    m.ramp = r[5].x;
    m.size = asfloat(r[5].y);
    m.highlight = asfloat(r[5].z);
    m.rim = asfloat(r[5].w);
    m.rim_power = asfloat(r[6].x);
    m.rim_tint = asfloat(r[6].y);
    return m;
}

// Godot's Lambert and Burley take their whole diffuse in ambient, GI and traced bounces, not the
// share the specular leaves (M21 21.131, ADR-0550; `bsdf.rs` `full_diffuse`). Their direct light
// is `custom_light`'s, which doesn't read `c.diffuse`.
void take_full_diffuse(inout Closure c, LightModel m) {
    uint dk = m.kinds & 15u;
    if (has(c, FEATURE_LIGHT) && (dk == LIGHT_LAMBERT || dk == LIGHT_BURLEY)) {
        c.diffuse = (1.0 - c.metallic) * c.base * (1.0 - c.transmittance) / PI;
    }
}

// One light at the point (`LightSample`), with the light function's results when it has one.
struct LightIn { float3 l; float3 color; float atten; float3 fn_diffuse; float3 fn_specular; };

// A ramp texture's linear RGB at `u` (v = 0.5, clamped to its edges), as each caller reads it.
interface IRamp { float3 ramp(uint tex, float u); };

// Hermite smoothstep, a step at `x >= lo` when `hi == lo` (`light::smooth`).
float ls_smooth(float lo, float hi, float x) {
    if (hi == lo) { return x >= lo ? 1.0 : 0.0; }
    float t = saturate((x - lo) / (hi - lo));
    return t * t * (3.0 - 2.0 * t);
}

// `x` in `bands` cel steps, each edge softened over `smoothness` of a band (`toon_bands`).
float toon_bands(float x, float bands, float smoothness) {
    if (!(x > 0.0)) { return 0.0; }
    float b = max(bands, 1.0);
    float q = min(x, 1.0) * b;
    float stepped = floor(q) + ls_smooth(0.0, max(smoothness, 0.0), q - floor(q));
    return min(stepped, b) / b;
}

// A hard highlight where N·H passes 1 − `size` (`toon_highlight`).
float toon_highlight(float noh, float size, float smoothness) {
    float edge = 1.0 - size;
    float w = 0.5 * smoothness * size;
    return ls_smooth(edge - w, edge + w, noh);
}

// Burley's diffuse factor (`light::burley`) for unit `n`, `v` and `l`.
float burley(float roughness, float3 n, float3 v, float3 l) {
    float3 vl = v + l;
    float3 h = dot(vl, vl) > 0.0 ? normalize(vl) : float3(0.0);
    float lh = saturate(dot(l, h));
    float f90 = 0.5 + BURLEY_RETRO * saturate(roughness) * lh * lh;
    float wl = 1.0 + (f90 - 1.0) * pow(1.0 - saturate(dot(n, l)), 5.0);
    float wv = 1.0 + (f90 - 1.0) * pow(1.0 - saturate(abs(dot(n, v)) + 1e-5), 5.0);
    return wl * wv;
}

// Closure `c`'s (finished: `c.n`, `c.f0`, `c.a`, `c.nov` set) response to light `li` seen along
// `v`, under model `m` (`custom_light`).
float3 custom_light<R : IRamp>(R ramps, Closure c, LightModel m, float3 v, LightIn li) {
    float3 n = c.n;
    float atten = max(li.atten, 0.0);
    float nl = dot(n, li.l);
    float x = max(nl, 0.0) * atten;
    uint dk = m.kinds & 15u;
    uint sk = (m.kinds >> 4) & 15u;
    float3 diffuse = float3(0.0);
    if (dk == LIGHT_LAMBERT) { diffuse = li.color * x / PI; }
    else if (dk == LIGHT_WRAP) { diffuse = li.color * (max((nl + m.wrap) / (1.0 + m.wrap), 0.0) * atten) / PI; }
    else if (dk == LIGHT_TOON) { diffuse = li.color * toon_bands(x, m.bands, m.smoothness) / PI; }
    else if (dk == LIGHT_RAMP) { diffuse = li.color * ramps.ramp(m.ramp, x) / PI; }
    else if (dk == LIGHT_FUNCTION) { diffuse = li.fn_diffuse; }
    else if (dk == LIGHT_BURLEY) { diffuse = li.color * (x * burley(c.roughness, n, v, li.l)) / PI; }
    // The closure's own diffuse (M21 21.100), already holding its albedo and energy share.
    float3 standard = dk == LIGHT_STANDARD ? c.diffuse * li.color * x : float3(0.0);
    float3 specular = float3(0.0);
    float3 vl = v + li.l;
    if (sk == SPEC_GGX && dot(vl, vl) > 0.0) { specular = plain_specular(c, v, li.l) * li.color * atten; }
    else if (sk == SPEC_TOON && dot(vl, vl) > 0.0) {
        float lit = nl > 0.0 ? 1.0 : 0.0;
        specular = c.f0 * toon_highlight(dot(n, normalize(vl)), m.size, m.highlight) * lit * li.color * atten;
    }
    else if (sk == SPEC_FUNCTION) { specular = li.fn_specular; }
    float3 rim = float3(0.0);
    // Lit side only, not scaled by N·L (M21 21.103, `light.rs`); power 0 is flat (M21 21.119).
    if ((m.kinds & LIGHT_RIM) != 0 && nl > 0.0) {
        float edge = m.rim_power > 0.0 ? pow(1.0 - saturate(dot(n, v)), m.rim_power) : 1.0;
        rim = lerp(float3(1.0), c.base, m.rim_tint) * li.color * (m.rim * edge * atten / PI);
    }
    return diffuse * c.base * (1.0 - c.metallic) + standard + specular + rim;
}
