// The sky material (M21 21.17, `src/sky.rs`): a Sky-domain material's radiance toward each pixel's
// view direction, drawn behind everything as `sky_fs` draws the environment map. The material's
// graph (or Slang) runs with `sg_sky_in`; its root slab's emission × strength is the radiance, as
// `concordia-material`'s `sky_radiance` computes it on the CPU.
import bindless;
import material;
import fog_volume;
import forward;
import shader_lib;
#ifdef SHAPE_SHADER
import shader_graph;
#endif

// frame: the frame block; materials / material: the material buffer and the sky material's first
// row; scale: the environment's intensity × exposure (float bits); emissive and strength: the
// root slab's undriven emission (float bits).
struct SkyMaterialPush {
    uint frame; uint materials; uint material; uint scale;
    uint4 emissive;
};

// The sky's radiance toward unit `dir` before the environment's intensity.
float3 sky_material_radiance(Frame* frame, SkyMaterialPush push, float3 dir) {
    float3 e = asfloat(push.emissive.xyz);
    float strength = asfloat(push.emissive.w);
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
    float exposure = asfloat(frame.debug.y);
    float3 sun_color = exposure > 0.0 ? frame.light_radiance.rgb / exposure : float3(0.0);
    cx.i = sg_sky_in(dir, -normalize(frame.light_dir.xyz), sun_color, frame.eye.xyz, frame.temporal.w);
    float4 d[SHADER_DRIVE_SLOTS];
    shader_run(cx, d);
    [ForceUnroll]
    for (uint u = 0; u < SHAPE_DRIVE_USES; u++) {
        if (DRIVE_DST[u] != 0) { continue; }
        float4 v = d[DRIVE_SRC[u]];
        if (DRIVE_FIELD[u] == DRIVE_EMISSIVE) {
            e = float3(drive_positive(v.x), drive_positive(v.y), drive_positive(v.z));
        } else if (DRIVE_FIELD[u] == DRIVE_STRENGTH) {
            strength = drive_positive(v.x);
        }
    }
#endif
    return e * strength;
}

[shader("fragment")]
ForwardOut sky_material_fs(SkyOut i, uniform SkyMaterialPush push) {
    Frame* frame = (Frame*)g_buffers.ptr[push.frame];
    float3 dir = sky_direction(frame, i.ndc);
    ForwardOut o;
    float3 sky = sky_material_radiance(frame, push, dir) * asfloat(push.scale);
    if (frame.fog.x != 0 && frame.debug.x == 0) { sky = fog_apply_far(frame.fog.x - 1, i.position.xy / frame.screen.xy, sky); }
    o.color = float4(sky, 0.0);
    o.motion = sky_motion(frame, dir);
    return o;
}
