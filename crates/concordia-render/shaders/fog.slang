// The froxel fog volume's passes (M9 9.8a2; `src/fog/volume.rs`), after Wronski (SIGGRAPH 2014)
// and Hillaire (SIGGRAPH 2015). `fog_inject`: per froxel, the light that reaches its centre from
// the sun and the clustered lights, through their shadows (virtual shadow maps or cascades, as the
// forward pass reads them), weighted by the phase function toward the camera. `fog_integrate`: per
// column, front to back, each slice's scattering in closed form (albedo × light × (1 − e^−τ), τ the
// slice's optical depth along the froxel's ray, exact for height fog) and the transmittance so far.
// `fog_light` (M9 9.8b1): the lighting volume, per froxel the irradiance GI's radiance cache holds
// facing each axis direction, which `fog_inject` scatters too and translucent surfaces read.
import bindless;
import radiance_cache;
import forward;
import light;
import fog_medium;
import fog_volume;

struct FogPush { uint params; uint frame; uint _a; uint _b; };

// NDC at the centre of froxel column `xy`.
float2 column_ndc(FogVolume* f, uint2 xy) {
    float2 uv = (float2(xy) + 0.5) / float2(f.grid.xy);
    return float2(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
}

// The light the clustered lights bring to `x` through their shadows, weighted by `m`'s phase
// toward a camera looking along `ray` (`punctual` in `forward.slang`, for a point in the air).
float3 fog_punctual(Frame* frame, FogMedium m, float2 px, float3 x, float3 ray) {
    uint c = cluster_of(frame, float4(px, 0.0, 1.0), x);
    uint* counts = (uint*)g_buffers.ptr[frame.buffers.y];
    uint* indices = (uint*)g_buffers.ptr[frame.buffers.z];
    Light* lights = (Light*)g_buffers.ptr[frame.buffers.x];
    uint cap = frame.dims.w;
    float3 sum = float3(0.0);
    for (uint i = 0; i < counts[c]; i++) {
        Light light = lights[indices[c * cap + i]];
        float3 to_light = light.position_range.xyz - x;
        float d2 = dot(to_light, to_light);
        float3 l = to_light * rsqrt(max(d2, 1e-8));
        float atten = distance_attenuation_pow(d2, light.position_range.w, light.spot.w) * spot_attenuation(dot(-l, light.direction.xyz), light.spot.x, light.spot.y);
        uint slot = asuint(light.spot.z);
        if (slot != 0 && atten > 0.0) { atten *= vsm_local_shadow(frame, slot - 1, x, l, l, px); }
        if (slot != 0 && atten > 0.0 && local_layered(frame, slot - 1)) {
            sum += light.radiance.rgb * light.direction.w * atten * fog_phase(m, dot(l, ray)) * vsm_local_through(frame, slot - 1, x, l, l);
        } else {
            sum += light.radiance.rgb * light.direction.w * atten * fog_phase(m, dot(l, ray));
        }
    }
    return sum;
}

[shader("compute")]
[numthreads(8, 8, 1)]
void fog_inject(uint3 id : SV_DispatchThreadID, uniform FogPush push) {
    FogVolume* f = fog_volume(push.params);
    if (any(id >= f.grid.xyz)) return;
    Frame* frame = (Frame*)g_buffers.ptr[push.frame];
    FogMedium m = fog_medium_of(f);
    float2 ndc = column_ndc(f, id.xy);
    float3 from = fog_point(f, ndc, 0.0);
    float3 x = fog_point(f, ndc, fog_depth_at(f, (float(id.z) + 0.5) / float(f.grid.z)));
    float3 ray = normalize(x - from);
    float2 px = (float2(id.xy) + 0.5) / float2(f.grid.xy) * frame.screen.xy;
    float3 light = float3(0.0);
    // The `gi_only` view shows indirect light: the lights' single scattering is left out, as the
    // path tracer's indirect render leaves it out.
    bool direct = frame.debug.x != MODE_GI_ONLY;
    if (direct && any(frame.light_radiance.rgb > 0.0)) {
        float3 to_sun = -normalize(frame.light_dir.xyz);
        float shadow = frame.vsm.x != 0 ? vsm_sun_shadow(frame, x, to_sun, to_sun, px) : sun_shadow(frame, x, to_sun, to_sun);
        // Through the sun's transmittance layer (M10 10.3), as surfaces take it.
        if (frame.layer.x != 0) {
            light += frame.light_radiance.rgb * frame.light_radiance.w * shadow * fog_phase(m, dot(to_sun, ray)) * sun_through(frame, x, to_sun, to_sun);
        } else {
            light += frame.light_radiance.rgb * frame.light_radiance.w * shadow * fog_phase(m, dot(to_sun, ray));
        }
    }
    if (direct) { light += fog_punctual(frame, m, px, x, ray); }
    // The ambient light, scaled by the fog's ambient_scale (albedo.w, M21 21.111).
    if (light_on(f)) { light += light_inscatter(f, id, ray, m.g) * f.albedo.w; }
    g_storage.tex3d[f.tex.x][id] = float4(light, 0.0);
}

[shader("compute")]
[numthreads(8, 8, 1)]
void fog_light(uint3 id : SV_DispatchThreadID, uniform FogPush push) {
    FogVolume* f = fog_volume(push.params);
    if (any(id >= f.grid.xyz) || !light_on(f)) return;
    Frame* frame = (Frame*)g_buffers.ptr[push.frame];
    float3 x = fog_point(f, column_ndc(f, id.xy), fog_depth_at(f, (float(id.z) + 0.5) / float(f.grid.z)));
    float exposure = asfloat(frame.debug.y);
    uint table = f.light.y - 1;
    const float3 axes[6] = { float3(1, 0, 0), float3(-1, 0, 0), float3(0, 1, 0), float3(0, -1, 0), float3(0, 0, 1), float3(0, 0, -1) };
    for (uint k = 0; k < LIGHT_FACES; k++) {
        float4 share;
        float3 e = cache_irradiance(table, x, axes[k], -axes[k], share) * exposure;
        g_storage.tex3d[f.light.x][uint3(id.x + k * f.grid.x, id.y, id.z)] = float4(e, 0.0);
    }
}

[shader("compute")]
[numthreads(8, 8, 1)]
void fog_integrate(uint3 id : SV_DispatchThreadID, uniform FogPush push) {
    FogVolume* f = fog_volume(push.params);
    if (any(id.xy >= f.grid.xy)) return;
    FogMedium m = fog_medium_of(f);
    float2 ndc = column_ndc(f, id.xy);
    float slices = float(f.grid.z);
    float3 scattered = float3(0.0);
    float transmittance = 1.0;
    float3 near = fog_point(f, ndc, 0.0);
    for (uint s = 0; s < f.grid.z; s++) {
        float3 far = fog_point(f, ndc, fog_depth_at(f, (float(s) + 1.0) / slices));
        float len = distance(near, far);
        float tau = len > 0.0 ? fog_optical_depth(m, near, (far - near) / len, len) : 0.0;
        float3 light = g_textures.tex3d[f.tex.x].Load(int4(int3(id.xy, s), 0)).rgb;
        float4 media = media_on(f) ? media_at(f, uint3(id.xy, s)) : float4(0.0);
        float3 emission = media_on(f) ? emission_at(f, uint3(id.xy, s)) : float3(0.0);
        if (media.a != 0.0 || any(emission > 0.0)) {
            // Fog volumes (M21 21.17): their extinction joins the slice's, and each scattering
            // or emitting share of the slice integrates in closed form, (1 − e^−τ) / τ per unit.
            // A negative volume (M21 21.86, Godot's) subtracts: the sums are clamped at zero, and
            // scattering at the extinction left.
            float total = max(tau + media.a * len, 0.0);
            float through = exp(-total);
            float3 scatter = clamp(f.albedo.rgb * tau + media.rgb * len, float3(0.0), float3(total));
            float3 source = scatter * light + emission * len;
            scattered += transmittance * source * (total > 1e-6 ? (1.0 - through) / total : 1.0);
            transmittance *= through;
        } else {
            float through = exp(-tau);
            scattered += transmittance * f.albedo.rgb * light * (1.0 - through);
            transmittance *= through;
        }
        g_storage.tex3d[f.tex.y][uint3(id.xy, s)] = float4(scattered, transmittance);
        near = far;
    }
}

// Clears the fog volumes' media and emission (M21 21.17) before each volume adds its own.
[shader("compute")]
[numthreads(8, 8, 1)]
void fog_media_clear(uint3 id : SV_DispatchThreadID, uniform FogPush push) {
    FogVolume* f = fog_volume(push.params);
    if (any(id >= f.grid.xyz) || !media_on(f)) return;
    g_storage.tex3d[f.tex.z - 1][id] = float4(0.0);
    g_storage.tex3d[f.tex.w][id] = float4(0.0);
}
