// Flat indices of a long 1-D dispatch folded by `concordia_rhi::dispatch_rows` into rows (and
// layers) of at most 65535 groups, Vulkan's guaranteed `maxComputeWorkGroupCount` per axis.
module dispatch;

// Groups per row, and rows per layer (`concordia_rhi::MAX_DISPATCH_GROUPS`).
public static const uint DISPATCH_ROW = 65535;

// The flat index of `group` (`SV_GroupID`): `(z · ROW + y) · ROW + x`.
public uint dispatch_group(uint3 group) {
    return (group.z * DISPATCH_ROW + group.y) * DISPATCH_ROW + group.x;
}

// The flat thread index of `id` (`SV_DispatchThreadID`) in groups of `size` × 1 × 1 threads.
public uint dispatch_index(uint3 id, uint size) {
    return (id.z * DISPATCH_ROW + id.y) * DISPATCH_ROW * size + id.x;
}
