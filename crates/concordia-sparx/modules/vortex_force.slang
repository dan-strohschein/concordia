// Spins particles around the line through `center` along `axis` (right-hand rule), and pulls them
// towards it by `pull`. Particles on the axis feel nothing. With `follow` the line goes through the
// emitter's transform.
void vortex_force(in VortexForceReads r, inout VortexForceWrites w, VortexForceParams p, SparxCtx ctx)
{
    float3 along = p.follow != 0u ? sparx_transform_vector(ctx, p.axis) : p.axis;
    float3 center = p.follow != 0u ? sparx_transform_point(ctx, p.center) : p.center;
    float len = length(along);
    float3 axis = len > 1e-6 ? along / len : float3(0.0, 1.0, 0.0);
    float3 offset = r.position - center;
    float3 radial = offset - axis * dot(offset, axis);
    float d = length(radial);
    float3 accel = float3(0.0, 0.0, 0.0);
    if (d > 1e-6)
    {
        float3 outward = radial / d;
        accel = p.strength * cross(axis, outward) - p.pull * outward;
    }
    w.velocity = r.velocity + accel * ctx.dt;
}
