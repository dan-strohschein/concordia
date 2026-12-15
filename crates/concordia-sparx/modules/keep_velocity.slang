// Keeps each new particle's velocity as `base_velocity` (in world space when `world` is set, as
// the World Spawn glue will place the velocity), which `scale_velocity` scales every tick.
void keep_velocity(in KeepVelocityReads r, inout KeepVelocityWrites w, KeepVelocityParams p, SparxCtx ctx)
{
    w.base_velocity = p.world != 0u ? sparx_transform_vector(ctx, r.velocity) : r.velocity;
}
