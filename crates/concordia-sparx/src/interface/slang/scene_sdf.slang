// `scene_sdf`: M9 9.2's global distance field clipmap, through `clipmap.slang`'s own sampling.
// Record: the levels' parameter rows (`clip_level`'s buffer), the level count. Beyond the
// coarsest level the distance is SPARX_SDF_FAR (no surface known).
import clipmap;

static const uint sparx_sdf_slot = SPARX_INTERFACE_SLOT;
static const float SPARX_SDF_FAR = 1.0e9;

float sparx_sdf_distance(SparxCtx ctx, float3 p)
{
    uint* r = sparx_interface(ctx, sparx_sdf_slot);
    return clip_distance_at(r[0u], r[1u], p, SPARX_SDF_FAR);
}

float3 sparx_sdf_gradient(SparxCtx ctx, float3 p)
{
    uint* r = sparx_interface(ctx, sparx_sdf_slot);
    return clip_normal(r[0u], r[1u], p);
}
