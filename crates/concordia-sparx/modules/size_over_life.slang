// Blends each particle's size from `start` to `end` over its normalized age.
void size_over_life(in SizeOverLifeReads r, inout SizeOverLifeWrites w, SizeOverLifeParams p, SparxCtx ctx)
{
    float t = saturate(r.age / max(r.lifetime, 1e-6));
    w.size = lerp(p.start, p.end, t);
}
