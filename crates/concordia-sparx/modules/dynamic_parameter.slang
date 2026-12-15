// Writes `dynamic_param` from `value`; with `life_channels`, x is the rotation and y the share of
// the particle's life gone.
void dynamic_parameter(in DynamicParameterReads r, inout DynamicParameterWrites w, DynamicParameterParams p, SparxCtx ctx)
{
    float4 v = p.value;
    if (p.life_channels != 0u)
    {
        v.x = r.rotation;
        v.y = r.lifetime > 0.0 ? saturate(r.age / r.lifetime) : 0.0;
    }
    w.dynamic_param = v;
}
