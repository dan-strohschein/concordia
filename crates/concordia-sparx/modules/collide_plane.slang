// Bounces particles off the plane through `origin` facing `normal`: a particle whose reach
// (`size_reach` of its larger size) is behind it is pushed back onto it, and if it is still moving
// in, its normal speed reflects scaled by `restitution` and its tangential speed loses `friction`.
// With `kill` set, a particle that touches the plane dies instead (M21 21.53).
// Either way it sets `collided`, so the step's collision events list it (M21 21.56).
void collide_plane(in CollidePlaneReads r, inout CollidePlaneWrites w, CollidePlaneParams p, SparxCtx ctx)
{
    float len = length(p.normal);
    float3 n = len > 1e-6 ? p.normal / len : float3(0.0, 1.0, 0.0);
    float depth = dot(r.position - p.origin, n) - p.size_reach * max(r.size.x, r.size.y);
    if (depth < 0.0)
    {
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
}
