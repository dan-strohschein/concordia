// Render-target draws (M21 21.57, `src/render_targets.rs`) and widget boxes (M21 21.61): a
// Ui-domain material over every texel of a render target, as `concordia-material`'s `ui_color`
// computes it on the CPU: its root slab's base colour (undriven, in the push), driven by the
// graph run with `sg_ui_in`, clamped.
import bindless;
import material;
import forward;
import shader_lib;
#ifdef SHAPE_SHADER
import shader_graph;
#endif

// materials / material: the material buffer and the material's first row; time: simulated
// seconds; size: the target in texels; box: the box the material sees (a widget's, M21 21.61;
// the target for render targets); base: the root slab's base colour; tint: the tint it reads;
// origin: the box's top-left in the viewport; viewport: the viewport in pixels; scene: the scene
// colour's bindless index + 1 a post-process material reads and is mixed over (0: none);
// display: the scene is the tonemapped, sRGB-encoded colour (M21 21.86, After Tonemapping);
// stamp: a stamp (M21 21.111), its colour premultiplied for the blend, its uv from the target
// texel `offset` (the stamp's top-left; size is then the stamp's).
struct DrawTargetPush {
    uint materials; uint material; float time; uint stamp;
    float2 size; float2 box;
    float4 base;
    float4 tint;
    float2 origin; float2 viewport;
    uint scene; uint display; float2 offset;
};

// `x` clamped to 0..1, 0 when not finite (the CPU's `ui_color` clamp).
float target_unit(float x) { return isfinite(x) ? saturate(x) : 0.0; }

[shader("fragment")]
float4 draw_target_fs(SkyOut i, uniform DrawTargetPush push) : SV_Target0 {
    float4 c = push.base;
    float2 uv = (i.position.xy - push.offset) / push.size;
    float2 at = push.origin + uv * push.box;
    if (push.scene != 0) {
        // A post-process material (M21 21.86): drawn in its widget's box (Godot's canvas item),
        // the whole screen for a full-screen one; the scene shows through elsewhere.
        at = uv * push.viewport;
        uv = (at - push.origin) / max(push.box, float2(1e-6));
        if (any(uv < 0.0) || any(uv > 1.0)) {
            return float4(g_textures.tex[in_table(push.scene - 1)].Load(int3(int2(i.position.xy), 0)).rgb, 1.0);
        }
    }
#ifdef SHAPE_SHADER
    uint4* rows = ((uint4*)g_buffers.ptr[push.materials]) + push.material;
    ShaderCx<MaterialData> cx;
    cx.d.buffer = push.materials;
    cx.d.offset = push.material;
    cx.d.textures = shader_base(rows) + rows[0].x;
    cx.d.slots = cx.d.textures + (SHADER_TEXTURES + 3) / 4;
    cx.d.params = 0;
    cx.d.color_copy = push.scene;
    cx.d.opaque_depth = 0;
    cx.i = sg_ui_in(uv, push.box, push.tint, at, push.viewport, push.time);
    float4 d[SHADER_DRIVE_SLOTS];
    shader_run(cx, d);
    [ForceUnroll]
    for (uint u = 0; u < SHAPE_DRIVE_USES; u++) {
        if (DRIVE_DST[u] != 0 || DRIVE_FIELD[u] != DRIVE_BASE) { continue; }
        float4 v = d[DRIVE_SRC[u]];
        // A post-process material before tone mapping keeps the scene's HDR range: its colour
        // isn't capped at 1.
        c = push.scene == 0 || push.display != 0
            ? float4(drive_unit(v.x), drive_unit(v.y), drive_unit(v.z), drive_unit(v.w))
            : float4(drive_positive(v.x), drive_positive(v.y), drive_positive(v.z), drive_unit(v.w));
    }
#endif
    if (push.scene == 0) {
        float4 o = float4(target_unit(c.x), target_unit(c.y), target_unit(c.z), target_unit(c.w));
        return push.stamp != 0 ? float4(o.rgb * o.a, o.a) : o;
    }
    // A post-process material (M21 21.61): mixed over the scene by its alpha (Godot's blend_mix).
    float3 scene = g_textures.tex[in_table(push.scene - 1)].Load(int3(int2(i.position.xy), 0)).rgb;
    float3 rgb = push.display != 0 ? saturate(c.rgb)
                                   : float3(drive_positive(c.x), drive_positive(c.y), drive_positive(c.z));
    return float4(lerp(scene, rgb, target_unit(c.w)), 1.0);
}
