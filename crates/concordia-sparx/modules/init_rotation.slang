// Gives each new particle a rotation drawn uniformly between `smallest` and `largest`, wrapped
// into [0, 2 pi) as `rotate` keeps it. A random spin is `rotate`'s `rate` as a `Random` argument.
void init_rotation(in InitRotationReads r, inout InitRotationWrites w, InitRotationParams p, SparxCtx ctx)
{
    float a = lerp(p.smallest, p.largest, sparx_random(ctx, 0u));
    w.rotation = a - 6.28318530718 * floor(a / 6.28318530718);
}
