// Sets each particle's velocity to its `base_velocity` times `factor`.
void scale_velocity(in ScaleVelocityReads r, inout ScaleVelocityWrites w, ScaleVelocityParams p, SparxCtx ctx)
{
    w.velocity = r.base_velocity * p.factor;
}
