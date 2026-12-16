// Bounces particles off last frame's depth (the `scene_depth` interface): a particle that lies
// behind the depth surface at its pixel, by at most `thickness`, is pushed back onto the surface
// along its normal; if it is still moving in, its normal speed reflects scaled by `restitution`
// and its tangential speed loses `friction`. Particles off screen (or deeper behind a surface
// than `thickness`) don't collide.
// With `kill` set, a particle that touches the surface dies instead (M21 21.53).
// Either way it sets `collided`, so the step's collision events list it (M21 21.56).
void collide_depth(in CollideDepthReads r, inout CollideDepthWrites w, CollideDepthParams p, SparxCtx ctx)
{
    float2 uv;
    float z;
    if (!sparx_depth_project(ctx, r.position, uv, z))
    {
        return;
    }
    uint2 px = sparx_depth_texel(ctx, uv);
    float3 s = sparx_depth_surface(ctx, px);
    float3 ray = r.position - sparx_depth_camera(ctx);
    float len = length(ray);
    if (len <= 0.0)
    {
        return;
    }
    float behind = dot(r.position - s, ray / len);
    if (behind < 0.0 || behind > p.thickness)
    {
        return;
    }
    float3 n = sparx_depth_normal(ctx, px);
    float depth = dot(r.position - s, n);
    if (depth >= 0.0)
    {
        return;
    }
    w.collided = 1u;
    if (p.kill != 0u)
    {
        w.alive = 0u;
        return;
    }
    w.position = r.position - depth * n;
    float vn = dot(r.velocity, n);
    if (vn < 0.0)
    {
        float3 tangent = r.velocity - vn * n;
        w.velocity = tangent * (1.0 - p.friction) - p.restitution * vn * n;
    }
}
