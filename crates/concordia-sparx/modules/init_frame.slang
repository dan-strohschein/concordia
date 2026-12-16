// Gives each new particle a frame drawn uniformly from the flipbook's `frames`.
void init_frame(in InitFrameReads r, inout InitFrameWrites w, InitFrameParams p, SparxCtx ctx)
{
    uint frames = max(p.frames, 1u);
    w.frame = min(uint(floor(sparx_random(ctx, 0u) * float(frames))), frames - 1u);
}
