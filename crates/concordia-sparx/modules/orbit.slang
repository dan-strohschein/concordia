// Places each particle on the circle round `center` in the plane of `x_axis` and `y_axis`, at
// angle (phase + rate * age) turns, and stops its own motion.
void orbit(in OrbitReads r, inout OrbitWrites w, OrbitParams p, SparxCtx ctx)
{
    float lx = length(p.x_axis);
    float ly = length(p.y_axis);
    float3 x = lx > 1e-6 ? p.x_axis / lx : float3(1.0, 0.0, 0.0);
    float3 y = ly > 1e-6 ? p.y_axis / ly : float3(0.0, 1.0, 0.0);
    float a = (p.phase + p.rate * r.age) * 6.28318530718;
    float3 at = p.center + (cos(a) * x + sin(a) * y) * p.radius;
    w.position = p.follow != 0u ? sparx_transform_point(ctx, at) : at;
    w.velocity = float3(0.0);
}
