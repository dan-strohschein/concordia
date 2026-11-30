// Places each new particle uniformly inside an axis-aligned box of half-size `extent`.
void spawn_box(in SpawnBoxReads r, inout SpawnBoxWrites w, SpawnBoxParams p, SparxCtx ctx)
{
    float3 u = float3(sparx_random(ctx, 0u), sparx_random(ctx, 1u), sparx_random(ctx, 2u));
    w.position = p.center + (2.0 * u - 1.0) * p.extent;
}
