// Adds to each new particle's velocity a speed between `slowest` and `fastest` along the line from
// `origin` through its position; a particle at the origin goes in a uniformly random direction.
void init_velocity_from_point(in InitVelocityFromPointReads r, inout InitVelocityFromPointWrites w, InitVelocityFromPointParams p, SparxCtx ctx)
{
    float3 away = r.position - p.origin;
    float d = length(away);
    float z = 2.0 * sparx_random(ctx, 0u) - 1.0;
    float phi = 6.28318530718 * sparx_random(ctx, 1u);
    float ring = sqrt(max(0.0, 1.0 - z * z));
    float3 dir = d > 1e-5 ? away / d : float3(ring * cos(phi), ring * sin(phi), z);
    w.velocity = r.velocity + lerp(p.slowest, p.fastest, sparx_random(ctx, 2u)) * dir;
}
