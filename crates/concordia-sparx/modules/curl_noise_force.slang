// Curl noise (Bridson, Hourihan and Nordenstam, SIGGRAPH 2007): the flow is the curl of a vector
// potential, so it is divergence-free and particles swirl without bunching up. Each component of
// the potential is two plane waves, sin(a . q + phase) + 0.5 sin(b . q + chi), differentiated
// analytically; q = position * frequency + scroll * emitter age. The push is strength times
// `life_scale`, times the particle's speed with `by_speed` (it steers, starting no motion).
void curl_noise_force(in CurlNoiseForceReads r, inout CurlNoiseForceWrites w, CurlNoiseForceParams p, SparxCtx ctx)
{
    float3 q = r.position * p.frequency + p.scroll * ctx.emitter_age;
    float3 ax = float3(0.0, 1.13, 0.71);
    float3 bx = float3(1.66, 0.0, 2.74);
    float3 ay = float3(0.79, 0.0, 1.21);
    float3 by = float3(2.58, 1.34, 0.0);
    float3 az = float3(1.07, 0.89, 0.0);
    float3 bz = float3(0.0, 2.82, 1.18);
    float3 gx = ax * cos(dot(ax, q)) + 0.5 * bx * cos(dot(bx, q) + 1.7);
    float3 gy = ay * cos(dot(ay, q) + 2.1) + 0.5 * by * cos(dot(by, q) + 0.4);
    float3 gz = az * cos(dot(az, q) + 4.3) + 0.5 * bz * cos(dot(bz, q) + 3.1);
    float3 curl = float3(gz.y - gy.z, gx.z - gz.x, gy.x - gx.y);
    float push = p.strength * p.life_scale * (p.by_speed != 0u ? length(r.velocity) : 1.0);
    w.velocity = r.velocity + push * curl * ctx.dt;
}
