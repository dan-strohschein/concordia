// Draws each new particle's colour between `low` and `high` (one draw for all four channels) and
// keeps it as `base_color`, which `scale_color` multiplies every tick.
void init_color(in InitColorReads r, inout InitColorWrites w, InitColorParams p, SparxCtx ctx)
{
    float4 c = lerp(p.low, p.high, sparx_random(ctx, 0u));
    w.color = c;
    w.base_color = c;
}
