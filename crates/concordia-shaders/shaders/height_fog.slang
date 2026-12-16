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
// e = (depth curve, the froxel volume's reach (0: none), 0, 0).
public struct HeightFogRows {
    public float4 a;
    public float4 b;
    public float4 c;
    public float4 d;
    public float4 e;
};

public bool height_fog_on(HeightFogRows f) { return f.d.y != 0.0; }

// The fraction hidden at `dist` metres from `eye` along unit `dir` (infinite: the sky), the fog
// starting at least `start` out.
public float height_fog_opacity(HeightFogRows f, float3 eye, float3 dir, float dist, float start) {
    float from = max(start, f.a.w);
    if (dist <= from) { return 0.0; }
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
// the fog's own light (premultiplied blending). With the froxel volume on, the fog starts at its
// reach (the volume replaces it nearer, as Unreal's volumetric fog does).
public float3 height_fog_apply(HeightFogRows f, float3 eye, float3 dir, float dist, float3 to_sun, float3 color, float coverage) {
    if (!height_fog_on(f)) { return color; }
    float sky = isinf(dist) ? f.d.x : 1.0;
    float a = height_fog_opacity(f, eye, dir, dist, f.e.y) * sky;
    return color * (1.0 - a) + height_fog_color(f, dir, to_sun) * (a * coverage);
}
