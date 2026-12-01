// `texture`: 2D texture assets through the bindless table (flipbooks, spawn masks). Record: the
// texture count, then each texture's index (the emitter's `Texture(..)` arguments in first-use
// order; a `Texture` argument passes its slot to a `U32` parameter).
static const uint sparx_texture_slot = SPARX_INTERFACE_SLOT;

// Texture `texture` at `uv`, bilinear, repeating (zero for a slot out of range).
float4 sparx_texture_sample(SparxCtx ctx, uint texture, float2 uv)
{
    uint* r = sparx_interface(ctx, sparx_texture_slot);
    if (texture >= r[0u])
    {
        return float4(0.0, 0.0, 0.0, 0.0);
    }
    return g_textures.tex[r[1u + texture]].SampleLevel(g_textures.samplers[SAMPLER_LINEAR_REPEAT], uv, 0.0);
}
