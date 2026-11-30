// Kills particles inside the box (outside it when `invert` is 1); it never revives one.
void kill_in_box(in KillInBoxReads r, inout KillInBoxWrites w, KillInBoxParams p, SparxCtx ctx)
{
    bool inside = all(abs(r.position - p.center) <= p.extent);
    if (inside != (p.invert != 0u))
    {
        w.alive = 0u;
    }
}
