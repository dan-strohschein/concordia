// Gives each new particle a velocity uniformly distributed over the spherical cap of half-angle
// `angle` around `direction`, at a speed between `slowest` and `fastest`. The cap's frame is the
// branchless orthonormal basis of Duff et al. (JCGT 2017).
void init_velocity_cone(in InitVelocityConeReads r, inout InitVelocityConeWrites w, InitVelocityConeParams p, SparxCtx ctx)
{
    float len = length(p.direction);
    float3 n = len > 1e-6 ? p.direction / len : float3(0.0, 1.0, 0.0);
    float s = n.z >= 0.0 ? 1.0 : -1.0;
    float a = -1.0 / (s + n.z);
    float b = n.x * n.y * a;
    float3 t1 = float3(1.0 + s * n.x * n.x * a, s * b, -s * n.x);
    float3 t2 = float3(b, s + n.y * n.y * a, -n.y);
    float c = 1.0 - sparx_random(ctx, 0u) * (1.0 - cos(p.angle));
    float sn = sqrt(max(0.0, 1.0 - c * c));
    float phi = 6.28318530718 * sparx_random(ctx, 1u);
    float speed = lerp(p.slowest, p.fastest, sparx_random(ctx, 2u));
    w.velocity = speed * (sn * cos(phi) * t1 + sn * sin(phi) * t2 + c * n);
}
