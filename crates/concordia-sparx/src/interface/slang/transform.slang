// `transform`: the effect entity's world transform this tick and last tick, and entities passed
// as `Entity` parameters. Record: rows this tick (12), rows last tick (12), dt, count, entities.
static const uint sparx_transform_slot = SPARX_INTERFACE_SLOT;

float3 sparx_transform_apply(uint* r, uint at, float3 p)
{
    float4 q = float4(p, 1.0);
    float4 x = asfloat(uint4(r[at], r[at + 1u], r[at + 2u], r[at + 3u]));
    float4 y = asfloat(uint4(r[at + 4u], r[at + 5u], r[at + 6u], r[at + 7u]));
    float4 z = asfloat(uint4(r[at + 8u], r[at + 9u], r[at + 10u], r[at + 11u]));
    return float3(dot(x, q), dot(y, q), dot(z, q));
}

float3 sparx_transform_origin(uint* r, uint at)
{
    return asfloat(uint3(r[at + 3u], r[at + 7u], r[at + 11u]));
}

float3 sparx_transform_point(SparxCtx ctx, float3 p)
{
    return sparx_transform_apply(sparx_interface(ctx, sparx_transform_slot), 0u, p);
}

float3 sparx_transform_previous_point(SparxCtx ctx, float3 p)
{
    return sparx_transform_apply(sparx_interface(ctx, sparx_transform_slot), 12u, p);
}

// The linear part (rotation and scale) of rows `at` applied to a direction.
float3 sparx_transform_linear(uint* r, uint at, float3 v)
{
    float3 x = asfloat(uint3(r[at], r[at + 1u], r[at + 2u]));
    float3 y = asfloat(uint3(r[at + 4u], r[at + 5u], r[at + 6u]));
    float3 z = asfloat(uint3(r[at + 8u], r[at + 9u], r[at + 10u]));
    return float3(dot(x, v), dot(y, v), dot(z, v));
}

float3 sparx_transform_vector(SparxCtx ctx, float3 v)
{
    return sparx_transform_linear(sparx_interface(ctx, sparx_transform_slot), 0u, v);
}

// The inverse of the linear part (its adjugate over its determinant; zero when singular).
float3 sparx_transform_local_vector(SparxCtx ctx, float3 v)
{
    uint* r = sparx_interface(ctx, sparx_transform_slot);
    float3 c0 = asfloat(uint3(r[0u], r[4u], r[8u]));
    float3 c1 = asfloat(uint3(r[1u], r[5u], r[9u]));
    float3 c2 = asfloat(uint3(r[2u], r[6u], r[10u]));
    float3 i0 = cross(c1, c2);
    float det = dot(c0, i0);
    if (abs(det) <= 1e-12)
    {
        return float3(0.0, 0.0, 0.0);
    }
    return float3(dot(i0, v), dot(cross(c2, c0), v), dot(cross(c0, c1), v)) / det;
}

float3 sparx_transform_position(SparxCtx ctx)
{
    return sparx_transform_origin(sparx_interface(ctx, sparx_transform_slot), 0u);
}

float3 sparx_transform_previous_position(SparxCtx ctx)
{
    return sparx_transform_origin(sparx_interface(ctx, sparx_transform_slot), 12u);
}

float3 sparx_transform_velocity(SparxCtx ctx)
{
    uint* r = sparx_interface(ctx, sparx_transform_slot);
    float dt = asfloat(r[24u]);
    if (dt <= 0.0)
    {
        return float3(0.0, 0.0, 0.0);
    }
    return (sparx_transform_origin(r, 0u) - sparx_transform_origin(r, 12u)) / dt;
}

float3 sparx_transform_entity_position(SparxCtx ctx, uint index)
{
    uint* r = sparx_interface(ctx, sparx_transform_slot);
    if (index >= r[25u])
    {
        return float3(0.0, 0.0, 0.0);
    }
    return sparx_transform_origin(r, 26u + 12u * index);
}
