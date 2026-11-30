// Slows every particle exponentially; exact for any frame time.
void drag(in DragReads r, inout DragWrites w, DragParams p, SparxCtx ctx)
{
    w.velocity = r.velocity * exp(-p.coefficient * ctx.dt);
}
