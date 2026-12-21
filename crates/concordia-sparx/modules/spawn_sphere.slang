// Places each new particle uniformly inside a sphere (cube-root radius), or on it with `surface`,
// then scales its offset from the centre by `scale` per axis (an ellipsoid).
// The whole sphere draws a random direction with z uniform; a part of it (`coverage` below 1)
// draws its height uniform from the top (+Y) down and its angle over its share of a turn.
void spawn_sphere(in SpawnSphereReads r, inout SpawnSphereWrites w, SpawnSphereParams p, SparxCtx ctx)
{
    float reach = p.surface != 0u ? p.radius : p.radius * pow(sparx_random(ctx, 2u), 1.0 / 3.0);
    if (all(p.coverage >= float2(1.0)))
    {
        float z = 2.0 * sparx_random(ctx, 0u) - 1.0;
        float phi = 6.28318530718 * sparx_random(ctx, 1u);
        float ring = sqrt(max(0.0, 1.0 - z * z));
        w.position = p.center + p.scale * (reach * float3(ring * cos(phi), ring * sin(phi), z));
        return;
    }
    float h = 1.0 - 2.0 * p.coverage.y * sparx_random(ctx, 0u);
    float a = p.coverage.x * sparx_random(ctx, 1u) * 6.28318530718;
    float ring = sqrt(max(0.0, 1.0 - h * h));
    w.position = p.center + p.scale * (reach * float3(cos(a) * ring, h, sin(a) * ring));
}
