// Adds `factor` times the emitter's velocity (from the `transform` interface: this tick's and
// last tick's transforms) to each new particle, in the emitter's space like every spawn module.
void inherit_velocity(in InheritVelocityReads r, inout InheritVelocityWrites w, InheritVelocityParams p, SparxCtx ctx)
{
    w.velocity = r.velocity + p.factor * sparx_transform_local_vector(ctx, sparx_transform_velocity(ctx));
}
