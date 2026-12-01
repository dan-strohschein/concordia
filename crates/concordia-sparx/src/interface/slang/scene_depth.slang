// `scene_depth`: last frame's depth (a 2D texture, depth in `r`) and view-projection. Record:
// texture, width, height, view-projection rows (16), its inverse's rows (16), camera (3).
// Off screen, nothing is known: `sparx_depth_project` returns false there.
static const uint sparx_depth_slot = SPARX_INTERFACE_SLOT;

float4 sparx_depth_row(uint* r, uint at)
{
    return asfloat(uint4(r[at], r[at + 1u], r[at + 2u], r[at + 3u]));
}

float4 sparx_depth_mul(uint* r, uint at, float4 q)
{
    return float4(dot(sparx_depth_row(r, at), q), dot(sparx_depth_row(r, at + 4u), q),
        dot(sparx_depth_row(r, at + 8u), q), dot(sparx_depth_row(r, at + 12u), q));
}

uint2 sparx_depth_size(SparxCtx ctx)
{
    uint* r = sparx_interface(ctx, sparx_depth_slot);
    return uint2(r[1u], r[2u]);
}

float3 sparx_depth_camera(SparxCtx ctx)
{
    uint* r = sparx_interface(ctx, sparx_depth_slot);
    return asfloat(uint3(r[35u], r[36u], r[37u]));
}

// Projects `p`: its texture coordinates (y down) and depth; false behind the camera or off screen.
bool sparx_depth_project(SparxCtx ctx, float3 p, out float2 uv, out float z)
{
    uint* r = sparx_interface(ctx, sparx_depth_slot);
    float4 c = sparx_depth_mul(r, 3u, float4(p, 1.0));
    uv = float2(0.0, 0.0);
    z = 0.0;
    if (c.w <= 0.0)
    {
        return false;
    }
    float3 n = c.xyz / c.w;
    uv = float2(n.x * 0.5 + 0.5, 0.5 - n.y * 0.5);
    z = n.z;
    return all(uv >= float2(0.0, 0.0)) && all(uv < float2(1.0, 1.0));
}

// The texel holding `uv` (clamped to the image).
uint2 sparx_depth_texel(SparxCtx ctx, float2 uv)
{
    uint2 size = sparx_depth_size(ctx);
    return min(uint2(max(uv, float2(0.0, 0.0)) * float2(size)), size - uint2(1u, 1u));
}

// The stored depth of texel `px`.
float sparx_depth_at(SparxCtx ctx, uint2 px)
{
    uint* r = sparx_interface(ctx, sparx_depth_slot);
    return g_textures.tex[r[0u]].Load(int3(int2(px), 0)).r;
}

// The world point at texture coordinates `uv` and depth `z`.
float3 sparx_depth_world(SparxCtx ctx, float2 uv, float z)
{
    uint* r = sparx_interface(ctx, sparx_depth_slot);
    float4 w = sparx_depth_mul(r, 19u, float4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, z, 1.0));
    return w.xyz / w.w;
}

// The world point the depth stores at texel `px`'s centre.
float3 sparx_depth_surface(SparxCtx ctx, uint2 px)
{
    float2 uv = (float2(px) + float2(0.5, 0.5)) / float2(sparx_depth_size(ctx));
    return sparx_depth_world(ctx, uv, sparx_depth_at(ctx, px));
}

// The surface normal at texel `px`, from its neighbours, facing the camera.
float3 sparx_depth_normal(SparxCtx ctx, uint2 px)
{
    uint2 hi = sparx_depth_size(ctx) - uint2(1u, 1u);
    uint2 l = uint2(px.x > 0u ? px.x - 1u : 0u, px.y);
    uint2 rr = uint2(min(px.x + 1u, hi.x), px.y);
    uint2 u = uint2(px.x, px.y > 0u ? px.y - 1u : 0u);
    uint2 d = uint2(px.x, min(px.y + 1u, hi.y));
    float3 dx = sparx_depth_surface(ctx, rr) - sparx_depth_surface(ctx, l);
    float3 dy = sparx_depth_surface(ctx, d) - sparx_depth_surface(ctx, u);
    float3 n = cross(dx, dy);
    float len = length(n);
    if (len <= 0.0)
    {
        return float3(0.0, 1.0, 0.0);
    }
    n = n / len;
    float3 s = sparx_depth_surface(ctx, px);
    return dot(n, sparx_depth_camera(ctx) - s) < 0.0 ? -n : n;
}
