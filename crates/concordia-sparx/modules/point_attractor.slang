// Accelerates particles towards `target` by `strength`, fading linearly to nothing at `radius`
// (0: no limit). A particle at the target feels nothing. With `follow` the target goes through
// the emitter's transform.
void point_attractor(in PointAttractorReads r, inout PointAttractorWrites w, PointAttractorParams p, SparxCtx ctx)
{
    float3 target = p.follow != 0u ? sparx_transform_point(ctx, p.target) : p.target;
    float3 to = target - r.position;
    float d = length(to);
    float falloff = p.radius > 0.0 ? saturate(1.0 - d / p.radius) : 1.0;
    float3 accel = d > 1e-6 ? (p.strength * falloff / d) * to : float3(0.0, 0.0, 0.0);
    w.velocity = r.velocity + accel * ctx.dt;
}
