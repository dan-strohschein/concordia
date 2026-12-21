// Places each new particle uniformly in a ring around `axis` through `center`: uniform over the
// annulus between `inner_radius` and `radius` (the square root of a uniform draw between their
// squares), uniform over the `arc` of a turn (start, end), and uniform over `height` along the
// axis, centred on `center`; the offset from the centre is then scaled by `scale` per axis.
void spawn_ring(in SpawnRingReads r, inout SpawnRingWrites w, SpawnRingParams p, SparxCtx ctx)
{
    float len = length(p.axis);
    float3 n = len > 1e-6 ? p.axis / len : float3(0.0, 0.0, 1.0);
    float3 t1;
    float3 t2;
    sparx_basis(n, t1, t2);
    float inner = min(p.inner_radius, p.radius);
    float reach = sqrt(lerp(inner * inner, p.radius * p.radius, sparx_random(ctx, 0u)));
    float phi = 6.28318530718 * lerp(p.arc.x, p.arc.y, sparx_random(ctx, 1u));
    float along = (sparx_random(ctx, 2u) - 0.5) * p.height;
    w.position = p.center + p.scale * (reach * (cos(phi) * t1 + sin(phi) * t2) + along * n);
}
