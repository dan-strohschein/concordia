// Places each new particle uniformly inside a sphere (random direction, cube-root radius).
void spawn_sphere(in SpawnSphereReads r, inout SpawnSphereWrites w, SpawnSphereParams p, SparxCtx ctx)
{
    float z = 2.0 * sparx_random(ctx, 0u) - 1.0;
    float phi = 6.28318530718 * sparx_random(ctx, 1u);
    float ring = sqrt(max(0.0, 1.0 - z * z));
    float reach = p.radius * pow(sparx_random(ctx, 2u), 1.0 / 3.0);
    w.position = p.center + reach * float3(ring * cos(phi), ring * sin(phi), z);
}
