// `game_params`: the instance's effect parameters this frame, as resolved from their defaults,
// `VfxEffect.params` overrides and `Bind("Component/field")` bindings read during extraction.
// Record: the count, then four words per parameter in name order (floats, or integer bits).
static const uint sparx_game_params_slot = SPARX_INTERFACE_SLOT;

// Parameter `index`'s words (zero for an index out of range).
uint4 sparx_game_param_bits(SparxCtx ctx, uint index)
{
    uint* r = sparx_interface(ctx, sparx_game_params_slot);
    if (index >= r[0u])
    {
        return uint4(0u, 0u, 0u, 0u);
    }
    uint at = 1u + 4u * index;
    return uint4(r[at], r[at + 1u], r[at + 2u], r[at + 3u]);
}

// Parameter `index` as floats (`F32` in `x`, `Float2`–`Float4` in the first components).
float4 sparx_game_param(SparxCtx ctx, uint index)
{
    return asfloat(sparx_game_param_bits(ctx, index));
}
