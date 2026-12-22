// Exponential height fog (M21 21.44, ADR-0459), `concordia_render_types::HeightFog` step for step
// (`opacity_from`, `inscattering`, `sample`): Unreal's Exponential Height Fog with Godot's depth
// mode. Shared by the forward pass (surfaces, the sky and the background) and the path tracer.
module height_fog;

import fog_medium;

// The fog as five rows (`frame.rs`'s `height_fog_rows`):
// a = (density, height falloff, base height, start distance);
// b = (inscattered colour × intensity, exposed; max opacity);
// c = (directional inscattering, exposed; exponent);
// d = (sky affect, mode: 0 off, 1 exponential, 2 depth; depth begin, depth end);
// e = (depth curve, the froxel volume's reach (0: none), ground height, ground density);
// f = (sky-colour blend, the froxel volume's sky affect, 0, 0) (M21 21.99).
public struct HeightFogRows {
    public float4 a;
    public float4 b;
    public float4 c;
    public float4 d;
    public float4 e;
    public float4 f;
};

public bool height_fog_on(HeightFogRows f) { return f.d.y != 0.0; }

// The ground layer's opacity at a point `height` up (M21 21.99): 1 − e^min((y − h)·ρ, 0).
public float height_fog_ground(HeightFogRows f, float height) {
    if (f.e.w == 0.0) { return 0.0; }
    return saturate(1.0 - exp(min((height - f.e.z) * f.e.w, 0.0)));
}

// The fraction hidden at `dist` metres from `eye` along unit `dir` (FOG_SKY: the sky), the fog
// starting at least `start` out: the larger of the distance fog and the ground layer's.
public float height_fog_opacity(HeightFogRows f, float3 eye, float3 dir, float dist, float start) {
    float from = max(start, f.a.w);
    if (dist <= from) { return 0.0; }
    float ground = fog_is_sky(dist) ? 0.0 : height_fog_ground(f, eye.y + dir.y * dist);
    return max(height_fog_distance(f, eye, dir, dist, from), ground);
}

// The distance fog's opacity from `from` out (exponential or depth).
float height_fog_distance(HeightFogRows f, float3 eye, float3 dir, float dist, float from) {
    if (f.d.y == 2.0) {
        float t = saturate((dist - f.d.z) / (f.d.w - f.d.z));
        return min(pow(t, f.e.x) * f.b.w, 1.0);
    }
    FogMedium m = { f.a.x, f.a.y, f.a.z, 0.0 };
    float depth = fog_optical_depth(m, eye + dir * from, dir, dist - from);
    return clamp(1.0 - exp(-depth), 0.0, f.b.w);
}

// The inscattered light along unit `dir`, brightened toward unit `to_sun` (exposed).
public float3 height_fog_color(HeightFogRows f, float3 dir, float3 to_sun) {
    return f.b.rgb + f.c.rgb * pow(max(dot(dir, to_sun), 0.0), f.c.w);
}

// `color` (exposed) at `dist` from `eye` along unit `dir` seen through the fog; `coverage` scales
// the fog's own light (premultiplied blending); `sky_light` the sky's light along `dir` the
// sky-colour blend reaches toward (w 0: none). With the froxel volume on, the fog starts at its
// reach (the volume replaces it nearer, as Unreal's volumetric fog does).
public float3 height_fog_apply(HeightFogRows f, float3 eye, float3 dir, float dist, float3 to_sun, float4 sky_light, float3 color, float coverage) {
    if (!height_fog_on(f)) { return color; }
    float sky = fog_is_sky(dist) ? f.d.x : 1.0;
    float a = height_fog_opacity(f, eye, dir, dist, f.e.y) * sky;
    float3 own = height_fog_color(f, dir, to_sun);
    if (sky_light.w > 0.0 && f.f.x > 0.0) { own = own + (sky_light.rgb - own) * f.f.x; }
    return color * (1.0 - a) + own * (a * coverage);
}
