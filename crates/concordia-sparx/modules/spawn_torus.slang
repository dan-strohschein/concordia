// Places each new particle in a torus around `axis` through `center` (Niagara's torus Shape
// Location): an angle uniform over the `arc` of a turn round the ring of `radius`, then a point
// uniform over the tube's circular cross-section of `tube_radius` (the square root of a uniform
// draw for its distance, a uniform angle); the offset from the centre is scaled by `scale`.
void spawn_torus(in SpawnTorusReads r, inout SpawnTorusWrites w, SpawnTorusParams p, SparxCtx ctx)
{
    float len = length(p.axis);
    float3 n = len > 1e-6 ? p.axis / len : float3(0.0, 0.0, 1.0);
    float3 t1;
    float3 t2;
    sparx_basis(n, t1, t2);
    float phi = 6.28318530718 * lerp(p.arc.x, p.arc.y, sparx_random(ctx, 0u));
    float tube = 6.28318530718 * sparx_random(ctx, 1u);
    float reach = p.tube_radius * sqrt(sparx_random(ctx, 2u));
    float3 radial = cos(phi) * t1 + sin(phi) * t2;
    float3 offset = radial * (p.radius + cos(tube) * reach) + n * (sin(tube) * reach);
    w.position = p.center + p.scale * offset;
}
