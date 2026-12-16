// Sets each particle's size to its `base_size` times `factor`.
void scale_size(in ScaleSizeReads r, inout ScaleSizeWrites w, ScaleSizeParams p, SparxCtx ctx)
{
    w.size = r.base_size * p.factor;
}
