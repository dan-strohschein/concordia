// Garments (M8 8.10a): a render mesh follows its simulated cloth, on the GPU. `garment_normals`
// gives each simulation vertex its area-weighted normal, summing its triangles in triangle order
// (`concordia_assets::vertex_normals`); `garment_deform` puts each render vertex on its simulation
// triangle (barycentric weights plus an offset along the triangle's normal), blends its corners'
// normals by the same weights and makes its tangent square to that normal
// (`concordia_assets::Embedding::deform`). No atomics: each thread writes only its own vertex.
import bindless;
import dispatch;

// sim: the simulation positions (float4 each); triangles: three uints each; starts: count + 1
// offsets into faces; faces: each vertex's triangles, ascending (once per corner it is); out: one
// float4 normal per simulation vertex.
struct NormalsPush { uint sim; uint triangles; uint starts; uint faces; uint out; uint count; };

// normals: `garment_normals`' output; corners: one uint triangle per render vertex; weights: one
// float4 per render vertex (three weights, then the offset); tangents: the render mesh's float4
// tangents; positions and out_normals: three floats per render vertex (what `vs` reads);
// out_tangents: a float4 per render vertex.
struct DeformPush {
    uint sim; uint normals; uint triangles; uint corners; uint weights; uint tangents;
    uint positions; uint out_normals; uint out_tangents; uint count;
};

float3 at(uint buffer, uint i) { return ((float4*)g_buffers.ptr[buffer])[i].xyz; }

// `v` over its length, or `fallback` when it has none.
float3 unit_or(float3 v, float3 fallback) {
    float len = sqrt(v.x * v.x + v.y * v.y + v.z * v.z);
    return len > 1e-12 ? v / len : fallback;
}

void write3(uint buffer, uint i, float3 v) {
    float* p = (float*)g_buffers.ptr[buffer];
    p[i * 3] = v.x;
    p[i * 3 + 1] = v.y;
    p[i * 3 + 2] = v.z;
}

[shader("compute")]
[numthreads(64, 1, 1)]
void garment_normals(uint3 dtid : SV_DispatchThreadID, uniform NormalsPush push) {
    uint idx = dispatch_index(dtid, 64);
    uint v = idx;
    if (v >= push.count) return;
    uint* tri = (uint*)g_buffers.ptr[push.triangles];
    uint* starts = (uint*)g_buffers.ptr[push.starts];
    uint* faces = (uint*)g_buffers.ptr[push.faces];
    float3 sum = float3(0.0, 0.0, 0.0);
    for (uint k = starts[v]; k < starts[v + 1]; k++) {
        uint t = faces[k];
        float3 a = at(push.sim, tri[t * 3]);
        float3 b = at(push.sim, tri[t * 3 + 1]);
        float3 c = at(push.sim, tri[t * 3 + 2]);
        sum += cross(b - a, c - a);
    }
    ((float4*)g_buffers.ptr[push.out])[v] = float4(unit_or(sum, float3(0.0, 1.0, 0.0)), 0.0);
}

[shader("compute")]
[numthreads(64, 1, 1)]
void garment_deform(uint3 dtid : SV_DispatchThreadID, uniform DeformPush push) {
    uint idx = dispatch_index(dtid, 64);
    uint r = idx;
    if (r >= push.count) return;
    uint* tri = (uint*)g_buffers.ptr[push.triangles];
    uint t = ((uint*)g_buffers.ptr[push.corners])[r];
    float4 w = ((float4*)g_buffers.ptr[push.weights])[r];
    uint3 c = uint3(tri[t * 3], tri[t * 3 + 1], tri[t * 3 + 2]);
    float3 a = at(push.sim, c.x);
    float3 b = at(push.sim, c.y);
    float3 d = at(push.sim, c.z);
    float3 flat = unit_or(cross(b - a, d - a), float3(0.0, 0.0, 0.0));
    float3 p = a * w.x + b * w.y + d * w.z + flat * w.w;
    float3 blend = at(push.normals, c.x) * w.x + at(push.normals, c.y) * w.y + at(push.normals, c.z) * w.z;
    float3 fallback = dot(flat, flat) > 0.0 ? flat : float3(0.0, 1.0, 0.0);
    float3 n = unit_or(blend, fallback);
    float4 tangent = ((float4*)g_buffers.ptr[push.tangents])[r];
    float3 square = unit_or(tangent.xyz - n * dot(n, tangent.xyz), tangent.xyz);
    write3(push.positions, r, p);
    write3(push.out_normals, r, n);
    ((float4*)g_buffers.ptr[push.out_tangents])[r] = float4(square, tangent.w);
}
