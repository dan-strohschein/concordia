// Picks each particle's flipbook frame: looping at `rate` frames per second, or once over its life
// when `rate` is 0 (the last frame holds at the end).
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
        w.frame = min(uint(floor(t * float(frames))), frames - 1u);
    }
}
