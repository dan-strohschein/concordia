// Sets each particle's colour to its `base_color` times `factor`.
void scale_color(in ScaleColorReads r, inout ScaleColorWrites w, ScaleColorParams p, SparxCtx ctx)
{
    w.color = r.base_color * p.factor;
}
