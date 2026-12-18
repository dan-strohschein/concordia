// Compiles a material's generated module on its own (M21 21.14a): a Slang material is checked on
// import by compiling `shader_run` (and `shader_light`, M21 21.16) in a fragment entry and `shader_wpo` in a vertex entry, the
// stages every pass runs them in. The data is placeholder; nothing here is drawn.
import shader_lib;
import shader_graph;

struct CheckData : IShaderData
{
    float4 slot(uint n) { return float4(float(n)); }
    float4 sample(uint k, float2 uv) { return float4(uv, float(k), 1.0); }
    float4 sample_level(uint k, float2 uv, float lod) { return float4(uv, float(k), lod); }
    float4 sample_grad(uint k, float2 uv, float2 dx, float2 dy) { return float4(uv + dx + dy, float(k), 1.0); }
    uint2 texture_size(uint k, uint lod) { return uint2(k + 1, lod + 1); }
    float4 load(uint k, int2 texel, uint lod) { return float4(float2(texel), float(k), float(lod)); }
    bool front_facing() { return true; }
    float4 instance(uint k) { return float4(float(k)); }
    float3 scene_color(float2 uv) { return float3(uv, 1.0); }
    float scene_depth(float2 uv) { return uv.x; }
};

ShaderCx<CheckData> check_cx(float4 p)
{
    ShaderCx<CheckData> cx;
    cx.i.uv0 = p.xy;
    cx.i.uv1 = p.yx;
    cx.i.world = p.xyz;
    cx.i.object = p.zyx;
    cx.i.normal = normalize(p.xyz + 1.0);
    cx.i.object_normal = normalize(p.zyx + 1.0);
    cx.i.tangent = float4(normalize(p.yxz + 1.0), 1.0);
    cx.i.view = normalize(p.yzx + 1.0);
    cx.i.camera = p.xyz * 2.0;
    cx.i.time = p.w;
    cx.i.random = frac(p.x);
    cx.i.color = p.wzyx;
    cx.i.custom0 = float4(0.0);
    cx.i.custom1 = float4(0.0);
    cx.i.custom2 = float4(0.0);
    cx.i.custom3 = float4(0.0);
    cx.i.model = float4x4(p, p.yzwx, p.zwxy, p.wxyz);
    cx.i.model_normal = float3x3(p.xyz, p.yzw, p.zwx);
    cx.i.view_matrix = float4x4(p.wxyz, p, p.yzwx, p.zwxy);
    cx.i.inv_view_matrix = float4x4(p.zwxy, p.wxyz, p, p.yzwx);
    cx.i.projection = float4x4(p.yzwx, p.zwxy, p.wxyz, p);
    cx.i.inv_projection = float4x4(p, p, p.yzwx, p.wxyz);
    cx.i.viewport = p.xy + 1.0;
    cx.i.pixel = p.xy;
    return cx;
}

[shader("fragment")]
float4 check_pixel(float4 p : SV_Position) : SV_Target
{
    float4 d[SHADER_DRIVE_SLOTS];
    shader_run(check_cx(p), d);
    float4 sum = float4(0.0);
    for (uint i = 0; i < SHADER_DRIVE_SLOTS; i++) { sum += d[i]; }
    return sum;
}

#ifdef SHAPE_LIGHT_FN
// The light function (M21 21.16), compiled in a fragment entry as the lighting loop runs it.
[shader("fragment")]
float4 check_light(float4 p : SV_Position) : SV_Target
{
    ShaderLight li;
    li.direction = normalize(p.xyz + 1.0);
    li.color = p.yzw;
    li.attenuation = frac(p.w);
    li.directional = step(0.5, frac(p.x));
    li.normal = normalize(p.zyx + 1.0);
    li.albedo = p.xyz;
    li.roughness = frac(p.y);
    li.metallic = frac(p.z);
    li.specular = frac(p.w * 2.0);
    float3 diffuse;
    float3 specular;
    shader_light(check_cx(p), li, diffuse, specular);
    return float4(diffuse + specular, 1.0);
}
#endif

#ifdef SHAPE_WPO
[shader("vertex")]
float4 check_vertex(float4 p : POSITION) : SV_Position
{
    return float4(p.xyz + shader_wpo(check_cx(p)), 1.0);
}
#endif
