// The froxel fog volume's passes (M9 9.8a2; `src/fog/volume.rs`), after Wronski (SIGGRAPH 2014)
// and Hillaire (SIGGRAPH 2015). `fog_inject`: per froxel, the light that reaches its centre from
// the sun and the clustered lights, through their shadows (virtual shadow maps or cascades, as the
// forward pass reads them), weighted by the phase function toward the camera. `fog_integrate`: per
// column, front to back, each slice's scattering in closed form (albedo × light × (1 − e^−τ), τ the
// slice's optical depth along the froxel's ray, exact for height fog) and the transmittance so far.
import bindless;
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
        float atten = distance_attenuation(d2, light.position_range.w) * spot_attenuation(dot(-l, light.direction.xyz), light.spot.x, light.spot.y);
        uint slot = asuint(light.spot.z);
        if (slot != 0 && atten > 0.0) { atten *= vsm_local_shadow(frame, slot - 1, x, l, l, px); }
        sum += light.radiance.rgb * atten * fog_phase(m, dot(l, ray));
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
    if (any(frame.light_radiance.rgb > 0.0)) {
        float3 to_sun = -normalize(frame.light_dir.xyz);
        float shadow = frame.vsm.x != 0 ? vsm_sun_shadow(frame, x, to_sun, to_sun, px) : sun_shadow(frame, x, to_sun, to_sun);
        light += frame.light_radiance.rgb * shadow * fog_phase(m, dot(to_sun, ray));
    }
    light += fog_punctual(frame, m, px, x, ray);
    g_storage.tex3d[f.tex.x][id] = float4(light, 0.0);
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
        float through = exp(-tau);
        scattered += transmittance * f.albedo.rgb * light * (1.0 - through);
        transmittance *= through;
        g_storage.tex3d[f.tex.y][uint3(id.xy, s)] = float4(scattered, transmittance);
        near = far;
    }
}
