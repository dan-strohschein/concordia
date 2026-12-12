// Moves a particle along the line from the pivot through it by `speed * scale * dt`, writing its
// position only, so drag and gravity never act on this motion. Moving inwards stops at the pivot;
// a particle on the pivot stays. With `follow`, the pivot goes through the emitter's transform.
void radial_velocity(in RadialVelocityReads r, inout RadialVelocityWrites w, RadialVelocityParams p, SparxCtx ctx)
{
    float3 pivot = p.follow != 0u ? sparx_transform_point(ctx, p.pivot) : p.pivot;
    float3 away = r.position - pivot;
    float d = length(away);
    if (d <= 1e-6)
    {
        return;
    }
    float step = max(p.speed * p.scale * ctx.dt, -d);
    w.position = r.position + (step / d) * away;
}
