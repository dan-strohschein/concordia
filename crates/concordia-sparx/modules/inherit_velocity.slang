// Adds `factor` times the emitter's velocity (from the `transform` interface: this tick's and
// last tick's transforms) to each new particle.
void inherit_velocity(in InheritVelocityReads r, inout InheritVelocityWrites w, InheritVelocityParams p, SparxCtx ctx)
{
    w.velocity = r.velocity + p.factor * sparx_transform_velocity(ctx);
}
