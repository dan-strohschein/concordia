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
