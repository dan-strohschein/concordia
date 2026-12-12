// Adds to each new particle's velocity a vector uniform in the box between `low` and `high`, each
// axis drawn on its own.
void init_velocity_box(in InitVelocityBoxReads r, inout InitVelocityBoxWrites w, InitVelocityBoxParams p, SparxCtx ctx)
{
    float3 u = float3(sparx_random(ctx, 0u), sparx_random(ctx, 1u), sparx_random(ctx, 2u));
    w.velocity = r.velocity + lerp(p.low, p.high, u);
}
