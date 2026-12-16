// Render-target draws (M21 21.57, `src/render_targets.rs`): a Ui-domain material over every texel
// of a render target, as `concordia-material`'s `ui_color` computes it on the CPU: its root slab's
// base colour (undriven, in the push), driven by the graph run with `sg_ui_in`, clamped.
import bindless;
import material;
import forward;
import shader_lib;
#ifdef SHAPE_SHADER
import shader_graph;
#endif

// materials / material: the material buffer and the material's first row; time: simulated
// seconds; size: the target in texels; base: the root slab's base colour.
struct DrawTargetPush {
    uint materials; uint material; float time; uint pad;
    float2 size; float2 pad2;
    float4 base;
};

// `x` clamped to 0..1, 0 when not finite (the CPU's `ui_color` clamp).
float target_unit(float x) { return isfinite(x) ? saturate(x) : 0.0; }

[shader("fragment")]
float4 draw_target_fs(SkyOut i, uniform DrawTargetPush push) : SV_Target0 {
    float4 c = push.base;
#ifdef SHAPE_SHADER
    uint4* rows = ((uint4*)g_buffers.ptr[push.materials]) + push.material;
    ShaderCx<MaterialData> cx;
    cx.d.buffer = push.materials;
    cx.d.offset = push.material;
    cx.d.textures = shader_base(rows) + rows[0].x;
    cx.d.slots = cx.d.textures + (SHADER_TEXTURES + 3) / 4;
    cx.d.params = 0;
    cx.d.color_copy = 0;
    cx.d.opaque_depth = 0;
    float2 uv = i.position.xy / push.size;
    cx.i = sg_ui_in(uv, push.size, float4(1.0), i.position.xy, push.size, push.time);
    float4 d[SHADER_DRIVE_SLOTS];
    shader_run(cx, d);
    [ForceUnroll]
    for (uint u = 0; u < SHAPE_DRIVE_USES; u++) {
        if (DRIVE_DST[u] != 0 || DRIVE_FIELD[u] != DRIVE_BASE) { continue; }
        float4 v = d[DRIVE_SRC[u]];
        c = float4(drive_unit(v.x), drive_unit(v.y), drive_unit(v.z), drive_unit(v.w));
    }
#endif
    return float4(target_unit(c.x), target_unit(c.y), target_unit(c.z), target_unit(c.w));
}
