// Gives each new particle a velocity uniformly distributed over the spherical cap of half-angle
// `angle` around `direction`, at a speed between `slowest` and `fastest`. The cap's frame is the
// prelude's `sparx_basis` (Duff et al., JCGT 2017).
void init_velocity_cone(in InitVelocityConeReads r, inout InitVelocityConeWrites w, InitVelocityConeParams p, SparxCtx ctx)
{
    float len = length(p.direction);
    float3 n = len > 1e-6 ? p.direction / len : float3(0.0, 1.0, 0.0);
    float3 t1;
    float3 t2;
    sparx_basis(n, t1, t2);
    float c = 1.0 - sparx_random(ctx, 0u) * (1.0 - cos(p.angle));
    float sn = sqrt(max(0.0, 1.0 - c * c));
    float phi = 6.28318530718 * sparx_random(ctx, 1u);
    float speed = lerp(p.slowest, p.fastest, sparx_random(ctx, 2u));
    w.velocity = speed * (sn * cos(phi) * t1 + sn * sin(phi) * t2 + c * n);
}
