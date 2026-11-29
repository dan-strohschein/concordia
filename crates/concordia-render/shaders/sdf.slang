// Mesh distance fields on the GPU (M9 9.1b, ADR-0201; `src/gi/photon/sdf_atlas.rs`): a field
// level's record (four uint4 rows: origin and voxel; bricks and table offset; band and the atlas's
// side in bricks; the bounds' max), its brick table, and the 8-bit atlas of 8³-sample bricks (7 cells each, borders
// shared), sampled with hardware trilinear filtering inside one brick. Mirrors `concordia-sdf`.
module sdf;
import bindless;

public static const uint SDF_BRICK = 7;
public static const uint SDF_SIDE = 8;
public static const uint SDF_EMPTY_OUTSIDE = 0xffffffff;
public static const uint SDF_EMPTY_INSIDE = 0xfffffffe;

public struct SdfField {
    public float3 origin; public float voxel;
    public uint3 bricks; public uint table;
    public float band; public uint side;
    public float3 far;
};

// Record `level` of the records buffer `fields`.
public SdfField sdf_field(uint fields, uint level) {
    uint4* r = ((uint4*)g_buffers.ptr[fields]) + level * 4;
    SdfField f;
    f.origin = asfloat(r[0].xyz);
    f.voxel = asfloat(r[0].w);
    f.bricks = r[1].xyz;
    f.table = r[1].w;
    f.band = asfloat(r[2].x);
    f.side = r[2].y;
    f.far = asfloat(r[3].xyz);
    return f;
}

// The signed distance at `p`: trilinear within its brick, ± the band in an empty one, and outside
// the field's bounds the distance to them plus the band (as `MeshSdf::distance_at`).
public float sdf_distance(SdfField f, uint tables, uint atlas, float3 p) {
    float outside = length(max(max(f.origin - p, p - f.far), float3(0.0)));
    if (outside > 0.0) { return outside + f.band; }
    float3 cells = float3(f.bricks * SDF_BRICK);
    float3 g = clamp((p - f.origin) / f.voxel, float3(0.0), cells);
    uint3 cell = uint3(min(floor(g), cells - 1.0));
    uint3 brick = min(cell / SDF_BRICK, f.bricks - 1);
    float3 local = g - float3(brick * SDF_BRICK);
    uint entry = g_buffers.ptr[tables][f.table + brick.x + f.bricks.x * (brick.y + f.bricks.y * brick.z)];
    if (entry == SDF_EMPTY_OUTSIDE) { return f.band; }
    if (entry == SDF_EMPTY_INSIDE) { return -f.band; }
    uint3 slot = uint3(entry % f.side, (entry / f.side) % f.side, entry / (f.side * f.side));
    float3 texel = float3(slot * SDF_SIDE) + local + 0.5;
    float3 uvw = texel / float(f.side * SDF_SIDE);
    float t = g_textures.tex3d[atlas].SampleLevel(g_textures.samplers[SAMPLER_LINEAR_CLAMP], uvw, 0.0).r;
    return (t * 2.0 - 1.0) * f.band;
}
