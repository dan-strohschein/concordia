// `curve`: 1D curves and gradients baked to 256-entry float4 LUTs, sampled with linear
// filtering. Record: the curve count, then each LUT's buffer index (the emitter's curves in
// first-use order: `Curve(..)` arguments pass their slot).
static const uint sparx_curve_slot = SPARX_INTERFACE_SLOT;
static const uint SPARX_CURVE_LUT = 256u;

float4 sparx_curve(SparxCtx ctx, uint curve, float t)
{
    uint* r = sparx_interface(ctx, sparx_curve_slot);
    if (curve >= r[0u])
    {
        return float4(0.0, 0.0, 0.0, 0.0);
    }
    float4* lut = (float4*)g_buffers.ptr[r[1u + curve]];
    float x = saturate(t) * float(SPARX_CURVE_LUT - 1u);
    uint i = min(uint(x), SPARX_CURVE_LUT - 2u);
    float f = x - float(i);
    float4 a = lut[i];
    return a + (lut[i + 1u] - a) * f;
}

// A curve over the particle's normalized age (0 while its lifetime is 0).
float4 sparx_curve_at_age(SparxCtx ctx, uint curve, float age, float lifetime)
{
    return sparx_curve(ctx, curve, lifetime > 0.0 ? saturate(age / lifetime) : 0.0);
}
