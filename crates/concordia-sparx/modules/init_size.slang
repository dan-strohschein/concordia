// Draws each new particle's size between `smallest` and `largest` (one draw, or one per axis when
// `per_axis` is set) and keeps it as `base_size`, which `scale_size` multiplies every tick.
void init_size(in InitSizeReads r, inout InitSizeWrites w, InitSizeParams p, SparxCtx ctx)
{
    float u = sparx_random(ctx, 0u);
    float v = p.per_axis != 0u ? sparx_random(ctx, 1u) : u;
    float2 s = float2(lerp(p.smallest.x, p.largest.x, u), lerp(p.smallest.y, p.largest.y, v));
    w.size = s;
    w.base_size = s;
}
