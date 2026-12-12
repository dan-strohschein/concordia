// Scales a particle's velocity down to `limit` when it is faster; slower particles are untouched.
void limit_speed(in LimitSpeedReads r, inout LimitSpeedWrites w, LimitSpeedParams p, SparxCtx ctx)
{
    float speed = length(r.velocity);
    float limit = max(p.limit, 0.0);
    if (speed > limit)
    {
        w.velocity = r.velocity * (limit / speed);
    }
}
