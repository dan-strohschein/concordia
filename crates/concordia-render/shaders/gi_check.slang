// Test kernel (M9 9.0b5, `src/gi/origin_check.rs`): each probe slot's world cell, as the shaders
// compute it, so the CPU's `probe_at` can be checked against it.
import bindless;
import gi;

struct CheckPush { uint params; uint out; };

[shader("compute")]
[numthreads(64, 1, 1)]
void gi_world_cells(uint3 id : SV_DispatchThreadID, uniform CheckPush push) {
    GiVolume v = gi_volume(push.params);
    if (id.x >= gi_probe_count(v)) return;
    int3 cell = gi_world_cell(v, id.x);
    uint* out = g_buffers.ptr[push.out];
    out[id.x * 4] = asuint(cell.x);
    out[id.x * 4 + 1] = asuint(cell.y);
    out[id.x * 4 + 2] = asuint(cell.z);
    out[id.x * 4 + 3] = 0;
}

// Each texel of every probe's texture tiles, tile by tile: the light, then the distance moments.
[shader("compute")]
[numthreads(64, 1, 1)]
void gi_tiles_held(uint3 id : SV_DispatchThreadID, uniform CheckPush push) {
    GiVolume v = gi_volume(push.params);
    const uint irr = GI_IRR_TILE * GI_IRR_TILE;
    const uint per = irr + GI_DIST_TILE * GI_DIST_TILE;
    uint probe = id.x / per;
    if (probe >= gi_probe_count(v)) return;
    uint k = id.x % per;
    bool light = k < irr;
    uint tile = light ? GI_IRR_TILE : GI_DIST_TILE;
    uint t = light ? k : k - irr;
    uint2 at = gi_tile_at(v, probe, tile) + uint2(t % tile, t / tile);
    ((float4*)g_buffers.ptr[push.out])[id.x] = g_textures.tex[light ? v.irr_tiles : v.dist_tiles].Load(int3(int2(at), 0));
}
