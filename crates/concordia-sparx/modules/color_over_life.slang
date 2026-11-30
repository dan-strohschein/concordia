// Blends each particle's colour from `start` to `end` over its normalized age.
void color_over_life(in ColorOverLifeReads r, inout ColorOverLifeWrites w, ColorOverLifeParams p, SparxCtx ctx)
{
    float t = saturate(r.age / max(r.lifetime, 1e-6));
    w.color = lerp(p.start, p.end, t);
}
