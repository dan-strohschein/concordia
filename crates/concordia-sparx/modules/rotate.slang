// Spins each particle's rotation by `rate`, wrapped into [0, 2 pi) to keep its precision.
void rotate(in RotateReads r, inout RotateWrites w, RotateParams p, SparxCtx ctx)
{
    float a = r.rotation + p.rate * ctx.dt;
    w.rotation = a - 6.28318530718 * floor(a / 6.28318530718);
}
