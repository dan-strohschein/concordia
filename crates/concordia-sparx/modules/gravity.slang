// Accelerates every particle by a constant acceleration (explicit Euler).
void gravity(in GravityReads r, inout GravityWrites w, GravityParams p, SparxCtx ctx)
{
    w.velocity = r.velocity + p.acceleration * ctx.dt;
}
