// The screen tracer (M9 9.5c; `src/gi/photon/tracer.rs`): each pending ray marched through the
// camera's depth in screen space, 64 steps along its (clipped) segment; a hit where the ray passes
// behind the depth by no more than the thickness, refined by bisection to where it crosses; lit
// like any hit. Rays that leave the screen, start behind the camera or pass
// behind nothing stay pending for the next tracer. The view's rows: world → clip (4), clip →
// world (4), then size, depth texture and thickness.
import bindless;
import dispatch;
import trace;

struct ScreenPush { TracePush trace; uint view; };

float4 to_clip(float4* v, float3 p) {
    float4 q = float4(p, 1.0);
    return float4(dot(v[0], q), dot(v[1], q), dot(v[2], q), dot(v[3], q));
}

float3 to_world(float4* v, float3 ndc) {
    float4 q = float4(ndc, 1.0);
    float4 h = float4(dot(v[4], q), dot(v[5], q), dot(v[6], q), dot(v[7], q));
    return h.xyz / h.w;
}

// The depth buffer at `ndc.xy` (false off screen), and the pixel.
bool scene_depth(float4* v, float2 ndc, out float z, out int2 px) {
    uint4 info = asuint(v[8]);
    z = 0.0;
    px = int2(0);
    if (any(abs(ndc) > 1.0)) { return false; }
    float2 uv = float2(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    px = int2(min(uint2(uv * float2(info.xy)), info.xy - 1));
    z = g_textures.tex[info.z].Load(int3(px, 0)).r;
    return true;
}

[shader("compute")]
[numthreads(64, 1, 1)]
void trace_screen(uint3 dtid : SV_DispatchThreadID, uniform ScreenPush push) {
    uint idx = dispatch_index(dtid, 64);
    TracePush tp = push.trace;
    if (idx >= tp.count || push.view == 0xffffffffu) return;
    float4* hits = trace_hits(tp);
    if (hits[idx].w != TRACE_PENDING) return;
    float4* v = (float4*)g_buffers.ptr[push.view];
    float thickness = asfloat(asuint(v[8]).w);
    float4* r = trace_ray(tp, idx);
    float3 d = normalize(r[1].xyz);
    float3 o = r[0].xyz + d * r[0].w;
    float len = r[1].w - r[0].w;
    float4 c0 = to_clip(v, o);
    if (c0.w <= 1e-3) return;
    float4 c1 = to_clip(v, o + d * len);
    // Keep the segment in front of the camera (clip coordinates are linear along it).
    if (c1.w <= 1e-3) {
        len *= (c0.w - 1e-3) / (c0.w - c1.w);
        c1 = to_clip(v, o + d * len);
    }
    const uint STEPS = 64;
    float s_prev = 0.0;
    for (uint i = 1; i <= STEPS; i++) {
        float s = float(i) / float(STEPS);
        float4 c = lerp(c0, c1, s);
        float3 ndc = c.xyz / c.w;
        float z;
        int2 px;
        if (!scene_depth(v, ndc.xy, z, px)) return;
        // Reverse-Z: the ray is behind the surface when its depth is below the buffer's.
        if (z > 0.0 && ndc.z < z) {
            float3 surface = to_world(v, float3(ndc.xy, z));
            float3 at = o + d * (s * len);
            if (distance(surface, at) > thickness + len / float(STEPS)) { s_prev = s; continue; }
            float lo = s_prev;
            float hi = s;
            for (uint k = 0; k < 6; k++) {
                float mid = 0.5 * (lo + hi);
                float4 cm = lerp(c0, c1, mid);
                float3 nm = cm.xyz / cm.w;
                float zm;
                int2 pm;
                bool behind = scene_depth(v, nm.xy, zm, pm) && zm > 0.0 && nm.z < zm;
                if (behind) { hi = mid; } else { lo = mid; }
            }
            // Where the ray crosses behind the depth (on the ray, not the pixel's own point).
            float t = hi * len;
            hits[idx] = trace_hit(tp, o + d * t, r[0].w + t);
            return;
        }
        s_prev = s;
    }
}
