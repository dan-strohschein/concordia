// Picks each particle's flipbook frame: looping at `rate` frames per second, or `passes` times over
// its own life when `rate` is 0 (up to one pass the last frame holds; more loop).
void flipbook_frame(in FlipbookFrameReads r, inout FlipbookFrameWrites w, FlipbookFrameParams p, SparxCtx ctx)
{
    uint frames = max(p.frames, 1u);
    if (p.rate > 0.0)
    {
        w.frame = uint(floor(r.age * p.rate)) % frames;
    }
    else
    {
        float t = saturate(r.age / max(r.lifetime, 1e-6));
        uint f = uint(floor(t * p.passes * float(frames)));
        w.frame = p.passes > 1.0 ? f % frames : min(f, frames - 1u);
    }
}
