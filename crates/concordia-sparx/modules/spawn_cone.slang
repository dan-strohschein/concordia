// Places each new particle uniformly inside a cone opening along +Y: the height goes as the cube
// root (volume grows with its cube), the radius at that height as the square root (a uniform disk).
void spawn_cone(in SpawnConeReads r, inout SpawnConeWrites w, SpawnConeParams p, SparxCtx ctx)
{
    float h = p.height * pow(sparx_random(ctx, 0u), 1.0 / 3.0);
    float reach = h * tan(p.angle) * sqrt(sparx_random(ctx, 1u));
    float phi = 6.28318530718 * sparx_random(ctx, 2u);
    w.position = p.apex + float3(reach * cos(phi), h, reach * sin(phi));
}
