// Runs a generated shader graph (`shader_graph.slang`) at points from a buffer, for the compile
// and GPU/CPU agreement tests (M18 18.27b). Slots come from a buffer; texture k at uv reads
// (u, v, k / 4, 1), as the tests' CPU sampler does.
import bindless;
import shader_lib;
import shader_graph;

struct TestData : IShaderData
{
    float4* slots;
    float4 slot(uint n) { return slots[n]; }
    float4 sample(uint k, float2 uv) { return float4(uv, float(k) * 0.25, 1.0); }
    // One level, as the tests' CPU sampler has (M21 21.52).
    float4 sample_level(uint k, float2 uv, float lod) { return sample(k, uv); }
    float4 sample_grad(uint k, float2 uv, float2 dx, float2 dy) { return sample(k, uv); }
    uint2 texture_size(uint k, uint lod) { return uint2(1); }
    float4 load(uint k, int2 texel, uint lod) { return sample(k, float2(0.0)); }
    bool front_facing() { return true; }
    // Row k of every point's per-instance block, as the tests' CPU points hold it.
    float4 instance(uint k) { return float4(float(k) * 0.125 + 0.0625, 0.25, 0.5, 0.75); }
    // The scene behind every point, as the tests' CPU `TestScene` reads it.
    float3 scene_color(float2 uv) { return float3(uv.x * 0.5, uv.y * 0.25, 0.75); }
    float scene_depth(float2 uv) { return 0.25 + uv.x * 0.5; }
};

// points: 33 rows each: (uv0, uv1), (world, time), (normal, random), (view, 0), (camera, 0),
// vertex colour, then the model, view, inverse view, projection and inverse projection matrices
// (four columns each), the normal matrix's three columns and (viewport, pixel).
struct Push { uint slots; uint points; uint results; uint count; };

[shader("compute")]
[numthreads(64, 1, 1)]
void run_graph(uint3 id : SV_DispatchThreadID, uniform Push push)
{
    if (id.x >= push.count) return;
    float4* rows = (float4*)g_buffers.ptr[push.points] + id.x * 33;
    ShaderCx<TestData> cx;
    cx.d.slots = (float4*)g_buffers.ptr[push.slots];
    cx.i.uv0 = rows[0].xy;
    cx.i.uv1 = rows[0].zw;
    cx.i.world = rows[1].xyz;
    cx.i.time = rows[1].w;
    cx.i.normal = rows[2].xyz;
    cx.i.random = rows[2].w;
    cx.i.view = rows[3].xyz;
    cx.i.camera = rows[4].xyz;
    cx.i.object = rows[1].xyz;
    cx.i.object_normal = rows[2].xyz;
    cx.i.tangent = float4(0.0);
    cx.i.color = rows[5];
    cx.i.custom0 = float4(0.0);
    cx.i.custom1 = float4(0.0);
    cx.i.custom2 = float4(0.0);
    cx.i.custom3 = float4(0.0);
    cx.i.model = float4x4(rows[6], rows[7], rows[8], rows[9]);
    cx.i.view_matrix = float4x4(rows[10], rows[11], rows[12], rows[13]);
    cx.i.inv_view_matrix = float4x4(rows[14], rows[15], rows[16], rows[17]);
    cx.i.projection = float4x4(rows[18], rows[19], rows[20], rows[21]);
    cx.i.inv_projection = float4x4(rows[22], rows[23], rows[24], rows[25]);
    cx.i.model_normal = float3x3(rows[26].xyz, rows[27].xyz, rows[28].xyz);
    cx.i.viewport = rows[29].xy;
    cx.i.pixel = rows[29].zw;
    cx.i.domain[0] = rows[30];
    cx.i.domain[1] = rows[31];
    cx.i.domain[2] = rows[32];
    float4 drives[SHADER_DRIVE_SLOTS];
    shader_run(cx, drives);
    float4* out = (float4*)g_buffers.ptr[push.results] + id.x * SHADER_DRIVES;
    for (uint k = 0; k < SHADER_DRIVES; k++)
        out[k] = drives[k];
}
