// Bounces particles off the scene's global distance field (the `scene_sdf` interface), on screen
// or off: a particle closer to a surface than `radius` is pushed out along the field's gradient;
// if it is still moving in, its normal speed reflects scaled by `restitution` and its tangential
// speed loses `friction`. Beyond the clipmap nothing collides.
// With `kill` set, a particle that touches the surface dies instead (M21 21.53).
// Either way it sets `collided`, so the step's collision events list it (M21 21.56).
void collide_sdf(in CollideSdfReads r, inout CollideSdfWrites w, CollideSdfParams p, SparxCtx ctx)
{
    float d = sparx_sdf_distance(ctx, r.position);
    if (d >= p.radius)
    {
        return;
    }
    w.collided = 1u;
    if (p.kill != 0u)
    {
        w.alive = 0u;
        return;
    }
    float3 n = sparx_sdf_gradient(ctx, r.position);
    w.position = r.position + (p.radius - d) * n;
    float vn = dot(r.velocity, n);
    if (vn < 0.0)
    {
        float3 tangent = r.velocity - vn * n;
        w.velocity = tangent * (1.0 - p.friction) - p.restitution * vn * n;
    }
}
