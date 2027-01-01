// Forward shading of Substrate-style materials (ADR-0068): vertex pulling from bindless buffers,
// then each material's closure program (slabs combined by layering, mixing and coverage on a
// stack) evaluated per light and for image-based lighting. Every formula mirrors
// `concordia-material` (`bsdf.rs`, `film.rs`, `program.rs`); the tests compare them pixel by pixel.
import bindless;
import skin;
import material;
import vsm;
import light;
import gi;
import sh;
import fog_volume;
import decal;
import height_fog;
import fog_medium;
#ifdef SHAPE_SHADER
import shader_lib;
import shader_graph;
#endif

static const uint NO_TEXTURE = 0xffffffff;
static const uint FLAG_UNLIT = 1;
static const uint FLAG_MASK = 2;
static const uint FLAG_BLEND = 4;
static const uint FLAG_PREMUL = 8;
static const uint FLAG_ADDITIVE = 16;
static const uint FLAG_MODULATE = 32;
static const uint FLAG_NO_FOG = 64;      // M21 21.48: `Material::fog` off
static const uint FLAG_NO_SHADOWS = 128; // M21 21.48: `Material::receive_shadows` off
static const uint FLAG_NO_AMBIENT = 256; // M21 21.85: `Material::ambient` off
static const uint OP_SLAB = 0;
static const uint OP_VERTICAL = 1;
static const uint OP_HORIZONTAL = 2;
static const uint OP_COVERAGE = 3;
static const uint MAX_CLOSURES = 8;
static const uint CLOSURE_ROWS = 10;
// Side of each albedo table (`BRDF_LUT_SIZE`).
static const float TABLE_SIZE = 32.0;

// Columns of 4×4 matrices are float4s: the layout is identical on every backend.
// eye, sun direction and exposed radiance; cluster_depth = (near, far, ortho?, ln(far/near));
// screen = (width, height, light count, 0); dims = (x, y, z, max per cluster);
// buffers = (lights, cluster counts, cluster indices, joint palettes).
struct Frame {
    float4 view_proj[4]; float4 view[4];
    // light_dir.w = the sun's specular scale, light_radiance.w its volumetric scale (M21 21.78).
    float4 eye; float4 light_dir; float4 light_radiance; float4 cluster_depth; float4 screen;
    uint4 dims; uint4 buffers;
    // Shadows: per-cascade light view-projection (4 columns each), far split distances, world
    // texel sizes, light depth ranges; shadow = (depth bias, normal bias in texels, PCF radius,
    // cascade count); shadow_res.x = map resolution; shadow_tex = bindless indices.
    float4 cascade_vp[16]; float4 splits; float4 texel; float4 depth_range; float4 shadow; float4 shadow_res;
    uint4 shadow_tex;
    // Image-based lighting: inverse view-projection (sky directions), SH9 irradiance,
    // ibl = (intensity × exposure, level count, skybox?, enabled?), env_a/env_b = specular level
    // indices 0..5, then the BRDF table.
    float4 inv_view_proj[4]; float4 sh[9]; float4 ibl;
    uint4 env_a; uint4 env_b;
    // debug.x = view mode (ViewMode order: 0 lit, 1 unlit, 2 wireframe, 3 normals, 4 albedo,
    // 5 roughness/metallic, 6 overdraw, 7 shadow cascades, 8 light clusters, 9 closures, 10–13 the
    // feature views, 14 lod, 15 meshlets, 16 triangles, 17 motion, 18 occlusion, 19 hzb, 20 vsm_pages,
    // 21 vsm_levels, 22 vsm_cache, 23 shadow_mask, 24 prepass_normals, 25 surface_cache, 26 cards,
    // 27 distance_fields, 28 screen_gather, 29 gi_only, 30 radiance_cache, 31 vfx_overdraw, 32 shadow_transmittance,
// 33 uv, 34 texel_density, 35–37 the post views, 38 uv1); debug.y = the exposure as float
    // bits (emission is in nits); debug.z = the HZB's bindless index + 1 (0: none), debug.w = its finest level's width.
    uint4 debug;
    // The camera's view-projection last frame (motion vectors; view_proj without one).
    float4 prev_view_proj[4];
    // temporal = (sub-pixel jitter as a clip-space offset per unit w (x, y), material texture mip
    // bias, 0) (M4 4.6).
    float4 temporal;
    // Virtual shadow maps (M4 4.7): vsm.x = the depth views' matrix buffer + 1 (0: VSM off, depth
    // views are the cascades in cascade_vp), vsm.y = the VSM parameter buffer, vsm.z = the page
    // table, vsm.w = clipmap levels.
    uint4 vsm;
    // Probe GI (M4 4.8): gi.x = the probes' parameter block + 1 (0: off); gi.y = the camera
    // prepass's normals target + 1 (0: none; M9 9.0b4); gi.z = a screen-space irradiance
    // texture at half resolution + 1 (0: none; Photon, M9 9.6a); gi.w = a screen-space
    // reflected-radiance texture at half resolution + 1 (0: none; Photon, M9 9.7a).
    uint4 gi;
    // Per-closure reflections (M9 9.7c): lobes.x = the second closure's reflected radiance + 1,
    // lobes.y = the haze lobe's + 1 (0: none; that lobe reads gi.w's), zw = 0.
    uint4 lobes;
    // gi_view.x = GI's debug view at half resolution + 1 (0: none; Photon, M9 9.9b; w 1 where it
    // holds radiance to expose).
    uint4 gi_view;
    // Fog (M9 9.8a2): fog.x = the froxel volume's parameter block + 1 (0: none); fog.y = the same
    // block + 1 when it holds the lighting volume (0: none; M9 9.8b1).
    uint4 fog;
    // Transmittance layers (M10 10.3): layer.x = 1 when the sun has one; layer.y = the VSM layer
    // pool's chunk list + 1 (0: none); layer_depth / layer_optical = each cascade's nearest
    // translucent depth and optical depth textures (CSM).
    uint4 layer; uint4 layer_depth; uint4 layer_optical;
    // clock.x = the simulated time last frame (a World Position Offset's motion, M21 21.13;
    // temporal.w without one), yzw = 0.
    float4 clock;
    // What materials read of the camera (shader graphs' `cx.i`): its projection, the projection's
    // inverse and the view's inverse (columns).
    float4 proj[4]; float4 inv_proj[4]; float4 inv_view[4];
    // Scene reads (M21 21.15): scene.x = the lit opaque colour copied before the translucent
    // draws + 1, scene.y = the camera prepass's opaque depth + 1 (0: not made this frame), zw = 0.
    uint4 scene;
    // Decals (M21 21.18): decals.x = their rows + 1 (0: none), y / z = their cluster counts and
    // indices (the light grid's), w = how many.
    uint4 decals;
    // M21 21.44: ambient.rgb = reflections' multiplier (the ambient light's intensity × tint,
    // exposed); background = a solid background drawn instead of the sky (rgb exposed, w 1 when
    // set); shadow_soft = (filter softness, cascade transition fraction, tan of the sun's angular
    // radius, 0); height_fog = `height_fog.slang`'s rows (d.y 0: none).
    float4 ambient; float4 background; float4 shadow_soft;
    float4 height_fog[6];
    // M21 21.99: screen-space AO = (radius, intensity (0: off), power, horizon); it reads the
    // prepass depth (scene.y).
    float4 ssao;
};
// Per light: position+range; direction and volumetric scale; exposed radiance and specular
// scale; spot (scale, offset, shadow slot + 1 as bits, falloff exponent) (M21 21.78).
struct Light { float4 position_range; float4 direction; float4 radiance; float4 spot; };
// skin = (first palette matrix, joint count, lod, meshlet mesh row + 1); a count of 0 is unskinned;
// lod = simulation LOD level + 1 (0: none), plus 16 when drawn as its representation's cheaper
// mesh; the mesh row is 0 off the meshlet path.
// prev_model = last frame's world matrix (motion vectors; model without one); motion = (first
// previous palette matrix, meshlet visibility base, dynamic bit | (per-instance block row + 1) << 1,
// object random bits).
struct Instance { float4 model[4]; float4 normal[4]; uint4 skin; float4 prev_model[4]; uint4 motion; };
// Materials are `uint4` rows (floats as bits; `material_rows.rs`): a header (closures, ops, flags,
// mask cutoff), one row per op (kind, slab index or mix texture, parameter), then CLOSURE_ROWS
// rows per closure: base color; emission, metallic; transmittance, specular; roughness, normal
// scale, occlusion strength, features; haze roughness and weight, film thickness and IOR; fuzz
// color and roughness; mean free path, emissive texture; base, metallic-roughness, normal and
// occlusion textures; their UV entries; the emissive UV entry and the triplanar flags, scale and
// sharpness. The UV entries follow the closures (two rows each; `material.slang`'s `slot_uv`).

struct ShadowPush { uint frame; uint instances; uint instance; uint indices; uint positions; uint cascade; uint joints; uint weights; };
// A cut-out or blended caster's draw (M10 10.3): `ShadowPush`, then its material (the materials
// buffer and its first row), UV streams and normal stream (a World Position Offset's, M21 21.13),
// and the colour stream (NO_STREAM: none).
struct ShadowMaterialPush { uint frame; uint instances; uint instance; uint indices; uint positions; uint cascade; uint joints; uint weights; uint materials; uint material; uint uvs; uint uv1s; uint normals; uint colors; };

// `material` is the material's first row in the `materials` buffer; `uv1s` the second UV set
// (the first again for a mesh without one); `colors` the vertex colours and `custom0`–`3` the custom
// vertex data (NO_STREAM: none; M21 21.50, 21.56); `prepass` 1 for a translucent material's depth
// pre-pass draw (its opaque-enough pixels write depth only; M21 21.50). Fragment stages read only
// the words up to `material`, which the meshlet routes' pushes share (ADR-0541).
struct DrawPush { uint frame; uint instances; uint instance; uint materials; uint material; uint indices; uint positions; uint normals; uint tangents; uint uvs; uint joints; uint weights; uint uv1s; uint colors; uint custom0; uint custom1; uint custom2; uint custom3; uint prepass; };

struct VsOut {
    float4 position : SV_Position;
    // Within the surface at a multisampled edge: past it, a wall under a roof would be lit as the
    // roof's top.
    centroid float3 world : WORLD;
    float3 normal : NORMAL;
    float4 tangent : TANGENT;
    // Both UV sets: uv0 in xy, uv1 in zw (M5 5.0).
    float4 uv : UV;
    // The mesh's vertex colour (white without one; M21 21.13).
    float4 color : COLOR;
    // The mesh's custom vertex data, streams 0–3 (zero without any; M21 21.50, 21.56).
    float4 custom0 : CUSTOM0;
    float4 custom1 : CUSTOM1;
    float4 custom2 : CUSTOM2;
    float4 custom3 : CUSTOM3;
    // The object-space position (triplanar projection in object space).
    float3 object : OBJECT;
    float3 bary : BARY;
    // Clip position this frame and last frame, computed alike (motion vectors; equal when still).
    float4 clip : CLIP;
    float4 prev_clip : PREV_CLIP;
    // The flat integers last and together: Metal lays the struct out as C does (a lone `uint`
    // before a vector pads to 16 bytes), and 128 mesh-stage vertices must fit in 32 KiB (256 bytes
    // each; M21 21.102, `metal_mesh_output_fits` in `tests/layout.rs`).
    // 1 when the mesh has its own second set, 0 when zw repeats the first (the `uv1` view).
    nointerpolation uint has_uv1 : HAS_UV1;
    // The instance's index in the push's `instances` buffer (its normal matrix, for object space).
    nointerpolation uint instance : INSTANCE;
    nointerpolation uint lod : LOD;
    // The culling pass that drew the surface: 0 off the meshlet path, 1 pass 1 (or the only one),
    // 2 pass 2 (the `occlusion` view, M4 4.4b); PASS_DEPTH_PREPASS for a translucent material's
    // depth pre-pass draw (M21 21.50; only `vs` draws one).
    nointerpolation uint pass : PASS;
    // Hashed ids for the meshlets and triangles views: (meshlet or NO_ID off its path, triangle).
    nointerpolation uint2 ids : IDS;
};

// `VsOut.pass` of a translucent material's depth pre-pass draw (M21 21.50, ADR-0541).
static const uint PASS_DEPTH_PREPASS = 3;
// What every forward-pass fragment shader writes: color and motion (UV units, y down).
struct ForwardOut { float4 color : SV_Target0; float2 motion : SV_Target1; };
// The `occlusion` and `hzb` views (M4 4.4b).
static const uint MODE_OCCLUSION = 18;
static const uint MODE_HZB = 19;
// Virtual shadow maps' views (M4 4.7; `ViewMode`).
static const uint MODE_VSM_PAGES = 20;
static const uint MODE_VSM_LEVELS = 21;
static const uint MODE_VSM_CACHE = 22;
static const uint MODE_SHADOW_MASK = 23;
// The camera prepass's normals target (M9 9.0b4).
static const uint MODE_PREPASS_NORMALS = 24;
// GI's views (M9 9.9b): the first three show GI's own debug view texture (`gi_view`), as does
// the radiance cache's (M9 9.9c).
static const uint MODE_SURFACE_CACHE = 25;
static const uint MODE_DISTANCE_FIELDS = 27;
static const uint MODE_SCREEN_GATHER = 28;
static const uint MODE_GI_ONLY = 29;
static const uint MODE_RADIANCE_CACHE = 30;
// Particles' overdraw (M11 11.8.3): surfaces add nothing, each particle one step.
static const uint MODE_VFX_OVERDRAW = 31;
// What the transmittance layers let through (M10 10.8).
static const uint MODE_SHADOW_TRANSMITTANCE = 32;
// UV views (M5 5.0).
static const uint MODE_UV = 33;
static const uint MODE_TEXEL_DENSITY = 34;
// The second UV set's checker (M15 15.4a; 35–37 are post views, drawn as lit).
static const uint MODE_UV1 = 38;
// The `uv` view's checker cells per UV unit, and the `uv1` view's (unique sets pack many charts
// into the square, so 8 would hide their distortion).
static const float UV_CELLS = 8.0;
static const float UV1_CELLS = 64.0;
// The `uv1` view's flat colour on a mesh without a second set.
static const float3 MISSING_UV1 = float3(1.0, 0.0, 1.0);
// The texel density the `texel_density` view centres on, in texels per metre.
static const float TEXEL_DENSITY_TARGET = 512.0;

// UV (y down) of a clip position.
float2 clip_uv(float4 clip) { return clip.xy / clip.w * float2(0.5, -0.5) + 0.5; }

static const uint NO_ID = 0xffffffff;

// A well-mixed hash of `x` (for id colors).
uint mix_id(uint x) {
    x ^= x >> 16; x *= 0x7feb352d; x ^= x >> 15; x *= 0x846ca68b; x ^= x >> 16;
    return x;
}

// What a shader graph reads of an instance (M21 21.10): its per-instance block's row + 1 above
// the dynamic bit (`motion.z`) and its random's bits (`motion.w`).
uint2 instance_data(Instance* inst) { return inst.motion.zw; }

// Instance `index` of the `instances` buffer (caster fragments carry the index, not the data).
Instance* caster_instance(uint instances, uint index) { return ((Instance*)g_buffers.ptr[instances]) + index; }

float4 xform(float4 m[4], float4 v) { return m[0] * v.x + m[1] * v.y + m[2] * v.z + m[3] * v.w; }

// Where the camera rasterizes clip position `clip`: moved by the frame's sub-pixel jitter. Motion
// vectors use the unjittered position, so a still surface stays exactly zero (M4 4.6).
float4 jittered(Frame* frame, float4 clip) { return clip + float4(frame.temporal.xy * clip.w, 0.0, 0.0); }

// The material texture mip bias of the pixel being shaded (`shade_pixel` sets it; 0 elsewhere).
static float g_mip_bias = 0.0;
// The surface being shaded skips the fog, or every shadow (M21 21.48: its material's flags).
static bool g_no_fog = false;
static bool g_no_shadows = false;

// A texture index inside the bindless table. A branch that skips a read (NO_TEXTURE) may still run
// it for some lanes (lavapipe's non-uniform sampling loop does), and an index past the table faults
// there; an empty slot reads as zero on every backend.
// A material texture index's nearest flag (M21 21.81; `concordia_material::rows::TEXTURE_NEAREST`).
static const uint TEXTURE_NEAREST = 0x80000000u;
uint in_table(uint index) { return min(index & ~TEXTURE_NEAREST, BINDLESS_CAPACITY - 1); }
// The sampler a material texture index asks for: nearest when flagged, else trilinear.
uint material_sampler_index(uint tex) { return (tex & TEXTURE_NEAREST) != 0 ? SAMPLER_NEAREST_REPEAT : SAMPLER_LINEAR_REPEAT; }
SamplerState material_sampler(uint tex) { return g_textures.samplers[material_sampler_index(tex)]; }

float3 read3(uint buffer, uint i) {
    float* p = (float*)g_buffers.ptr[buffer];
    return float3(p[i * 3], p[i * 3 + 1], p[i * 3 + 2]);
}

// A stream the mesh lacks (`gpu::NO_BUFFER`).
static const uint NO_STREAM = 0xffffffff;

// Vertex `v`'s colour from stream `colors` (linear RGBA; white for a mesh without one, M21 21.13).
float4 read_color(uint colors, uint v) {
    return colors == NO_STREAM ? float4(1.0) : ((float4*)g_buffers.ptr[colors])[v];
}

// Vertex `v`'s custom data from `stream` (Godot's `CUSTOM0`–`3`; zero without one, M21 21.50 and
// 21.56).
float4 read_custom(uint stream, uint v) {
    return stream == NO_STREAM ? float4(0.0) : ((float4*)g_buffers.ptr[stream])[v];
}

// Vertex `v`'s colour as `inst` draws it: times the instance colour (an instanced mesh's, white
// for other draws; kept in the normal matrix's unused last column, M21 21.11).
float4 instance_color(Instance* inst, uint colors, uint v) {
    return read_color(colors, v) * inst.normal[3];
}

#ifdef SHAPE_WPO
// The material's World Position Offset (M21 21.13) at this vertex this frame and last frame
// (`vs` sets them before `surface_vertex`, which adds them).
static float3 g_wpo = float3(0.0);
static float3 g_prev_wpo = float3(0.0);

// The World Position Offset of the material at row `material` of buffer `materials` at vertex
// `at` (after skinning and instancing) of instance `inst`
// (`instance_data`), at `time`: the graph's `shader_wpo`, clamped to the material's bound. Every
// pass placing its vertices runs it.
float3 wpo_offset(Frame* frame, uint materials, uint material, UvPoint at, Instance* inst, float time) {
    ShaderCx<MaterialData> cx = shader_cx(frame, materials, material, at, inst);
    cx.i.time = time;
    return shader_wpo(cx);
}

// A vertex as the offset sees it: both UV sets, positions, normals and its colour.
UvPoint vertex_point(Instance* inst, float3 p, float3 n, float4 uv, float4 color) {
    UvPoint at;
    at.uv0 = uv.xy;
    at.uv1 = uv.zw;
    at.world = xform(inst.model, float4(p, 1.0)).xyz;
    at.world_normal = xform(inst.normal, float4(n, 0.0)).xyz;
    at.object = p;
    at.object_normal = n;
    at.tangent = float4(0.0);
    at.color = color;
    at.custom0 = float4(0.0);
    at.custom1 = float4(0.0);
    at.custom2 = float4(0.0);
    at.custom3 = float4(0.0);
    return at;
}

// Vertex `v`'s offset this frame, read from the streams (caster passes): normals, both UV sets
// and colours.
float3 streamed_wpo(Frame* frame, Instance* inst, uint materials, uint material, uint4 streams, uint v, float3 p) {
    float3 n = read3(streams.x, v);
    float4 uv = float4(((float2*)g_buffers.ptr[streams.y])[v], ((float2*)g_buffers.ptr[streams.z])[v]);
    return wpo_offset(frame, materials, material, vertex_point(inst, p, n, uv, instance_color(inst, streams.w, v)), inst, frame.temporal.w);
}
#endif

// An object-space vertex (at `prev_p` last frame) placed by `inst` (number `instance`) and seen by
// `frame`, as triangle corner `corner`; `uv` holds both UV sets, read from streams `uvs` and
// `uv1s` (the same buffer when the mesh has no second set); `color` is its vertex colour.
VsOut surface_vertex(Frame* frame, Instance* inst, uint instance, float3 p, float3 prev_p, float3 n, float4 t, float4 uv, uint2 uv_streams, float4 color, uint corner, uint2 ids) {
    float4 world = xform(inst.model, float4(p, 1.0));
#ifdef SHAPE_WPO
    world.xyz += g_wpo;
#endif
    VsOut o;
    o.clip = xform(frame.view_proj, world);
    o.position = jittered(frame, o.clip);
#ifdef SHAPE_WPO
    o.prev_clip = xform(frame.prev_view_proj, xform(inst.prev_model, float4(prev_p, 1.0)) + float4(g_prev_wpo, 0.0));
#else
    o.prev_clip = xform(frame.prev_view_proj, xform(inst.prev_model, float4(prev_p, 1.0)));
#endif
    o.world = world.xyz;
    o.normal = xform(inst.normal, float4(n, 0.0)).xyz;
    o.tangent = float4(xform(inst.model, float4(t.xyz, 0.0)).xyz, t.w);
    o.uv = uv;
    o.has_uv1 = uv_streams.x != uv_streams.y ? 1 : 0;
    o.color = color;
    o.custom0 = float4(0.0);
    o.custom1 = float4(0.0);
    o.custom2 = float4(0.0);
    o.custom3 = float4(0.0);
    o.object = p;
    o.instance = instance;
    o.bary = float3(corner == 0 ? 1.0 : 0.0, corner == 1 ? 1.0 : 0.0, corner == 2 ? 1.0 : 0.0);
    o.lod = inst.skin.z;
    o.ids = ids;
    o.pass = 0;
    return o;
}

[shader("vertex")]
VsOut vs(uint vid : SV_VertexID, uint iid : SV_InstanceID, uniform DrawPush push) {
    Instance* inst = ((Instance*)g_buffers.ptr[push.instances]) + push.instance + iid;
    Frame* frame = (Frame*)g_buffers.ptr[push.frame];
    uint v = ((uint*)g_buffers.ptr[push.indices])[vid];
    float3 p = read3(push.positions, v);
    float3 n = read3(push.normals, v);
    float4 t = ((float4*)g_buffers.ptr[push.tangents])[v];
    float3 prev_p = p;
    if (inst.skin.y != 0) {
        // Skinned twice: with this frame's palette, and with last frame's (motion vectors).
        prev_p = skin_vertex(frame.buffers.w, inst.motion.x, push.joints, push.weights, v, p, n, t.xyz).position;
        SkinnedVertex s = skin_vertex(frame.buffers.w, inst.skin.x, push.joints, push.weights, v, p, n, t.xyz);
        p = s.position;
        n = s.normal;
        t.xyz = s.tangent;
    } else if (inst.motion.x != 0) {
        // A garment: its render positions last frame (index + 1; M21 21.110).
        prev_p = read3(inst.motion.x - 1, v);
    }
    float4 uv = float4(((float2*)g_buffers.ptr[push.uvs])[v], ((float2*)g_buffers.ptr[push.uv1s])[v]);
    float4 color = instance_color(inst, push.colors, v);
    float4 custom0 = read_custom(push.custom0, v);
    float4 custom1 = read_custom(push.custom1, v);
    float4 custom2 = read_custom(push.custom2, v);
    float4 custom3 = read_custom(push.custom3, v);
#ifdef SHAPE_WPO
    // Offset after skinning and instancing, last frame's at last frame's time (motion vectors).
    UvPoint now = vertex_point(inst, p, n, uv, color);
    now.custom0 = custom0;
    now.custom1 = custom1;
    now.custom2 = custom2;
    now.custom3 = custom3;
    g_wpo = wpo_offset(frame, push.materials, push.material, now, inst, frame.temporal.w);
    UvPoint before = vertex_point(inst, prev_p, n, uv, color);
    before.custom0 = custom0;
    before.custom1 = custom1;
    before.custom2 = custom2;
    before.custom3 = custom3;
    before.world = xform(inst.prev_model, float4(prev_p, 1.0)).xyz;
    g_prev_wpo = wpo_offset(frame, push.materials, push.material, before, inst, frame.clock.x);
#endif
    uint2 ids = uint2(NO_ID, mix_id(push.instance + iid) ^ mix_id(vid / 3 + 0x9e3779b9));
    VsOut o = surface_vertex(frame, inst, push.instance + iid, p, prev_p, n, t, uv, uint2(push.uvs, push.uv1s), color, vid % 3, ids); // pulled per triangle corner
    // The fragment stage reads the pre-pass from here, not from `DrawPush`: the meshlet routes
    // share `fs` with shorter push blocks, so `push.prepass` there is past theirs (ADR-0541).
    o.pass = push.prepass != 0 ? PASS_DEPTH_PREPASS : 0;
    o.custom0 = custom0;
    o.custom1 = custom1;
    o.custom2 = custom2;
    o.custom3 = custom3;
    return o;
}

// The `lod` view mode's color (linear; the output is sRGB): hue from the simulation LOD (white
// without one, then green, yellow, orange, red for levels 0–3), half brightness when instanced.
float3 lod_color(uint code) {
    const float3 hues[5] = {
        float3(1.0, 1.0, 1.0), float3(0.021, 0.578, 0.045), float3(0.871, 0.716, 0.013),
        float3(1.0, 0.223, 0.003), float3(0.791, 0.013, 0.013)
    };
    float3 c = hues[min(code & 15u, 4u)];
    return (code & 16u) != 0 ? c * 0.214 : c; // 0.214 linear is half of display white
}

// Depth view `c` (a cascade, or with VSM on a row of the depth-view buffer) applied to `p`.
float4 cascade_xform(Frame* frame, uint c, float4 p) {
    if (frame.vsm.x != 0) {
        float4* m = ((float4*)g_buffers.ptr[frame.vsm.x - 1]) + c * 4;
        return m[0] * p.x + m[1] * p.y + m[2] * p.z + m[3] * p.w;
    }
    return frame.cascade_vp[c * 4] * p.x + frame.cascade_vp[c * 4 + 1] * p.y + frame.cascade_vp[c * 4 + 2] * p.z + frame.cascade_vp[c * 4 + 3] * p.w;
}

// Depth view `c`'s clip transform as columns (`xform`'s layout).
void cascade_columns(Frame* frame, uint c, out float4 m[4]) {
    m[0] = cascade_xform(frame, c, float4(1.0, 0.0, 0.0, 0.0));
    m[1] = cascade_xform(frame, c, float4(0.0, 1.0, 0.0, 0.0));
    m[2] = cascade_xform(frame, c, float4(0.0, 0.0, 1.0, 0.0));
    m[3] = cascade_xform(frame, c, float4(0.0, 0.0, 0.0, 1.0));
}

// Pixel Depth Offset (M21 21.71, ADR-0505; Unreal's material input): the material's drive pushes
// its pixels' depth away from the view along the view's forward axis, in metres (held at 0 or
// more). Its fragments write the pushed depth as conservative depth (never nearer than the
// rasterizer's: reverse Z), so early depth tests still reject what is already hidden. The depth
// is a field of the returned outputs, never an entry's `out` parameter: Slang's MSL then puts
// `[[stage_in]]` on a pointer, which Metal refuses (M21 21.120).
#ifdef SHAPE_PDO
#define PDO_FIELD float pdo_depth : SV_DepthLessEqual;
// A cut-out caster's only output: its pushed depth.
struct CutoutOut { PDO_FIELD };
#define CUTOUT_OUT CutoutOut
#else
#define PDO_FIELD
#define CUTOUT_OUT void
#endif

// The world direction a clip transform `m` (columns) deepens along: where clip w grows
// (perspective), else where reverse-Z clip z falls (orthographic).
float3 view_forward(float4 m[4]) {
    float3 w = float3(m[0].w, m[1].w, m[2].w);
    return dot(w, w) > 1e-12 ? normalize(w) : -normalize(float3(m[0].z, m[1].z, m[2].z));
}

// The device depth of `world` under clip transform `m` pushed `offset` metres along its forward
// axis, never nearer than the rasterizer's `depth` (which it is when nothing pushes).
float pushed_depth(float4 m[4], float3 world, float offset, float depth) {
    if (!(offset > 0.0)) { return depth; }
    float4 p = xform(m, float4(world + view_forward(m) * offset, 1.0));
    return p.w > 0.0 ? min(p.z / p.w, depth) : depth;
}

// `pushed_depth` in depth view `c` (a cascade, or a row of the depth-view buffer).
float cascade_pushed_depth(Frame* frame, uint c, float3 world, float offset, float depth) {
    float4 m[4];
    cascade_columns(frame, c, m);
    return pushed_depth(m, world, offset, depth);
}

[shader("vertex")]
float4 shadow_vs(uint vid : SV_VertexID, uint iid : SV_InstanceID, uniform ShadowPush push) : SV_Position {
    Instance* inst = ((Instance*)g_buffers.ptr[push.instances]) + push.instance + iid;
    Frame* frame = (Frame*)g_buffers.ptr[push.frame];
    uint v = ((uint*)g_buffers.ptr[push.indices])[vid];
    float3 p = read3(push.positions, v);
    if (inst.skin.y != 0) {
        p = skin_vertex(frame.buffers.w, inst.skin.x, push.joints, push.weights, v, p, float3(0.0, 0.0, 1.0), float3(1.0, 0.0, 0.0)).position;
    }
    return cascade_xform(frame, push.cascade, xform(inst.model, float4(p, 1.0)));
}

// Cut-out and blended casters (M10 10.3, ADR-0221): `shadow_vs` with what their materials read:
// both UV sets, and world and object positions (normals come from their derivatives: faceted).
// With a shader graph (ADR-0386) the instance's index too (its data and matrices, `caster_instance`).
struct ShadowMaterialOut {
    float4 position : SV_Position; float4 uv : UV; float3 world : WORLD; float3 object : OBJECT; float4 color : COLOR;
#ifdef SHAPE_SHADER
    nointerpolation uint inst : INST;
#endif
};

// A caster fragment's texture point: interpolated UVs and vertex colour, faceted normals.
UvPoint caster_point(float4 uv, float3 world, float3 object, float4 color) {
    UvPoint p;
    p.color = color;
    p.custom0 = float4(0.0);
    p.custom1 = float4(0.0);
    p.custom2 = float4(0.0);
    p.custom3 = float4(0.0);
    p.uv0 = uv.xy;
    p.uv1 = uv.zw;
    p.world = world;
    p.world_normal = cross(ddx(world), ddy(world));
    p.object = object;
    p.object_normal = cross(ddx(object), ddy(object));
    p.tangent = float4(0.0);
    return p;
}

[shader("vertex")]
ShadowMaterialOut shadow_material_vs(uint vid : SV_VertexID, uint iid : SV_InstanceID, uniform ShadowMaterialPush push) {
    Instance* inst = ((Instance*)g_buffers.ptr[push.instances]) + push.instance + iid;
    Frame* frame = (Frame*)g_buffers.ptr[push.frame];
    uint v = ((uint*)g_buffers.ptr[push.indices])[vid];
    float3 p = read3(push.positions, v);
    if (inst.skin.y != 0) {
        p = skin_vertex(frame.buffers.w, inst.skin.x, push.joints, push.weights, v, p, float3(0.0, 0.0, 1.0), float3(1.0, 0.0, 0.0)).position;
    }
    ShadowMaterialOut o;
    float4 world = xform(inst.model, float4(p, 1.0));
#ifdef SHAPE_WPO
    world.xyz += streamed_wpo(frame, inst, push.materials, push.material, uint4(push.normals, push.uvs, push.uv1s, push.colors), v, p);
#endif
    o.position = cascade_xform(frame, push.cascade, world);
    o.uv = float4(((float2*)g_buffers.ptr[push.uvs])[v], ((float2*)g_buffers.ptr[push.uv1s])[v]);
    o.color = instance_color(inst, push.colors, v);
    o.world = world.xyz;
    o.object = p;
#ifdef SHAPE_SHADER
    o.inst = push.instance + iid;
#endif
    return o;
}

// Whether a caster fragment of the material at `rows` is cut out at `at` (masked, below cutoff).
bool cut_out(uint4* rows, UvPoint at) {
    return (rows[0].z & FLAG_MASK) != 0 && program_alpha(rows, at) < asfloat(rows[0].w);
}

#ifdef SHAPE_SHADER
// `cut_out` with the material's graph run at the caster's point (ADR-0386), into a local: no
// static is written before the discard.
bool cut_out_driven(uint frame, uint materials, uint material, UvPoint at, Instance* inst) {
    uint4* rows = ((uint4*)g_buffers.ptr[materials]) + material;
    if ((rows[0].z & FLAG_MASK) == 0) { return false; }
    float4 d[SHADER_DRIVE_SLOTS];
    run_shader_at((Frame*)g_buffers.ptr[frame], materials, material, at, inst, d);
    return program_alpha_with(rows, at, d) < asfloat(rows[0].w);
}
#endif

#ifdef SHAPE_PDO
// The material's Pixel Depth Offset among its drives `d`, held at 0 or more (M21 21.71).
float drive_pdo(float4 d[SHADER_DRIVE_SLOTS]) { return max(d[SHAPE_PDO].x, 0.0); }

// A caster fragment's Pixel Depth Offset, its graph run at the caster's point; `cut` when it is
// cut out (masked, below cutoff).
float caster_pdo(uint frame, uint materials, uint material, UvPoint at, Instance* inst, out bool cut) {
    uint4* rows = ((uint4*)g_buffers.ptr[materials]) + material;
    float4 d[SHADER_DRIVE_SLOTS];
    run_shader_at((Frame*)g_buffers.ptr[frame], materials, material, at, inst, d);
    cut = (rows[0].z & FLAG_MASK) != 0 && program_alpha_with(rows, at, d) < asfloat(rows[0].w);
    return drive_pdo(d);
}
#endif

// A cut-out caster's depth: its cut-out fragments discarded (the depth itself is fixed-function,
// or pushed by a Pixel Depth Offset along the caster's depth view, M21 21.71).
[shader("fragment")]
CUTOUT_OUT shadow_cutout_fs(ShadowMaterialOut i, uniform ShadowMaterialPush push) {
#ifdef SHAPE_PDO
    bool cut;
    float offset = caster_pdo(push.frame, push.materials, push.material, caster_point(i.uv, i.world, i.object, i.color), caster_instance(push.instances, i.inst), cut);
    if (cut) { discard; }
    CutoutOut o;
    o.pdo_depth = cascade_pushed_depth((Frame*)g_buffers.ptr[push.frame], push.cascade, i.world, offset, i.position.z);
    return o;
#elif defined(SHAPE_SHADER)
    if (cut_out_driven(push.frame, push.materials, push.material, caster_point(i.uv, i.world, i.object, i.color), caster_instance(push.instances, i.inst))) { discard; }
#else
    if (cut_out(((uint4*)g_buffers.ptr[push.materials]) + push.material, caster_point(i.uv, i.world, i.object, i.color))) { discard; }
#endif
}

// The first slab's unlit colour at `at` (its albedo, base texture applied): the hue a blended
// caster tints light by (the path tracer takes the program's; the same for one slab).
float3 program_tint(uint4* rows, UvPoint at) {
    uint ops = rows[0].y;
    uint first = 0;
    for (uint i = 0; i < ops; i++) {
        if (rows[1 + i].x == OP_SLAB) { first = min(rows[1 + i].y, MAX_CLOSURES - 1); break; }
    }
    uint4* r = rows + 1 + ops + first * CLOSURE_ROWS;
    float3 base = asfloat(r[0].xyz) * read_tex(rows, r[7].x, r[8].x, projection_of(r), at, float4(1.0)).rgb;
    float3 medium = 1.0 - asfloat(r[2].xyz);
#ifdef SHAPE_SHADER
    return driven_tint(first, base, medium, asfloat(r[1].w));
#else
    return base * lerp(medium, float3(1.0), asfloat(r[1].w));
#endif
}

// What a blended caster of the material at `rows` lets through at `at` (`blended_transmittance`;
// with a shader graph, its drives in `g_drives`).
float3 caster_transmittance(uint4* rows, UvPoint at) {
#ifdef SHAPE_SHADER
    return blended_transmittance(program_tint(rows, at), program_alpha_with(rows, at, g_drives));
#else
    return blended_transmittance(program_tint(rows, at), program_alpha(rows, at));
#endif
}

// Optical depth in stops (−log2 of transmittance) at which a layer holds no light.
static const float LAYER_MAX_STOPS = 16.0;

// The optical depth in stops of transmittance `t`, capped at none let through.
float3 optical_stops(float3 t) {
    return min(-log2(max(t, exp2(-LAYER_MAX_STOPS))), LAYER_MAX_STOPS);
}

// A blended caster's optical depth into a cascade's layer (additive blending sums its casters).
[shader("fragment")]
float4 shadow_optical_fs(ShadowMaterialOut i, uniform ShadowMaterialPush push) : SV_Target0 {
#ifdef SHAPE_SHADER
    UvPoint at = caster_point(i.uv, i.world, i.object, i.color);
    run_shader_at((Frame*)g_buffers.ptr[push.frame], push.materials, push.material, at, caster_instance(push.instances, i.inst), g_drives);
    float3 t = caster_transmittance(((uint4*)g_buffers.ptr[push.materials]) + push.material, at);
#else
    float3 t = caster_transmittance(((uint4*)g_buffers.ptr[push.materials]) + push.material, caster_point(i.uv, i.world, i.object, i.color));
#endif
    return float4(optical_stops(t), 0.0);
}

// Light let through by `stops` of summed optical depth (none at the cap).
float3 layer_light(float3 stops) {
    return float3(stops.x >= LAYER_MAX_STOPS - 1e-3 ? 0.0 : exp2(-stops.x),
                  stops.y >= LAYER_MAX_STOPS - 1e-3 ? 0.0 : exp2(-stops.y),
                  stops.z >= LAYER_MAX_STOPS - 1e-3 ? 0.0 : exp2(-stops.z));
}

// The VSM debug views' tint (modes 20-22; M4 4.7): `vsm_pages` a colour per physical page with
// darkened page borders, `vsm_levels` a hue per level (magenta where a pixel fell back to a coarser
// one), `vsm_cache` the page's state (green kept, yellow new this frame, red redrawn because a
// caster under it changed, blue with a dynamic page; 4.7b); white where no page holds the pixel.
float3 vsm_tint(Frame* frame, float3 world, float3 n, uint mode) {
    if (frame.vsm.x == 0) { return float3(1.0); }
    VsmParams* p = vsm_params(frame.vsm.y);
    float4 clip;
    uint entry;
    uint level = vsm_find(frame, world, n, clip, entry);
    if (level >= p.counts.x) { return float3(1.0); }
    if (mode == MODE_VSM_LEVELS) {
        if (level != vsm_level(p, world)) { return float3(1.0, 0.0, 1.0); }
        float hue = float(level) / float(p.counts.x);
        return saturate(abs(frac(hue + float3(0.0, 2.0 / 3.0, 1.0 / 3.0)) * 6.0 - 3.0) - 1.0) * 0.8 + 0.2;
    }
    if (mode == MODE_VSM_CACHE) {
        // Red first: a page invalidated this frame may also have a dynamic page.
        if ((entry & VSM_INVALIDATED) != 0) { return float3(1.0, 0.25, 0.2); }
        if ((entry & VSM_DYNAMIC) != 0) { return float3(0.3, 0.5, 1.0); }
        if ((entry & VSM_DIRTY) != 0) { return float3(1.0, 0.9, 0.2); }
        return float3(0.3, 1.0, 0.3);
    }
    uint h = mix_id(vsm_physical(entry));
    float3 hue = float3(h & 255, (h >> 8) & 255, (h >> 16) & 255) / 255.0 * 0.7 + 0.3;
    float2 t = fmod(vsm_texel(clip), float(VSM_PAGE_TEXELS));
    bool border = any(t < 1.5) || any(t > float(VSM_PAGE_TEXELS) - 1.5);
    return border ? hue * 0.25 : hue;
}

// VSM page casters (M4 4.7a2): `vsm_page_vs` draws an M1 caster draw's pairs (pair `bases[draw] +
// instance`; `units` the binned units), each placed in its page; `vsm_page_fs` keeps the nearest
// depth there. The meshlet casters' vertex stage is `meshlet_vsm_page_vs`.
// Cut-out and blended casters (M10 10.3) add their material (the materials buffer, its first row)
// and UV streams, the normal stream a World Position Offset reads and the colour stream (M21 21.13).
struct VsmPagePush { uint frame; uint instances; uint indices; uint positions; uint joints; uint weights; uint pairs; uint bases; uint units; uint draw; uint materials; uint material; uint uvs; uint uv1s; uint normals; uint colors; };

// The index in `push.instances` of the instance a page caster's draw `iid` places.
uint page_instance_index(VsmPagePush push, uint iid) {
    uint4 pair = ((uint4*)g_buffers.ptr[push.pairs])[g_buffers.ptr[push.bases][push.draw] + iid];
    return ((uint4*)g_buffers.ptr[push.units])[pair.x * 2 + 1].z;
}

// The instance a page caster's draw `iid` places.
Instance* page_instance(VsmPagePush push, uint iid) {
    return caster_instance(push.instances, page_instance_index(push, iid));
}

float3 page_object(Frame* frame, Instance* inst, VsmPagePush push, uint v) {
    float3 p = read3(push.positions, v);
    if (inst.skin.y != 0) {
        p = skin_vertex(frame.buffers.w, inst.skin.x, push.joints, push.weights, v, p, float3(0.0, 0.0, 1.0), float3(1.0, 0.0, 0.0)).position;
    }
    return p;
}

[shader("vertex")]
PageVertex vsm_page_vs(uint vid : SV_VertexID, uint iid : SV_InstanceID, uniform VsmPagePush push) {
    Frame* frame = (Frame*)g_buffers.ptr[push.frame];
    uint4 pair = ((uint4*)g_buffers.ptr[push.pairs])[g_buffers.ptr[push.bases][push.draw] + iid];
    Instance* inst = page_instance(push, iid);
    float3 p = page_object(frame, inst, push, ((uint*)g_buffers.ptr[push.indices])[vid]);
    PageVertex o;
    o.position = vsm_page_position(frame.vsm.y, frame.vsm.x - 1, pair.y, pair.z, xform(inst.model, float4(p, 1.0)).xyz);
    o.page = uint2(pair.w, frame.vsm.y);
    return o;
}

[shader("fragment")]
void vsm_page_fs(PageVertex v) {
    vsm_write_page(v.page.y, v.page.x, v.position);
}

// A cut-out or blended caster's vertex in its page (M10 10.3): `vsm_page_vs` with what its
// material reads (as `ShadowMaterialOut`).
struct PageMaterialVertex {
    float4 position : SV_Position;
    nointerpolation uint2 page : PAGE;
    float4 uv : UV;
    centroid float3 world : WORLD;
    float3 object : OBJECT;
    float4 color : COLOR;
#ifdef SHAPE_SHADER
    nointerpolation uint inst : INST;
#endif
#ifdef SHAPE_PDO
    // The page's level (a Pixel Depth Offset pushes along its depth view, M21 21.71).
    nointerpolation uint level : LEVEL;
#endif
};

[shader("vertex")]
PageMaterialVertex vsm_page_material_vs(uint vid : SV_VertexID, uint iid : SV_InstanceID, uniform VsmPagePush push) {
    PageVertex p = vsm_page_vs(vid, iid, push);
    PageMaterialVertex o;
    o.position = p.position;
    o.page = p.page;
    uint v = ((uint*)g_buffers.ptr[push.indices])[vid];
    o.uv = float4(((float2*)g_buffers.ptr[push.uvs])[v], ((float2*)g_buffers.ptr[push.uv1s])[v]);
    Instance* inst = page_instance(push, iid);
    o.color = instance_color(inst, push.colors, v);
    Frame* frame = (Frame*)g_buffers.ptr[push.frame];
    o.object = page_object(frame, inst, push, v);
    o.world = xform(inst.model, float4(o.object, 1.0)).xyz;
#ifdef SHAPE_WPO
    o.world += streamed_wpo(frame, inst, push.materials, push.material, uint4(push.normals, push.uvs, push.uv1s, push.colors), v, o.object);
    uint4 pair = ((uint4*)g_buffers.ptr[push.pairs])[g_buffers.ptr[push.bases][push.draw] + iid];
    o.position = vsm_page_position(frame.vsm.y, frame.vsm.x - 1, pair.y, pair.z, o.world);
#endif
#ifdef SHAPE_SHADER
    o.inst = page_instance_index(push, iid);
#endif
#ifdef SHAPE_PDO
    o.level = ((uint4*)g_buffers.ptr[push.pairs])[g_buffers.ptr[push.bases][push.draw] + iid].y;
#endif
    return o;
}

// A cut-out caster's depth in its page, its cut-out fragments left out.
[shader("fragment")]
void vsm_page_cutout_fs(PageMaterialVertex v, uniform VsmPagePush push) {
#ifdef SHAPE_PDO
    // A Pixel Depth Offset pushes the depth along the page's depth view (M21 21.71).
    bool cut;
    float offset = caster_pdo(push.frame, push.materials, push.material, caster_point(v.uv, v.world, v.object, v.color), caster_instance(push.instances, v.inst), cut);
    if (cut) { discard; }
    Frame* frame = (Frame*)g_buffers.ptr[push.frame];
    float depth = cascade_pushed_depth(frame, vsm_depth_view(frame.vsm.y, v.level), v.world, offset, v.position.z);
    vsm_write_page(v.page.y, v.page.x, float4(v.position.xy, depth, v.position.w));
    return;
#elif defined(SHAPE_SHADER)
    if (cut_out_driven(push.frame, push.materials, push.material, caster_point(v.uv, v.world, v.object, v.color), caster_instance(push.instances, v.inst))) { discard; }
#else
    if (cut_out(((uint4*)g_buffers.ptr[push.materials]) + push.material, caster_point(v.uv, v.world, v.object, v.color))) { discard; }
#endif
    vsm_write_page(v.page.y, v.page.x, v.position);
}

// A blended caster in its page's transmittance layer: the nearest translucent depth and its optical
// depth added (`vsm_layer_write`).
[shader("fragment")]
void vsm_page_translucent_fs(PageMaterialVertex v, uniform VsmPagePush push) {
    Frame* frame = (Frame*)g_buffers.ptr[push.frame];
    if (frame.layer.y == 0) { return; }
#ifdef SHAPE_SHADER
    UvPoint at = caster_point(v.uv, v.world, v.object, v.color);
    run_shader_at(frame, push.materials, push.material, at, caster_instance(push.instances, v.inst), g_drives);
    float3 t = caster_transmittance(((uint4*)g_buffers.ptr[push.materials]) + push.material, at);
#else
    float3 t = caster_transmittance(((uint4*)g_buffers.ptr[push.materials]) + push.material, caster_point(v.uv, v.world, v.object, v.color));
#endif
    vsm_layer_write(frame.layer.y - 1, v.page.x, v.position, t);
}


// Where the virtual shadow maps hold `world` (offset along `n`): the first level from the pixel's
// own whose page under it is resident (requested this frame and valid). Returns that level (the
// level count when none, or beyond max distance), its light clip position and the page's entry.
uint vsm_find(Frame* frame, float3 world, float3 n, out float4 clip, out uint entry) {
    VsmParams* p = vsm_params(frame.vsm.y);
    clip = float4(0.0);
    entry = 0;
    if (distance(world, p.eye.xyz) > p.bias.z) { return p.counts.x; }
    for (uint level = vsm_level(p, world); level < p.counts.x; level++) {
        float texel = p.choice.x * exp2(float(level));
        clip = vsm_clip(frame.vsm.x - 1, 1 + level, world + n * p.bias.y * texel);
        float2 st = vsm_texel(clip) - 0.5;
        if (any(st < 0.0) || any(st >= float(VSM_VIRTUAL_TEXELS) - 1.0)) { continue; }
        entry = vsm_entry(frame.vsm.y, frame.vsm.z, level, int2(floor(st)));
        if (vsm_resident(entry)) { return level; }
    }
    return p.counts.x;
}

// The texels of a PCF kernel of radius `k` its slope bias must still cover (`nol`: the receiver's
// cosine to the light): the normal offset of `aside` texels already moved the lookup off the
// surface's plane. A bias for the whole kernel lets light in under a thin roof.
float slope_reach(float k, float aside, float nol) {
    return max(k + 1.0 - aside * sqrt(1.0 - nol * nol), 0.0);
}

// Where a receiver at `world` (normal `n`, `to_light` toward the sun) reads the virtual shadow
// maps: `vsm_find`'s level, its texel position and its biased depth (false where no level holds it).
struct VsmSunTap { uint level; float4 clip; uint centre; float texel; float2 st; int2 base; float depth; };

bool vsm_sun_tap(Frame* frame, float3 world, float3 n, float3 to_light, out VsmSunTap t) {
    uint params = frame.vsm.y;
    VsmParams* p = vsm_params(params);
    int k = int(p.counts.w);
    float nol = saturate(dot(n, to_light));
    float tan_theta = min(sqrt(1.0 - nol * nol) / max(nol, 1e-3), 10.0);
    t.level = vsm_find(frame, world, n, t.clip, t.centre);
    t.texel = 0.0;
    t.st = float2(0.0);
    t.base = int2(0);
    t.depth = 0.0;
    if (t.level >= p.counts.x) { return false; }
    t.texel = p.choice.x * exp2(float(t.level));
    t.st = vsm_texel(t.clip) - 0.5;
    t.base = int2(floor(t.st));
    float slope = t.texel * slope_reach(float(k), p.bias.y, nol) * tan_theta;
    // Clamped: past the casters' far bound only a stored caster (> 0) shadows; nearer than
    // their near bound nothing does.
    t.depth = saturate(t.clip.z + (p.bias.x * t.texel + slope) / vsm_span(params, t.level));
    return true;
}

// The physical page holding PCF tap `t` of `level` (the centre page's, `t` clamped to it, where
// the tap's own page isn't resident).
uint vsm_sun_tap_page(uint params, uint table, uint level, uint centre, int2 page, inout int2 t) {
    uint entry = vsm_entry(params, table, level, t);
    if (!vsm_resident(entry)) {
        entry = centre;
        t = clamp(t, page * int(VSM_PAGE_TEXELS), page * int(VSM_PAGE_TEXELS) + int(VSM_PAGE_TEXELS) - 1);
    }
    return vsm_physical(entry) - 1;
}

// Fraction of sunlight reaching `world` through the virtual shadow maps (M4 4.7): at `vsm_find`'s
// level, PCF in that level's texels, each tap reading its own page (clamped to the centre page
// where a neighbour has none); 1 where no level holds it.
float vsm_sun_shadow(Frame* frame, float3 world, float3 n, float3 to_light, float2 px) {
    uint params = frame.vsm.y;
    uint table = frame.vsm.z;
    VsmParams* p = vsm_params(params);
    int k = int(p.counts.w);
    VsmSunTap at;
    if (vsm_sun_tap(frame, world, n, to_light, at)) {
        float tan_r = tan(asfloat(p.soft.y));
        if (tan_r > 0.0) {
            float turn = vsm_ign(px, p.soft.z);
            return vsm_sun_soft(p, params, table, at.level, vsm_texel(at.clip) - 0.5, at.depth, at.texel, vsm_span(params, at.level), tan_r, turn);
        }
        float2 f = at.st - float2(at.base);
        int2 page = at.base / int(VSM_PAGE_TEXELS);
        float lit = 0.0;
        for (int dy = -k; dy <= k + 1; dy++) {
            float wy = dy == -k ? 1.0 - f.y : (dy == k + 1 ? f.y : 1.0);
            for (int dx = -k; dx <= k + 1; dx++) {
                float wx = dx == -k ? 1.0 - f.x : (dx == k + 1 ? f.x : 1.0);
                int2 t = at.base + int2(dx, dy);
                uint physical = vsm_sun_tap_page(params, table, at.level, at.centre, page, t);
                uint2 local = uint2(t % int(VSM_PAGE_TEXELS));
                float stored = asfloat(vsm_word(p, physical, local)[0]);
                lit += wx * wy * (stored <= at.depth ? 1.0 : 0.0);
            }
        }
        float side = float(2 * k + 1);
        return lit / (side * side);
    }
    return 1.0;
}

// The light the sun's transmittance layer lets through to `world` (M10 10.3): PCF over the taps
// `vsm_sun_shadow` reads, each tap letting its layer's light through where a blended caster stands
// nearer the sun than the receiver; exactly 1 where none does.
float3 vsm_sun_through(Frame* frame, float3 world, float3 n, float3 to_light) {
    uint params = frame.vsm.y;
    uint table = frame.vsm.z;
    VsmParams* p = vsm_params(params);
    int k = int(p.counts.w);
    VsmSunTap at;
    if (!vsm_sun_tap(frame, world, n, to_light, at)) { return float3(1.0); }
    float2 f = at.st - float2(at.base);
    int2 page = at.base / int(VSM_PAGE_TEXELS);
    float3 absorbed = float3(0.0);
    for (int dy = -k; dy <= k + 1; dy++) {
        float wy = dy == -k ? 1.0 - f.y : (dy == k + 1 ? f.y : 1.0);
        for (int dx = -k; dx <= k + 1; dx++) {
            float wx = dx == -k ? 1.0 - f.x : (dx == k + 1 ? f.x : 1.0);
            int2 t = at.base + int2(dx, dy);
            uint physical = vsm_sun_tap_page(params, table, at.level, at.centre, page, t);
            absorbed += wx * wy * layer_absorbed(frame, physical, uint2(t % int(VSM_PAGE_TEXELS)), at.depth);
        }
    }
    float side = float(2 * k + 1);
    return 1.0 - absorbed / (side * side);
}

// The share of light a VSM layer texel absorbs before a receiver at `depth` (0 in front of it).
float3 layer_absorbed(Frame* frame, uint physical, uint2 texel, float depth) {
    uint* w = vsm_layer_word(frame.layer.y - 1, physical, texel);
    if (asfloat(w[0]) <= depth) { return float3(0.0); }
    return 1.0 - layer_light(vsm_layer_stops(w[1]));
}

// The sun's stored depth at texel `t` of `level` (-1 where no resident page holds it).
float vsm_sun_depth_at(VsmParams* p, uint params, uint table, uint level, int2 t) {
    uint e = vsm_entry(params, table, level, t);
    if (!vsm_resident(e)) { return -1.0; }
    return asfloat(vsm_word(p, vsm_physical(e) - 1, uint2(t % int(VSM_PAGE_TEXELS)))[0]);
}

// The sun's soft shadow (4.7d) at virtual texel `st` of `level`, the receiver at depth `depth`
// (reverse-Z, the level's span in `span` metres), its texel `texel` metres wide, the sun's disc
// `tan_r` wide per metre of distance; `turn` rotates the samples.
float vsm_sun_soft(VsmParams* p, uint params, uint table, uint level, float2 st, float depth, float texel, float span, float tan_r, float turn) {
    uint n = max(p.soft.x, 1u);
    float search = clamp(tan_r * 8.0 / texel, 1.0, VSM_SOFT_MAX_TEXELS);
    float blockers = 0.0;
    uint found = 0;
    for (uint i = 0; i < n; i++) {
        float d = vsm_sun_depth_at(p, params, table, level, int2(floor(st + vsm_vogel(i, n, turn) * search)));
        if (d > depth) { blockers += d; found++; }
    }
    if (found == 0) { return 1.0; }
    float gap = (blockers / float(found) - depth) * span; // metres between receiver and blockers
    float width = clamp(gap * tan_r / texel, 1.0, VSM_SOFT_MAX_TEXELS);
    float lit = 0.0;
    for (uint i = 0; i < n; i++) {
        float d = vsm_sun_depth_at(p, params, table, level, int2(floor(st + vsm_vogel(i, n, turn + 0.5) * width)));
        lit += d <= depth ? 1.0 : 0.0;
    }
    return lit / float(n);
}

// The local map entry of page `page` of `mip` of `map`, naming its dynamic page when it has one.
uint vsm_local_entry(VsmParams* p, uint table, uint map, uint mip, uint2 page) {
    uint slot = vsm_map_entry(p, map, mip, page);
    uint entry = g_buffers.ptr[table][slot];
    if ((entry & VSM_DYNAMIC) != 0) { entry = (entry & ~0xFFFFu) | g_buffers.ptr[p.tables.y][slot]; }
    return entry;
}

// A local map's stored depth at texel `t` of `mip` (-1 where no resident page holds it; `t` is
// clamped to the map).
float vsm_local_depth_at(VsmParams* p, uint table, uint map, uint mip, int2 t) {
    int side = int(VSM_LOCAL_TEXELS >> mip);
    t = clamp(t, int2(0, 0), int2(side - 1, side - 1));
    uint e = vsm_local_entry(p, table, map, mip, uint2(t) / VSM_PAGE_TEXELS);
    if (!vsm_resident(e)) { return -1.0; }
    return asfloat(vsm_word(p, vsm_physical(e) - 1, uint2(t % int(VSM_PAGE_TEXELS)))[0]);
}

// Distance from the light of reverse-Z depth `d` in a local map reaching `range` (`local::map`'s
// projection: `near` at depth 1, the range at 0).
float vsm_local_distance(float d, float near, float range) {
    return range * near / max(d * (range - near) + near, 1e-6);
}

// Whether stored depth `d` blocks a receiver at reverse-Z depth `depth` (linear `recv`, metres along
// the map's axis) from a tap `slack` metres nearer the light than the receiver's plane may reach
// there (M10 10.4: the receiver's slope over a wide kernel, so the floor doesn't shadow itself).
bool vsm_local_blocks(float d, float depth, float recv, float slack, float near, float range) {
    return d > depth && vsm_local_distance(d, near, range) < recv - slack;
}

// A sized local light's soft shadow (4.7d) at texel `st` of `mip` of `map`, the receiver at depth
// `depth`; `geo` = (receiver's distance from the light, texel size there, light radius, range),
// `near` the map's near plane;
// `slope` the receiver's tangent toward the light (each tap's depth bias grows with its distance).
float vsm_local_soft(VsmParams* p, uint table, uint map, uint mip, float2 st, float depth, float4 geo, float near, float slope, float turn) {
    uint n = max(p.soft.x, 1u);
    float recv = vsm_local_distance(depth, near, geo.w);
    float search = clamp(geo.z / geo.y, 1.0, VSM_SOFT_MAX_TEXELS);
    float blockers = 0.0;
    uint found = 0;
    for (uint i = 0; i < n; i++) {
        float2 o = vsm_vogel(i, n, turn) * search;
        float d = vsm_local_depth_at(p, table, map, mip, int2(floor(st + o)));
        if (vsm_local_blocks(d, depth, recv, length(o) * geo.y * slope, near, geo.w)) { blockers += vsm_local_distance(d, near, geo.w); found++; }
    }
    if (found == 0) { return 1.0; }
    float blocker = blockers / float(found);
    float penumbra = geo.z * max(recv - blocker, 0.0) / max(blocker, 1e-3); // metres at the receiver
    float width = clamp(penumbra / geo.y, 1.0, VSM_SOFT_MAX_TEXELS);
    float lit = 0.0;
    for (uint i = 0; i < n; i++) {
        float2 o = vsm_vogel(i, n, turn + 0.5) * width;
        float d = vsm_local_depth_at(p, table, map, mip, int2(floor(st + o)));
        lit += vsm_local_blocks(d, depth, recv, length(o) * geo.y * slope, near, geo.w) ? 0.0 : 1.0;
    }
    return lit / float(n);
}

// Shadow-map ray tracing for sized local lights (M10 10.4, ADR-0222; written from Epic's public
// virtual shadow map talks and documentation, no source): rays from the receiver toward points on
// the light's disc, each sampled from near the light back toward the receiver through the stored
// depth of the receiver's mip (`[render.vsm] smrt_rays`, `smrt_steps`). A sample in front of the
// stored depth records that surface and its slope per step; a sample behind it blocks the ray only
// when it is also behind the recorded surface extrapolated along that slope, so a ray passing
// behind a nearer occluder's silhouette (the penumbra) goes on while one crossing a surface (the
// umbra) stops. The light reaching the receiver is the fraction of rays that get through.

// How far toward the light a ray is sampled (the rest of the way is covered by the first
// sample's stored depth): samples stay within the 64 texels marked around sized lights' pixels.
static const float VSM_SMRT_REACH = 0.6;

// The local map an SMRT ray samples: the depth views, the map's view and index, the receiver's
// mip, the map's near plane, the light's range, and the depth tolerance (m).
struct VsmSmrtMap {
    uint views;
    uint view;
    uint map;
    uint mip;
    float near;
    float range;
    float eps;
};

// The texel of `world` at `m.mip` and its linear depth (along the map's axis, as
// `vsm_local_distance` returns); false outside the map or before its near plane.
bool vsm_smrt_project(VsmSmrtMap m, float3 world, out int2 t, out float depth) {
    float4 c = vsm_clip(m.views, m.view, world);
    depth = c.w;
    t = int2(floor(vsm_local_texel(c, m.mip)));
    int side = int(VSM_LOCAL_TEXELS >> m.mip);
    return c.w > m.near && all(t >= int2(0, 0)) && all(t < int2(side, side));
}

// One SMRT ray from `from` to `to`: 1 if it reaches the light, 0 if blocked. `steps` samples at
// t = REACH · u² for u from 1 toward 0 (denser near the receiver, where contact shadows are),
// shifted by `jitter` of a step.
float vsm_smrt_ray(VsmParams* p, uint table, VsmSmrtMap m, float3 from, float3 to, uint steps, float jitter) {
    float last = -1.0;     // the last stored surface the ray was in front of (-1: none yet)
    float slope = 0.0;     // its change per step
    float since = 0.0;     // steps since it was seen
    float previous = -1.0; // the ray's depth at the previous sample
    for (uint k = 0; k < steps; k++) {
        float u = 1.0 - (float(k) + jitter) / float(steps);
        int2 t;
        float depth;
        if (!vsm_smrt_project(m, lerp(from, to, VSM_SMRT_REACH * u * u), t, depth)) { continue; }
        float d = vsm_local_depth_at(p, table, m.map, m.mip, t);
        if (d < 0.0) { continue; }
        float stored = vsm_local_distance(d, m.near, m.range);
        float step = previous < 0.0 ? 0.0 : abs(depth - previous);
        previous = depth;
        since += 1.0;
        if (stored >= depth - m.eps) {
            float limit = 2.0 * step + m.eps;
            slope = last < 0.0 ? 0.0 : clamp((stored - last) / since, -limit, limit);
            last = stored;
            since = 0.0;
            continue;
        }
        if (last < 0.0 || depth > last + slope * since + m.eps * (1.0 + since)) { return 0.0; }
    }
    return 1.0;
}

// The fraction of a sized local light (centre `centre`, radius `radius`) reaching `from` (the
// receiver offset by the biases) by SMRT; `turn` rotates the rays and shifts their samples.
float vsm_local_smrt(VsmParams* p, uint table, VsmSmrtMap m, float3 from, float3 centre, float radius, float turn) {
    uint rays = max(p.soft.w & 0xFFu, 1u);
    uint steps = max((p.soft.w >> 8) & 0xFFu, 1u);
    float3 w = normalize(centre - from);
    float3 a = abs(w.y) < 0.99 ? float3(0.0, 1.0, 0.0) : float3(1.0, 0.0, 0.0);
    float3 u = normalize(cross(a, w));
    float3 v = cross(w, u);
    float lit = 0.0;
    for (uint i = 0; i < rays; i++) {
        float2 q = vsm_vogel(i, rays, turn) * radius;
        float jitter = frac(turn + float(i) * 0.618034);
        lit += vsm_smrt_ray(p, table, m, from, centre + u * q.x + v * q.y, steps, jitter);
    }
    return lit / float(rays);
}

// Where a receiver at `world` (normal `n`, `to_light` toward it) reads slot `slot`'s local light
// (M4 4.7c): its map at the pixel's mip, walking to coarser mips while the page isn't resident, the
// receiver offset along the normal and toward the light in texels (false outside the light or
// where no mip holds it).
struct VsmLocalTap { uint map; uint mip; float dist; float texel; float2 st; int2 base; int side; uint2 page; uint centre; float depth; uint view; float tan_theta; float3 from; };

bool vsm_local_tap(Frame* frame, uint slot, float3 world, float3 n, float3 to_light, out VsmLocalTap t) {
    t.map = 0; t.mip = 0; t.dist = 0.0; t.texel = 0.0; t.st = float2(0.0); t.base = int2(0);
    t.side = 1; t.page = uint2(0); t.centre = 0; t.depth = 0.0; t.view = 0; t.tan_theta = 0.0; t.from = world;
    if (frame.vsm.x == 0) { return false; }
    VsmParams* p = vsm_params(frame.vsm.y);
    uint table = frame.vsm.z;
    uint views = frame.vsm.x - 1;
    VsmLocal l = vsm_local(p, slot);
    uint map;
    float dist;
    if (!vsm_local_map(l, world, map, dist)) { return false; }
    float fov = asfloat(l.info.z);
    float footprint = p.choice.z > 0.0 ? distance(world, p.eye.xyz) * p.choice.z : p.choice.w;
    uint view = vsm_local_header(p).y + map;
    int k = int(l.info.w);
    float nol = saturate(dot(n, to_light));
    float tan_theta = min(sqrt(1.0 - nol * nol) / max(nol, 1e-3), 10.0);
    for (uint mip = vsm_local_pixel_mip(l, footprint, dist, p.choice.y); mip < VSM_LOCAL_MIPS; mip++) {
        float texel = 2.0 * dist * tan(fov * 0.5) / float(VSM_LOCAL_TEXELS) * exp2(float(mip));
        float3 offset = world + n * l.bias.y * texel;
        float2 st = vsm_local_texel(vsm_clip(views, view, offset), mip) - 0.5;
        int side = int(VSM_LOCAL_TEXELS >> mip);
        int2 base = clamp(int2(floor(st)), int2(0, 0), int2(side - 1, side - 1));
        uint2 page = uint2(base) / VSM_PAGE_TEXELS;
        uint centre = vsm_local_entry(p, table, map, mip, page);
        if (!vsm_resident(centre)) { continue; }
        float3 from = offset + to_light * texel * (l.bias.x + slope_reach(float(k), l.bias.y, nol) * tan_theta);
        float4 cd = vsm_clip(views, view, from);
        t.view = view; t.tan_theta = tan_theta; t.from = from;
        t.map = map; t.mip = mip; t.dist = dist; t.texel = texel; t.st = st; t.base = base;
        t.side = side; t.page = page; t.centre = centre;
        t.depth = saturate(cd.z / cd.w);
        return true;
    }
    return false;
}

// The physical page holding PCF tap `at.base + d` (clamped to the map; the centre page's, the tap
// clamped to it, where the tap's own page isn't resident) and the tap's texel in it.
uint vsm_local_tap_page(VsmParams* p, uint table, VsmLocalTap at, int2 d, out uint2 local) {
    int2 t = clamp(at.base + d, int2(0, 0), int2(at.side - 1, at.side - 1));
    uint entry = vsm_local_entry(p, table, at.map, at.mip, uint2(t) / VSM_PAGE_TEXELS);
    if (!vsm_resident(entry)) {
        entry = at.centre;
        int2 lo = int2(at.page) * int(VSM_PAGE_TEXELS);
        t = clamp(t, lo, lo + int(VSM_PAGE_TEXELS) - 1);
    }
    local = uint2(t % int(VSM_PAGE_TEXELS));
    return vsm_physical(entry) - 1;
}

// The PCF of `vsm_local_shadow` within one page of `texels`: round texel `c`, `f` past its centre,
// `k` texels out, read four texels at a time.
float vsm_page_pcf(uint* texels, int2 c, float2 f, int k, float depth) {
    uint4* fours = (uint4*)texels;
    int first = (c.x - k) / 4;
    int last = (c.x + k + 1) / 4;
    float lit = 0.0;
    for (int dy = -k; dy <= k + 1; dy++) {
        float wy = dy == -k ? 1.0 - f.y : (dy == k + 1 ? f.y : 1.0);
        uint y = uint(c.y + dy);
        uint row = (y / 4) * VSM_PAGE_TEXELS + y % 4;
        for (int q = first; q <= last; q++) {
            // The kernel's weights along x: 1 - f.x and f.x at its ends, 1 between, 0 past them.
            float4 d = float4(int4(0, 1, 2, 3) + q * 4 - c.x);
            float4 wx = min(saturate(d + float(k) + 1.0 - f.x), saturate(float(k) + 1.0 + f.x - d));
            lit += wy * dot(wx, select(asfloat(fours[row + uint(q) * 4]) <= depth, float4(1.0), float4(0.0)));
        }
    }
    float width = float(2 * k + 1);
    return lit / (width * width);
}

// Fraction of slot `slot`'s local light reaching `world` (normal `n`, `to_light` toward it; M4
// 4.7c): PCF at `vsm_local_tap`'s mip in its texels with per-tap pages clamped to the map; 1
// outside the light or where no mip holds it.
float vsm_local_shadow(Frame* frame, uint slot, float3 world, float3 n, float3 to_light, float2 px) {
    VsmLocalTap at;
    if (!vsm_local_tap(frame, slot, world, n, to_light, at)) { return 1.0; }
    VsmParams* p = vsm_params(frame.vsm.y);
    uint table = frame.vsm.z;
    VsmLocal l = vsm_local(p, slot);
    int k = int(l.info.w);
    float radius = l.bias.z;
    if (radius > 0.0 && p.soft.w != 0) {
        VsmSmrtMap m = { frame.vsm.x - 1, at.view, at.map, at.mip, vsm_local_near(l), l.position_range.w, at.texel * max(l.bias.x, 1.0) };
        return vsm_local_smrt(p, table, m, at.from, l.position_range.xyz, radius, vsm_ign(px, p.soft.z));
    }
    if (radius > 0.0) {
        return vsm_local_soft(p, table, at.map, at.mip, at.st, at.depth, float4(at.dist, at.texel, radius, l.position_range.w), vsm_local_near(l), at.tan_theta, vsm_ign(px, p.soft.z));
    }
    float2 f = at.st - float2(at.base);
    // Most kernels lie within the centre's page: no tap looks its own up then.
    int2 within = at.base - int2(at.page) * int(VSM_PAGE_TEXELS);
    if (all(within >= k) && all(within + k + 1 < int(VSM_PAGE_TEXELS))) {
        return vsm_page_pcf(vsm_word(p, vsm_physical(at.centre) - 1, uint2(0)), within, f, k, at.depth);
    }
    // Across an edge: the kernel's (at most four) pages, looked up once each.
    int2 top = int2(at.side - 1);
    int2 lo = clamp(at.base - k, int2(0), top) / int(VSM_PAGE_TEXELS);
    int2 hi = clamp(at.base + k + 1, int2(0), top) / int(VSM_PAGE_TEXELS);
    uint4 pages = uint4(vsm_local_entry(p, table, at.map, at.mip, uint2(lo)),
                        lo.x == hi.x ? 0 : vsm_local_entry(p, table, at.map, at.mip, uint2(hi.x, lo.y)),
                        lo.y == hi.y ? 0 : vsm_local_entry(p, table, at.map, at.mip, uint2(lo.x, hi.y)),
                        any(lo == hi) ? 0 : vsm_local_entry(p, table, at.map, at.mip, uint2(hi)));
    int2 centre = int2(at.page) * int(VSM_PAGE_TEXELS);
    float lit = 0.0;
    for (int dy = -k; dy <= k + 1; dy++) {
        float wy = dy == -k ? 1.0 - f.y : (dy == k + 1 ? f.y : 1.0);
        for (int dx = -k; dx <= k + 1; dx++) {
            float wx = dx == -k ? 1.0 - f.x : (dx == k + 1 ? f.x : 1.0);
            int2 t = clamp(at.base + int2(dx, dy), int2(0), top);
            bool2 far = t / int(VSM_PAGE_TEXELS) != lo;
            uint entry = far.y ? (far.x ? pages.w : pages.z) : (far.x ? pages.y : pages.x);
            // Not resident: the centre's page, the tap clamped to it.
            if (!vsm_resident(entry)) {
                entry = at.centre;
                t = clamp(t, centre, centre + int(VSM_PAGE_TEXELS) - 1);
            }
            float stored = asfloat(vsm_word(p, vsm_physical(entry) - 1, uint2(t % int(VSM_PAGE_TEXELS)))[0]);
            lit += wx * wy * (stored <= at.depth ? 1.0 : 0.0);
        }
    }
    float width = float(2 * k + 1);
    return lit / (width * width);
}

// Whether slot `slot`'s light has a transmittance layer (M10 10.3: its `VsmLocal` bias.w).
bool local_layered(Frame* frame, uint slot) {
    return frame.layer.y != 0 && frame.vsm.x != 0 && vsm_local(vsm_params(frame.vsm.y), slot).bias.w < 0.0;
}

// The light slot `slot`'s transmittance layer lets through to `world` (M10 10.3), over
// `vsm_local_shadow`'s taps; exactly 1 where no blended caster stands before it.
float3 vsm_local_through(Frame* frame, uint slot, float3 world, float3 n, float3 to_light) {
    VsmLocalTap at;
    if (!vsm_local_tap(frame, slot, world, n, to_light, at)) { return float3(1.0); }
    VsmParams* p = vsm_params(frame.vsm.y);
    int k = int(vsm_local(p, slot).info.w);
    float2 f = at.st - float2(at.base);
    float3 absorbed = float3(0.0);
    for (int dy = -k; dy <= k + 1; dy++) {
        float wy = dy == -k ? 1.0 - f.y : (dy == k + 1 ? f.y : 1.0);
        for (int dx = -k; dx <= k + 1; dx++) {
            float wx = dx == -k ? 1.0 - f.x : (dx == k + 1 ? f.x : 1.0);
            uint2 local;
            uint physical = vsm_local_tap_page(p, frame.vsm.z, at, int2(dx, dy), local);
            absorbed += wx * wy * layer_absorbed(frame, physical, local, at.depth);
        }
    }
    float width = float(2 * k + 1);
    return 1.0 - absorbed / (width * width);
}

// Fraction of sunlight reaching `world` (1 outside the cascades). Reverse-Z: a texel closer to the
// light than the receiver stores a larger depth. Filtered PCF: a box of bilinear compares. Bias:
// constant + normal offset + slope-scaled, so the whole PCF footprint clears the receiver plane.
// The shadow cascade covering `world`, or the cascade count when none does.
uint cascade_of(Frame* frame, float3 world) {
    uint count = uint(frame.shadow.w);
    if (count == 0) { return 0; }
    float view_z = -xform(frame.view, float4(world, 1.0)).z;
    uint c = 0;
    while (c + 1 < count && view_z > frame.splits[c]) { c++; }
    return view_z > frame.splits[count - 1] ? count : c;
}

// Where a receiver at `world` reads the cascades: its cascade, texel position and biased depth
// (false outside the cascades); `slope` is tan θ to the light (M21 21.44's wider filters).
struct CsmTap { uint c; float depth; float res; float2 base; float2 f; int k; float slope; };

bool csm_tap(Frame* frame, float3 world, float3 n, float3 to_light, out CsmTap t) {
    return csm_tap_in(frame, cascade_of(frame, world), world, n, to_light, t);
}

// `csm_tap` in cascade `c` (false when `world` lies outside it).
bool csm_tap_in(Frame* frame, uint c, float3 world, float3 n, float3 to_light, out CsmTap t) {
    uint count = uint(frame.shadow.w);
    t.c = c;
    t.depth = 0.0; t.res = 0.0; t.base = float2(0.0); t.f = float2(0.0); t.k = 0; t.slope = 0.0;
    if (t.c >= count) { return false; }
    float3 p = world + n * frame.shadow.y * frame.texel[t.c];
    float4 clip = cascade_xform(frame, t.c, float4(p, 1.0));
    float2 uv = clip.xy * float2(0.5, -0.5) + 0.5;
    if (any(uv < 0.0) || any(uv > 1.0) || clip.z < 0.0 || clip.z > 1.0) { return false; }
    float nol = saturate(dot(n, to_light));
    float tan_theta = min(sqrt(1.0 - nol * nol) / max(nol, 1e-3), 10.0);
    float slope = frame.texel[t.c] * slope_reach(frame.shadow.z, frame.shadow.y, nol) * tan_theta;
    t.depth = clip.z + (frame.shadow.x + slope) / frame.depth_range[t.c];
    t.res = frame.shadow_res.x;
    float2 st = uv * t.res - 0.5;
    t.base = floor(st);
    t.f = st - t.base;
    t.k = int(frame.shadow.z);
    t.slope = tan_theta;
    return true;
}

// The cascade covering `world`, and in its far `transition` fraction the next cascade's weight
// (`CascadeSettings::blend_start`; M21 21.44).
uint cascade_blend(Frame* frame, float3 world, out float next) {
    uint c = cascade_of(frame, world);
    next = 0.0;
    if (c + 1 >= uint(frame.shadow.w) || frame.shadow_soft.y <= 0.0) { return c; }
    float view_z = -xform(frame.view, float4(world, 1.0)).z;
    float near = c == 0 ? frame.cluster_depth.x : frame.splits[c - 1];
    float far = frame.splits[c];
    float start = far - (far - near) * frame.shadow_soft.y;
    next = saturate((view_z - start) / max(far - start, 1e-4));
    return c;
}

// The widest CSM penumbra, in texels.
static const float CSM_SOFT_MAX_TEXELS = 32.0;
static const uint CSM_SOFT_TAPS = 16;

// A stable rotation for the soft filter's taps at `world` (no screen noise, so stills repeat).
float csm_turn(float3 world) { return frac(dot(floor(world * 256.0), float3(0.0671, 0.00583, 0.1131))); }

// The sun's soft shadow in the cascades (M21 21.44; `vsm_sun_soft`'s PCSS for CSM): with the
// sun's angular radius a blocker search sets the penumbra from the gap to the blockers; the
// filter is the PCF kernel's radius at least, scaled by `softness` (Godot's `shadow_blur`).
float csm_soft(Frame* frame, CsmTap at, Texture2D<float4> map, float3 world) {
    float soft = frame.shadow_soft.x;
    float tan_r = frame.shadow_soft.z;
    float texel = frame.texel[at.c];
    float2 st = at.base + at.f;
    float turn = csm_turn(world);
    int hi = int(at.res) - 1;
    float width = float(at.k) + 0.5;
    if (tan_r > 0.0) {
        float search = clamp(tan_r * 8.0 / texel, 1.0, CSM_SOFT_MAX_TEXELS);
        float blockers = 0.0;
        uint found = 0;
        for (uint i = 0; i < CSM_SOFT_TAPS; i++) {
            int2 q = clamp(int2(floor(st + vsm_vogel(i, CSM_SOFT_TAPS, turn) * search)), int2(0), int2(hi));
            float d = map.Load(int3(q, 0)).r;
            if (d > at.depth) { blockers += d; found++; }
        }
        if (found == 0) { return 1.0; }
        float gap = (blockers / float(found) - at.depth) * frame.depth_range[at.c];
        width = max(width, gap * tan_r / texel);
    }
    width = min(width * soft, CSM_SOFT_MAX_TEXELS);
    // A wider footprint needs the slope bias across it.
    float depth = at.depth + texel * max(width - float(at.k) - 1.0, 0.0) * at.slope / frame.depth_range[at.c];
    float lit = 0.0;
    for (uint i = 0; i < CSM_SOFT_TAPS; i++) {
        int2 q = clamp(int2(floor(st + 0.5 + vsm_vogel(i, CSM_SOFT_TAPS, turn + 0.5) * width)), int2(0), int2(hi));
        lit += map.Load(int3(q, 0)).r <= depth ? 1.0 : 0.0;
    }
    return lit / float(CSM_SOFT_TAPS);
}

// Fraction of sunlight reaching `world` in cascade `c` (1 outside it): PCF, or `csm_soft` when
// the sun has a size or the filter a softness other than 1.
float csm_shadow_in(Frame* frame, uint c, float3 world, float3 n, float3 to_light) {
    CsmTap at;
    if (!csm_tap_in(frame, c, world, n, to_light, at)) { return 1.0; }
    int k = at.k;
    Texture2D<float4> map = g_textures.tex[NonUniformResourceIndex(in_table(frame.shadow_tex[at.c]))];
    if (frame.shadow_soft.z > 0.0 || frame.shadow_soft.x != 1.0) { return csm_soft(frame, at, map, world); }
    float lit = 0.0;
    for (int dy = -k; dy <= k + 1; dy++) {
        float wy = dy == -k ? 1.0 - at.f.y : (dy == k + 1 ? at.f.y : 1.0);
        for (int dx = -k; dx <= k + 1; dx++) {
            float wx = dx == -k ? 1.0 - at.f.x : (dx == k + 1 ? at.f.x : 1.0);
            int2 texel = clamp(int2(at.base) + int2(dx, dy), int2(0), int2(int(at.res) - 1));
            float stored = map.Load(int3(texel, 0)).r;
            lit += wx * wy * (stored <= at.depth ? 1.0 : 0.0);
        }
    }
    float side = float(2 * k + 1);
    return lit / (side * side);
}

// Fraction of sunlight reaching `world` through the cascades, blended into the next cascade over
// the transition band (M21 21.44).
float sun_shadow(Frame* frame, float3 world, float3 n, float3 to_light) {
    float next;
    uint c = cascade_blend(frame, world, next);
    float lit = csm_shadow_in(frame, c, world, n, to_light);
    if (next > 0.0) { lit = lerp(lit, csm_shadow_in(frame, c + 1, world, n, to_light), next); }
    return lit;
}

// The light the cascades' transmittance layer lets through to `world` (M10 10.3), over
// `sun_shadow`'s taps; exactly 1 where no blended caster stands before it.
float3 csm_sun_through(Frame* frame, float3 world, float3 n, float3 to_light) {
    CsmTap at;
    if (!csm_tap(frame, world, n, to_light, at)) { return float3(1.0); }
    int k = at.k;
    Texture2D<float4> depths = g_textures.tex[NonUniformResourceIndex(in_table(frame.layer_depth[at.c]))];
    Texture2D<float4> optical = g_textures.tex[NonUniformResourceIndex(in_table(frame.layer_optical[at.c]))];
    float3 absorbed = float3(0.0);
    for (int dy = -k; dy <= k + 1; dy++) {
        float wy = dy == -k ? 1.0 - at.f.y : (dy == k + 1 ? at.f.y : 1.0);
        for (int dx = -k; dx <= k + 1; dx++) {
            float wx = dx == -k ? 1.0 - at.f.x : (dx == k + 1 ? at.f.x : 1.0);
            int2 texel = clamp(int2(at.base) + int2(dx, dy), int2(0), int2(int(at.res) - 1));
            if (depths.Load(int3(texel, 0)).r > at.depth) {
                absorbed += wx * wy * (1.0 - layer_light(optical.Load(int3(texel, 0)).rgb));
            }
        }
    }
    float side = float(2 * k + 1);
    return 1.0 - absorbed / (side * side);
}

// The light the sun's transmittance layer lets through to `world` (M10 10.3): VSM's or the
// cascades', as the shadow is read; call only when the sun has one (`frame.layer.x`).
float3 sun_through(Frame* frame, float3 world, float3 n, float3 to_light) {
    return frame.vsm.x != 0 ? vsm_sun_through(frame, world, n, to_light) : csm_sun_through(frame, world, n, to_light);
}

uint env_level(Frame* frame, uint i) { return i < 4 ? frame.env_a[i] : frame.env_b[i - 4]; }

// The prefiltered level `level` in direction `dir`. Levels are separate textures and the level
// varies per pixel (with roughness), so this loops over them with a uniform index and samples only
// the pixel's own: lavapipe faults when one sample reads a different texture per pixel.
float3 env_sample(Frame* frame, uint level, float3 dir) {
    float2 uv = float2(0.5 + atan2(dir.x, -dir.z) / (2.0 * PI), acos(clamp(dir.y, -1.0, 1.0)) / PI);
    float3 color = float3(0.0);
    for (uint k = 0; k < uint(frame.ibl.y); k++) {
        if (k == level) {
            color = g_textures.tex[in_table(env_level(frame, k))].SampleLevel(g_textures.samplers[SAMPLER_LINEAR_REPEAT], uv, 0).rgb;
        }
    }
    return color;
}

// The diffuse ambient irradiance at `n`, exposed (the ambient light's SH9, M21 21.44).
float3 sh_irradiance(Frame* frame, float3 n) { return sh9_irradiance(frame.sh, n); }

struct SkyPush { uint frame; };
struct SkyOut { float4 position : SV_Position; float2 ndc : NDC; };

[shader("vertex")]
SkyOut sky_vs(uint vid : SV_VertexID) {
    float2 uv = float2((vid << 1) & 2, vid & 2);
    SkyOut o;
    o.ndc = uv * 2.0 - 1.0;
    o.position = float4(o.ndc, 0.0, 1.0);
    return o;
}

// The view ray through NDC `ndc`, from unprojecting it at two depths (perspective or ortho).
float3 sky_direction(Frame* frame, float2 ndc) {
    float4 near = xform(frame.inv_view_proj, float4(ndc, 1.0, 1.0));
    float4 far = xform(frame.inv_view_proj, float4(ndc, 0.5, 1.0));
    return normalize(far.xyz / far.w - near.xyz / near.w);
}

// Toward the sun (zero without one).
float3 toward_sun(Frame* frame) {
    float3 d = frame.light_dir.xyz;
    return dot(d, d) > 0.0 ? -normalize(d) : float3(0.0);
}

// Height fog's rows.
HeightFogRows height_fog_of(Frame* frame) {
    HeightFogRows f = { frame.height_fog[0], frame.height_fog[1], frame.height_fog[2], frame.height_fog[3], frame.height_fog[4], frame.height_fog[5] };
    return f;
}

// The sky (or background) `sky` toward `dir` at pixel `px` seen through the fog: the froxel
// volume's whole depth (the sky lies past its reach), then height fog at infinity scaled by its
// sky affect (M21 21.44); the lit view only.
float3 sky_fogged(Frame* frame, float2 px, float3 dir, float3 sky) {
    if (frame.debug.x != 0) { return sky; }
    HeightFogRows f = height_fog_of(frame);
    float3 clear = sky;
    if (frame.fog.x != 0) {
        // The froxel volume's share over the sky (M21 21.99, `volumetric_sky_affect`).
        float3 far = fog_apply_far(frame.fog.x - 1, px / frame.screen.xy, sky);
        float affect = height_fog_on(f) ? f.f.y : 1.0;
        sky = affect < 1.0 ? lerp(sky, far, affect) : far;
    }
    return height_fog_apply(f, frame.eye.xyz, dir, FOG_SKY, toward_sun(frame), float4(clear, 1.0), sky, 1.0);
}

// The sky's light along unit `dir` that height fog's sky-colour blend reaches toward (M21 21.99,
// Godot's aerial perspective): the environment's prefiltered light, blurrier nearer (sharp at the
// far plane), exposed; w 0 without an environment.
float4 fog_sky_light(Frame* frame, float3 dir, float dist) {
    if (frame.ibl.w < 0.5 || height_fog_of(frame).f.x <= 0.0) { return float4(0.0); }
    float roughness = 1.0 - saturate(dist / max(frame.cluster_depth.y, 1e-3));
    return float4(prefiltered(frame, dir, roughness) * frame.ambient.rgb, 1.0);
}

// The sky is infinitely far: only the camera's rotation moves it.
float2 sky_motion(Frame* frame, float3 dir) {
    return clip_uv(xform(frame.view_proj, float4(dir, 0.0))) - clip_uv(xform(frame.prev_view_proj, float4(dir, 0.0)));
}

[shader("fragment")]
ForwardOut sky_fs(SkyOut i, uniform SkyPush push) {
    Frame* frame = (Frame*)g_buffers.ptr[push.frame];
    float3 dir = sky_direction(frame, i.ndc);
    ForwardOut o;
    float3 sky = frame.background.w != 0.0 ? frame.background.rgb : env_sample(frame, 0, dir) * frame.ibl.x;
    o.color = float4(sky_fogged(frame, i.position.xy, dir, sky), 0.0); // alpha: not reactive
    o.motion = sky_motion(frame, dir);
    return o;
}

// The `hzb` view (M4 4.4b): the HZB's finest level under each pixel as grey (brighter: nearer, the
// fourth root of the reverse-Z depth); black when the frame has none. Drawn last in pass 2.
[shader("fragment")]
ForwardOut hzb_view_fs(SkyOut i, uniform SkyPush push) {
    Frame* frame = (Frame*)g_buffers.ptr[push.frame];
    ForwardOut o;
    o.motion = float2(0.0, 0.0);
    o.color = float4(0.0, 0.0, 0.0, 1.0);
    if (frame.debug.z != 0) {
        uint2 t = uint2(i.position.xy) / 2;
        float depth = asfloat(g_buffers.ptr[frame.debug.z - 1][t.y * frame.debug.w + t.x]);
        o.color = float4(float3(pow(saturate(depth), 0.25)), 1.0);
    }
    return o;
}

float4 sample_or(uint tex, float2 uv, float4 fallback) {
    if (tex == NO_TEXTURE) { return fallback; }
    return g_textures.tex[NonUniformResourceIndex(in_table(tex))].SampleBias(material_sampler(tex), uv, g_mip_bias);
}

// Texture `tex` at mip level `lod` (M21 21.52; no derivatives, so vertices may read it).
float4 sample_level_or(uint tex, float2 uv, float lod, float4 fallback) {
    if (tex == NO_TEXTURE) { return fallback; }
    return g_textures.tex[NonUniformResourceIndex(in_table(tex))].SampleLevel(material_sampler(tex), uv, lod);
}

// Texture `tex` with explicit UV gradients `dx`, `dy` (M21 21.52).
float4 sample_grad_or(uint tex, float2 uv, float2 dx, float2 dy, float4 fallback) {
    if (tex == NO_TEXTURE) { return fallback; }
    return g_textures.tex[NonUniformResourceIndex(in_table(tex))].SampleGrad(material_sampler(tex), uv, dx, dy);
}

// Whether the fragment being shaded is a front face (M21 21.64): the fragment entries set it from
// `SV_IsFrontFace`; passes without faces keep the front.
static bool g_front = true;

// Texture `tex`'s size at mip level `lod` (M21 21.64); 1 × 1 without one.
uint2 size_of_tex(uint tex, uint lod) {
    if (tex == NO_TEXTURE) { return uint2(1); }
    uint w, h, levels;
    g_textures.tex[NonUniformResourceIndex(in_table(tex))].GetDimensions(lod, w, h, levels);
    return uint2(w, h);
}

// Texture `tex`'s texel `texel` at mip level `lod`, unfiltered (M21 21.64).
float4 load_or(uint tex, int2 texel, uint lod, float4 fallback) {
    if (tex == NO_TEXTURE) { return fallback; }
    return g_textures.tex[NonUniformResourceIndex(in_table(tex))].Load(int3(texel, int(lod)));
}

// The bindless textures, as `material.slang` reads a slot (`read_slot`).
struct BindlessTexels : ITexels {
    float4 texel(uint tex, float2 uv) { return sample_or(tex, uv, float4(1.0)); }
};

// Texture `tex` of the material at `rows` read at `at` through UV entry `entry` and projection
// `pr` (M5 5.0); `fallback` without a texture.
float4 read_tex(uint4* rows, uint tex, uint entry, Projection pr, UvPoint at, float4 fallback) {
    if (tex == NO_TEXTURE) { return fallback; }
    BindlessTexels texels;
    return read_slot(texels, tex, slot_uv(rows, entry), pr, at);
}


// ---- Albedo tables: (N·V, roughness) with the first and last texels on 0 and 1, like
// `dfg::bilinear`. Half 0 holds the split sum (A, B) and the direct lobe's (A, B); half 1 the
// sheen albedo.
float4 albedo_tables(uint table, uint half, float nov, float roughness) {
    float x = saturate(nov) * (TABLE_SIZE - 1.0);
    float y = saturate(roughness) * (TABLE_SIZE - 1.0);
    float2 uv = float2((x + 0.5 + float(half) * TABLE_SIZE) / (2.0 * TABLE_SIZE), (y + 0.5) / TABLE_SIZE);
    return g_textures.tex[table].SampleLevel(g_textures.samplers[SAMPLER_LINEAR_CLAMP], uv, 0);
}

float2 split_sum(Frame* frame, float nov, float roughness) { return albedo_tables(frame.env_b.z, 0, nov, roughness).xy; }
// The material module's albedo tables, read from the frame's table texture. It holds the texture's
// index, not the frame pointer: Slang spills a pointer field passed to a generic into an undecorated
// SPIR-V variable, which Vulkan refuses (`tests/spirv.rs`).
struct FrameTables : IAlbedoTables {
    uint table;
    float2 direct_albedo(float nov, float roughness) { return albedo_tables(table, 0, nov, roughness).zw; }
    float sheen_albedo(float nov, float roughness) { return albedo_tables(table, 1, nov, roughness).x; }
};
FrameTables tables_of(Frame* frame) { FrameTables t; t.table = frame.env_b.z; return t; }

// ---- The program's shape (`shape.rs`). A pipeline variant per layered shape defines it, so the
// interpreter unrolls and its stack, closures and feature branches resolve at compile time. Without
// defines the shader runs one-slab programs, reading the slab's features from its rows.
#ifndef SHAPE_OPS
#define SHAPE_OPS 1
#define SHAPE_KINDS 0
#define SHAPE_SLABS 0
#define SHAPE_CLOSURES 1
#define SHAPE_LAYERED 0
#endif
static const uint SHAPE_KIND[SHAPE_OPS] = { SHAPE_KINDS };
static const uint SHAPE_SLAB[SHAPE_OPS] = { SHAPE_SLABS };
// Light-side transmittance only matters under a vertical layer.
static const bool LAYERED = SHAPE_LAYERED != 0;
#ifdef SHAPE_FEATURES
static const uint SHAPE_FEATURE[SHAPE_CLOSURES] = { SHAPE_FEATURES };
#endif

// Closure k's feature bits, given its rows.
uint closure_features(uint4* r, uint k) {
#ifdef SHAPE_FEATURES
    return SHAPE_FEATURE[k];
#else
    return r[3].w;
#endif
}

// The fragment's closures (thread-private), loaded once and read by every program run, so the
// light loops don't copy them.
static Closure g_closures[SHAPE_CLOSURES];

// ---- The fragment's texture point (M5 5.0), set by `begin_surface` before any texture read.
static UvPoint g_at;
// Where the fragment's instance is: the push's instances buffer and its index there.
static uint g_instances = 0;
static uint g_instance = 0;
// The fragment's pixel position (M21 21.15; the viewport's first pixel's centre outside
// `begin_surface`'s passes, e.g. the vertex stage and shadow casters).
static float2 g_pixel = float2(0.5);

// Fills `g_at` for fragment `i` drawn from the push's `instances` (the object-space normal is
// Mᵀ n: normals move by the inverse transpose).
void begin_surface(VsOut i, uint instances) {
    g_instances = instances;
    g_instance = i.instance;
    Instance* inst = ((Instance*)g_buffers.ptr[instances]) + i.instance;
    float3 n = i.normal;
    g_at.uv0 = i.uv.xy;
    g_at.uv1 = i.uv.zw;
    g_at.world = i.world;
    g_at.world_normal = n;
    g_at.object = i.object;
    g_at.object_normal = float3(dot(inst.model[0].xyz, n), dot(inst.model[1].xyz, n), dot(inst.model[2].xyz, n));
    g_at.tangent = i.tangent;
    g_at.color = i.color;
    g_at.custom0 = i.custom0;
    g_at.custom1 = i.custom1;
    g_at.custom2 = i.custom2;
    g_at.custom3 = i.custom3;
    g_pixel = i.position.xy;
}

// An unpacked tangent-space normal-map texel with strength `scale` applied.
float3 unpack_normal(float4 t, float scale) {
    float3 tn = t.xyz * 2.0 - 1.0;
    tn.xy *= scale;
    return tn;
}

// The vertex tangent frame (MikkTSpace on uv0) applied to `tn`.
float3 tangent_normal(VsOut i, float3 n, float3 tn) {
    float3 t = normalize(i.tangent.xyz - n * dot(n, i.tangent.xyz));
    float3 b = cross(n, t) * i.tangent.w;
    return normalize(t * tn.x + b * tn.y + n * tn.z);
}

// A tangent frame from the derivatives of `uv` over the surface (Schüler 2013), for maps read
// through another set or a transform: tangent along +u, bitangent along -v (V runs down the
// texture, as glTF's; the vertex frame's MikkTSpace bitangent points up it).
float3 derivative_normal(float3 world, float3 n, float2 uv, float3 tn) {
    float3 dp1 = ddx(world);
    float3 dp2 = ddy(world);
    float2 duv1 = ddx(uv);
    float2 duv2 = ddy(uv);
    float3 dp2perp = cross(dp2, n);
    float3 dp1perp = cross(n, dp1);
    // The frame's sign follows the screen's handedness (y runs down on Vulkan and Metal).
    float handed = dot(dp1, dp2perp) < 0.0 ? -1.0 : 1.0;
    float3 t = (dp2perp * duv1.x + dp1perp * duv2.x) * handed;
    float3 b = -(dp2perp * duv1.y + dp1perp * duv2.y) * handed;
    float scale = rsqrt(max(max(dot(t, t), dot(b, b)), 1e-20));
    return normalize(t * scale * tn.x + b * scale * tn.y + n * tn.z);
}

// A triplanar normal map (`triplanar_normal`), in world space.
float3 triplanar_shading_normal(uint tex, SlotUv s, Projection pr, float scale) {
    bool object = (pr.flags & TRIPLANAR_OBJECT) != 0;
    float3 n = normalize(projection_normal(pr, g_at));
    float3 w = triplanar_weights(n, pr.sharpness);
    Projected c = triplanar_coords(projection_position(pr, g_at), pr.scale);
    float4 flat = float4(0.5, 0.5, 1.0, 1.0);
    float3 tx = unpack_normal(sample_or(tex, transform_uv(s, c.x), flat), scale);
    float3 ty = unpack_normal(sample_or(tex, transform_uv(s, c.y), flat), scale);
    float3 tz = unpack_normal(sample_or(tex, transform_uv(s, c.z), flat), scale);
    float3 m = triplanar_normal(n, tx, ty, tz, w, (pr.flags & TRIPLANAR_RNM) != 0);
    if (!object) { return m; }
    Instance* inst = ((Instance*)g_buffers.ptr[g_instances]) + g_instance;
    return normalize(xform(inst.normal, float4(m, 0.0)).xyz);
}

// The closure at `r` (of the material at `rows`): its normal map through its slot and projection.
float3 shading_normal(VsOut i, uint4* rows, uint4* r) {
    float3 n = normalize(i.normal);
    uint tex = r[7].z;
    if (tex == NO_TEXTURE) { return n; }
    float scale = asfloat(r[3].y);
    Projection pr = projection_of(r);
    SlotUv s = slot_uv(rows, r[8].z);
    if (projected(pr)) { return triplanar_shading_normal(tex, s, pr, scale); }
    float2 uv = transform_uv(s, s.set == 1 ? i.uv.zw : i.uv.xy);
    float3 tn = unpack_normal(sample_or(tex, uv, float4(0.5, 0.5, 1.0, 1.0)), scale);
    return r[8].z == NO_UV ? tangent_normal(i, n, tn) : derivative_normal(i.world, n, uv, tn);
}

// Closure `r` of the material at `rows`: factors, texels through each slot, and its normal.
// `k` is the closure's index (a shader graph's drives name closures by it).
Closure load_closure(Frame* frame, uint4* rows, uint4* r, VsOut i, bool front, float3 v, bool layered, uint features, uint k) {
    Closure c = closure_factors(r, features);
    Projection pr = projection_of(r);
    float4 one = float4(1.0);
    float4 emissive = read_tex(rows, r[6].w, r[9].x, pr, g_at, one);
    apply_texels(c, read_tex(rows, r[7].x, r[8].x, pr, g_at, one), emissive, read_tex(rows, r[7].y, r[8].y, pr, g_at, one));
    c.occlusion = lerp(1.0, read_tex(rows, r[7].w, r[8].w, pr, g_at, one).r, asfloat(r[3].z));
    float3 n = shading_normal(i, rows, r);
#ifdef SHAPE_SHADER
    n = drive_closure(c, rows, k, emissive.rgb, i, n);
#endif
    if (g_decaled) { apply_decals(frame, c, n, i); }
    n *= front ? 1.0 : -1.0;
    finish_closure(c, tables_of(frame), n, v, layered);
#ifdef SHAPE_LIGHT
    g_models[k] = light_model_of(r);
    take_full_diffuse(c, g_models[k]);
#endif
    return c;
}

#ifdef SHAPE_SHADER
// ---- Material shader graphs (ADR-0386): the generated `shader_run`, fed from the material's
// rows, and its drives applied as `MaterialProgram::driven` applies them on the CPU.
static const uint DRIVE_SRC[SHAPE_DRIVE_USES] = { SHAPE_DRIVE_SRC };
static const uint DRIVE_DST[SHAPE_DRIVE_USES] = { SHAPE_DRIVE_DST };
static const uint DRIVE_FIELD[SHAPE_DRIVE_USES] = { SHAPE_DRIVE_FIELD };

// The fragment's drive values, from `begin_shader` (after any discard).
static float4 g_drives[SHADER_DRIVE_SLOTS];

// The shader section's first row: per closure its emission and strength, then the textures, then
// the literal slots (`rows.rs`'s `shader_rows`).
uint shader_base(uint4* rows) { return 1 + rows[0].y + rows[0].x * CLOSURE_ROWS; }

// The material's rows by buffer index and row offset: a struct holding a pointer is refused on
// Vulkan (ADR-0088), so each read looks the buffer up.
struct MaterialData : IShaderData {
    uint buffer;
    uint offset;
    uint textures;
    uint slots;
    // The instance's block: its first row in `buffer` + 1 (0: none; M21 21.10).
    uint params;
    // A particle's custom data, which its instance custom data is (`particle` non-zero; M21
    // 21.47: Niagara's Dynamic Material Parameters).
    uint particle;
    float4 custom;
    uint4 row(uint n) { return ((uint4*)g_buffers.ptr[buffer])[offset + n]; }
    float4 slot(uint n) { return asfloat(row(slots + n)); }
    float4 sample(uint k, float2 uv) { return sample_or(row(textures + k / 4)[k % 4], uv, float4(1.0)); }
    float4 sample_level(uint k, float2 uv, float lod) { return sample_level_or(row(textures + k / 4)[k % 4], uv, lod, float4(1.0)); }
    float4 sample_grad(uint k, float2 uv, float2 dx, float2 dy) { return sample_grad_or(row(textures + k / 4)[k % 4], uv, dx, dy, float4(1.0)); }
    uint2 texture_size(uint k, uint lod) { return size_of_tex(row(textures + k / 4)[k % 4], lod); }
    float4 load(uint k, int2 texel, uint lod) { return load_or(row(textures + k / 4)[k % 4], texel, lod, float4(1.0)); }
    bool front_facing() { return g_front; }
    float4 instance(uint k) {
        if (particle != 0) { return k == 0 ? custom : float4(0.0); }
        return params == 0 ? float4(0.0) : asfloat(((uint4*)g_buffers.ptr[buffer])[params - 1 + k]);
    }
    // The scene reads' textures + 1 (0: none; M21 21.15): the colour copy and the opaque depth.
    uint color_copy;
    uint opaque_depth;
    float3 scene_color(float2 uv) {
        if (color_copy == 0) { return float3(0.0); }
        return g_textures.tex[in_table(color_copy - 1)].SampleLevel(g_textures.samplers[SAMPLER_LINEAR_CLAMP], uv, 0).rgb;
    }
    float scene_depth(float2 uv) {
        if (opaque_depth == 0) { return 0.0; }
        return g_textures.tex[in_table(opaque_depth - 1)].SampleLevel(g_textures.samplers[SAMPLER_NEAREST_CLAMP], uv, 0).r;
    }
};

// Whether this fragment may read the scene (M21 21.15): only the forward pass's translucent
// draws, drawn after the copy, do; every other pass (shadows, prepasses, captures) reads none.
static bool g_scene = false;

// Runs the graph of the material whose rows start at row `material` of buffer `materials` at
// point `at` of instance `inst`: every pass runs it so (ADR-0386).
void run_shader_at(Frame* frame, uint materials, uint material, UvPoint at, Instance* inst, out float4 d[SHADER_DRIVE_SLOTS]) {
    shader_run(shader_cx(frame, materials, material, at, inst), d);
}

// A float4x4 holding the columns `c` (a column per row: `mul(v, m)` is m · v).
float4x4 columns4(float4 c[4]) { return float4x4(c[0], c[1], c[2], c[3]); }

// The graph's context for the material at row `material` of buffer `materials` at point `at` of
// instance `inst` (its block, random and matrices), seen by the frame's camera at its time.
ShaderCx<MaterialData> shader_cx(Frame* frame, uint materials, uint material, UvPoint at, Instance* inst) {
    uint2 inst_data = instance_data(inst);
    float3x3 normal = float3x3(inst.normal[0].xyz, inst.normal[1].xyz, inst.normal[2].xyz);
    return shader_cx_of(frame, materials, material, at, inst_data.x >> 1, asfloat(inst_data.y), columns4(inst.model), normal);
}

// `shader_cx` for an instance whose parameter block (row + 1), random and matrices are given
// (a particle's are none, 0 and identity; M21 21.47).
ShaderCx<MaterialData> shader_cx_of(Frame* frame, uint materials, uint material, UvPoint at, uint params, float random, float4x4 model, float3x3 model_normal) {
    uint4* rows = ((uint4*)g_buffers.ptr[materials]) + material;
    ShaderCx<MaterialData> cx;
    cx.d.buffer = materials;
    cx.d.offset = material;
    cx.d.textures = shader_base(rows) + rows[0].x;
    cx.d.slots = cx.d.textures + (SHADER_TEXTURES + 3) / 4;
    cx.d.params = params;
    cx.d.particle = 0;
    cx.d.custom = float4(0.0);
    cx.d.color_copy = g_scene ? frame.scene.x : 0;
    cx.d.opaque_depth = g_scene ? frame.scene.y : 0;
    cx.i.uv0 = at.uv0;
    cx.i.uv1 = at.uv1;
    cx.i.world = at.world;
    cx.i.object = at.object;
    cx.i.normal = normalize(at.world_normal);
    cx.i.object_normal = normalize(at.object_normal);
    cx.i.tangent = at.tangent;
    cx.i.camera = frame.eye.xyz;
    cx.i.view = normalize(frame.eye.xyz - at.world);
    cx.i.time = frame.temporal.w;
    cx.i.random = random;
    cx.i.color = at.color;
    cx.i.custom0 = at.custom0;
    cx.i.custom1 = at.custom1;
    cx.i.custom2 = at.custom2;
    cx.i.custom3 = at.custom3;
    cx.i.model = model;
    cx.i.model_normal = model_normal;
    cx.i.view_matrix = columns4(frame.view);
    cx.i.inv_view_matrix = columns4(frame.inv_view);
    cx.i.projection = columns4(frame.proj);
    cx.i.inv_projection = columns4(frame.inv_proj);
    cx.i.viewport = frame.screen.xy;
    cx.i.pixel = g_pixel;
    return cx;
}

// Runs the material's graph at the fragment's point (`g_at`, after `begin_surface`); `push` names
// the material's rows.
void run_shader(Frame* frame, DrawPush push, out float4 d[SHADER_DRIVE_SLOTS]) {
    Instance* inst = ((Instance*)g_buffers.ptr[g_instances]) + g_instance;
    run_shader_at(frame, push.materials, push.material, g_at, inst, d);
}

void begin_shader(Frame* frame, DrawPush push, uint4* rows) {
    run_shader(frame, push, g_drives);
#ifdef SHAPE_LIGHT_FN
    Instance* inst = ((Instance*)g_buffers.ptr[g_instances]) + g_instance;
    g_light_cx = shader_cx(frame, push.materials, push.material, g_at, inst);
#endif
}

// Closure `k`'s driven factors replace its own (after textures); returns its shading normal `n`,
// or the driven tangent-space normal through the vertex frame.
float3 drive_closure(inout Closure c, uint4* rows, uint k, float3 emissive_texel, VsOut i, float3 n) {
    uint4 raw = rows[shader_base(rows) + k];
    float3 e = asfloat(raw.xyz) * emissive_texel;
    float strength = asfloat(raw.w);
    bool emission = false;
    [ForceUnroll]
    for (uint u = 0; u < SHAPE_DRIVE_USES; u++) {
        uint field = DRIVE_FIELD[u];
        if (DRIVE_DST[u] != k || field > DRIVE_TRANSMITTANCE) { continue; }
        float4 d = g_drives[DRIVE_SRC[u]];
        if (field == DRIVE_OCCLUSION) {
            c.occlusion *= drive_unit(d.x);
        } else if (field == DRIVE_NORMAL) {
            float3 tn = isfinite(d.x) && isfinite(d.y) && isfinite(d.z) ? d.xyz : float3(0.0);
            float len = length(tn);
            float3 g = normalize(i.normal);
            n = len > 1e-6 ? tangent_normal(i, g, tn / len) : g;
        } else {
            drive_factor(c, field, d, e, strength, emission);
        }
    }
    if (emission) { c.emissive = e * strength; }
    return n;
}

// Op `at`'s driven `field` (mix or coverage) from `d`, or `fallback`.
float op_drive(uint at, uint field, float fallback, float4 d[SHADER_DRIVE_SLOTS]) {
    float x = fallback;
    [ForceUnroll]
    for (uint u = 0; u < SHAPE_DRIVE_USES; u++) {
        if (DRIVE_DST[u] == at && DRIVE_FIELD[u] == field) { x = drive_unit(d[DRIVE_SRC[u]].x); }
    }
    return x;
}

// Slab `k`'s blended-caster tint (`program_tint`) with its driven colour, transmittance and
// metallic from `g_drives` replacing `base`, `medium` (1 − transmittance) and `metallic`.
float3 driven_tint(uint k, float3 base, float3 medium, float metallic) {
    [ForceUnroll]
    for (uint u = 0; u < SHAPE_DRIVE_USES; u++) {
        if (DRIVE_DST[u] != k) { continue; }
        float4 d = g_drives[DRIVE_SRC[u]];
        if (DRIVE_FIELD[u] == DRIVE_BASE) {
            base = float3(drive_unit(d.x), drive_unit(d.y), drive_unit(d.z));
        } else if (DRIVE_FIELD[u] == DRIVE_TRANSMITTANCE) {
            medium = 1.0 - float3(drive_unit(d.x), drive_unit(d.y), drive_unit(d.z));
        } else if (DRIVE_FIELD[u] == DRIVE_METALLIC) {
            metallic = drive_unit(d.x);
        }
    }
    return base * lerp(medium, float3(1.0), metallic);
}

// Slab `k`'s alpha from `d` when its base colour is driven, else `fallback`.
float alpha_drive(uint k, float fallback, float4 d[SHADER_DRIVE_SLOTS]) {
    float x = fallback;
    [ForceUnroll]
    for (uint u = 0; u < SHAPE_DRIVE_USES; u++) {
        if (DRIVE_DST[u] == k && DRIVE_FIELD[u] == DRIVE_BASE) { x = drive_unit(d[DRIVE_SRC[u]].w); }
    }
    return x;
}
#endif

// ---- Image-based lighting of one closure: split-sum specular per lobe (thin film replacing F0
// at N·V), SH diffuse under the same energy split as direct light, and sheen over both.
float3 prefiltered(Frame* frame, float3 r, float roughness) {
    float lod = roughness * (frame.ibl.y - 1.0);
    uint lo = uint(floor(lod));
    uint hi = min(lo + 1, uint(frame.ibl.y) - 1);
    return lerp(env_sample(frame, lo, r), env_sample(frame, hi, r), lod - floor(lod));
}

// This pixel's probe irradiance, exposed (set once per pixel by `shade_pixel`; M4 4.8): what
// `ambient` uses for diffuse in place of the environment's SH9 while GI is on.
static float3 g_gi_irradiance = float3(0.0);
// This pixel's traced reflections, exposed (Photon, M9 9.7a, 9.7c): `ambient`'s specular light
// in place of the environment's while they are on: the first closure's lobe, the second's (which
// later closures share) and the haze lobe of closure `g_haze_closure`.
static float3 g_gi_reflection[3] = { float3(0.0), float3(0.0), float3(0.0) };
static const uint NO_HAZE = 0xffffffff;
static uint g_haze_closure = NO_HAZE;
// Whether this pixel reads the screen's gathered light (`gi.z`, `gi.w`): made from the prepass's
// opaque surfaces, so blended ones don't (M9 9.8a1).
static bool g_screen_gi = true;
// Whether this (blended) pixel's diffuse GI is the froxel lighting volume's (`frame.fog.y`; M9
// 9.8b1): GI with a radiance cache but no per-point probes.
static bool g_volume_gi = false;

// The half-resolution texture `index` + 1 at pixel `px`, exposed.
float3 screen_light(Frame* frame, uint index, float2 px) {
    return g_textures.tex[in_table(index - 1)].Load(int3(int2(px) / 2, 0)).rgb * asfloat(frame.debug.y);
}

// A half-resolution reflections texture `index` + 1 at full-resolution pixel centre `px` of a
// surface `dist` from the eye, exposed (M9 9.7d): bilinear between the four half-resolution
// texels round it, each weighted by how near its view distance (the texture's w) is to `dist`, so
// a mirror's reflection isn't drawn in 2 × 2 blocks and doesn't take another surface's; the
// texel under it where none agrees.
float3 screen_reflection(Frame* frame, uint index, float2 px, float dist) {
    Texture2D t = g_textures.tex[in_table(index - 1)];
    uint w;
    uint h;
    t.GetDimensions(w, h);
    // Half-resolution texel i was gathered at full-resolution pixel 2i.
    float2 u = (px - 0.5) * 0.5;
    int2 base = int2(floor(u));
    float2 f = u - float2(base);
    float tolerance = 0.005 * dist + 0.01;
    float3 sum = float3(0.0);
    float total = 0.0;
    for (uint k = 0; k < 4; k++) {
        int2 o = int2(k & 1u, k >> 1u);
        int2 q = clamp(base + o, int2(0), int2(int(w), int(h)) - 1);
        float4 s = t.Load(int3(q, 0));
        float bilinear = (o.x == 1 ? f.x : 1.0 - f.x) * (o.y == 1 ? f.y : 1.0 - f.y);
        float weight = bilinear * exp(-abs(s.w - dist) / tolerance);
        sum += weight * s.rgb;
        total += weight;
    }
    if (total < 1e-4) { return screen_light(frame, index, px); }
    return sum / total * asfloat(frame.debug.y);
}

// Loads this pixel's traced reflections (M9 9.7c; upsampled, 9.7d) for a surface `dist` from the
// eye: a lobe the technique doesn't trace reads the first's, and the haze reflection belongs to
// the first of the first two closures with haze (`first_hazy`, `second_hazy`), as the prepass's
// lobes target chose.
void load_reflections(Frame* frame, float2 px, float dist, bool first_hazy, bool second_hazy) {
    g_gi_reflection[0] = screen_reflection(frame, frame.gi.w, px, dist);
    g_gi_reflection[1] = frame.lobes.x != 0 ? screen_reflection(frame, frame.lobes.x, px, dist) : g_gi_reflection[0];
    if (frame.lobes.y != 0 && (first_hazy || second_hazy)) {
        g_gi_reflection[2] = screen_reflection(frame, frame.lobes.y, px, dist);
        g_haze_closure = first_hazy ? 0 : 1;
    }
}

// The irradiance the gather measures at `n` under the open sky: its misses read the sky's SH9
// irradiance / π as radiance (`trace_miss`), so its cosine-weighted mean convolves the sky twice,
// each band scaled again by A_l / π (1, 2/3, 1/4). Equal to `sh_irradiance` only under a uniform
// sky; against `sh_irradiance` an open floor under a real HDRI read a visibility near 0.6.
float3 gathered_sky_irradiance(Frame* frame, float3 n) {
    float4 c[9];
    [ForceUnroll]
    for (uint i = 0; i < 9; i++) { c[i] = frame.sh[i] * (i == 0 ? 1.0 : (i < 4 ? 2.0 / 3.0 : 0.25)); }
    return sh9_irradiance(c, n);
}

// How much of the environment's light reaches a surface facing `n` (M9 9.8b2): with Photon's
// gather, the irradiance it gathered (the sky only where rays reach it) over the environment's
// unoccluded irradiance, by luminance and at most 1; 1 without the gather. The environment's
// reflections are normalized by it, so interiors don't reflect the open sky. A blended pixel
// under Photon measures it with the lighting volume's irradiance instead (M9 9.8b1).
float sky_visibility(Frame* frame, float3 n) {
    if (!((frame.gi.z != 0 && g_screen_gi) || g_volume_gi)) { return 1.0; }
    float3 w = float3(0.2126, 0.7152, 0.0722);
    float open = dot(gathered_sky_irradiance(frame, n), w);
    return open > 0.0 ? saturate(dot(g_gi_irradiance, w) / open) : 1.0;
}

// The environment's prefiltered light along `r`, exposed (by the ambient light's intensity and
// tint, M21 21.44) and occluded as `sky_visibility` says.
float3 environment_light(Frame* frame, float3 n, float3 r, float roughness) {
    return prefiltered(frame, r, roughness) * frame.ambient.rgb * sky_visibility(frame, n);
}

// Closure `k`'s environment light: its traced lobe's; else the environment's (occluded as
// `sky_visibility` says); else, with the screen's gathered light and no environment (Photon's
// medium tier indoors, M9 9.7d), the mean light round the surface that gather measured
// (irradiance / π), so a mirror isn't black.
float3 lobe_light(Frame* frame, uint k, float3 n, float3 r, float roughness) {
    if (frame.gi.w != 0 && g_screen_gi) { return g_gi_reflection[min(k, 1u)]; }
    if (frame.ibl.w < 0.5) { return g_gi_irradiance / 3.14159265; }
    return environment_light(frame, n, r, roughness);
}

// This pixel's screen-space AO (set once per pixel by `shade_pixel`; 1: none; M21 21.99).
static float g_ssao = 1.0;

// The prepass depth's view-space point at pixel `px` (its centre).
float3 ssao_view_point(Frame* frame, int2 px) {
    float d = g_textures.tex[in_table(frame.scene.y - 1)].Load(int3(px, 0)).r;
    float2 uv = (float2(px) + 0.5) / frame.screen.xy;
    float4 p = xform(frame.inv_proj, float4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, d, 1.0));
    return p.xyz / p.w;
}

// Screen-space ambient obscurance at pixel `px` of `world` with normal `n` (M21 21.99,
// `AmbientOcclusion::visibility`; McGuire et al. 2011): 12 taps on a spiral within the radius,
// turned per pixel, each occluding by its height above the tangent plane, faded by distance.
float ssao_ambient(Frame* frame, float2 px, float3 world, float3 n) {
    float4 s = frame.ssao;
    if (s.y <= 0.0 || frame.scene.y == 0) { return 1.0; }
    float3 c = xform(frame.view, float4(world, 1.0)).xyz;
    float3 nv = normalize(xform(frame.view, float4(n, 0.0)).xyz);
    float w = frame.cluster_depth.z > 0.5 ? 1.0 : max(-c.z, 1e-3);
    float radius_px = s.x * frame.proj[1].y * 0.5 * frame.screen.y / w;
    float rotation = float(mix_id(uint(px.x) * 73856093u ^ uint(px.y) * 19349663u) & 1023u) / 1024.0 * 6.2831853;
    float sum = 0.0;
    for (uint i = 0; i < 12; i++) {
        float alpha = (float(i) + 0.5) / 12.0;
        float angle = alpha * 7.0 * 6.2831853 + rotation;
        float2 at = px + float2(cos(angle), sin(angle)) * (radius_px * alpha);
        if (any(at < 0.0) || any(at >= frame.screen.xy)) { continue; }
        float3 v = ssao_view_point(frame, int2(at)) - c;
        float d2 = dot(v, v);
        if (d2 <= 1e-8) { continue; }
        float fade = max(1.0 - d2 / (s.x * s.x), 0.0);
        sum += max(dot(v, nv) * rsqrt(d2) - s.w, 0.0) * fade;
    }
    return pow(saturate(1.0 - s.y * sum / 12.0), s.z);
}

// Closure `k` (its index in the program) lit by the environment, or by GI and its traced lobes.
float3 ambient(Frame* frame, Closure c, float3 v, uint k) {
    return ambient_unoccluded(frame, c, v, k) * g_ssao;
}

// `ambient` before screen-space AO.
float3 ambient_unoccluded(Frame* frame, Closure c, float3 v, uint k) {
    // The screen's gathered light, or a blended pixel's lighting volume (M9 9.8b1).
    bool screen = (frame.gi.z != 0 && g_screen_gi) || g_volume_gi;
    bool gi = frame.gi.x != 0 || screen;
    bool traced = frame.gi.w != 0 && g_screen_gi;
    float3 gi_diffuse = gi ? c.diffuse * g_gi_irradiance : float3(0.0);
    if (frame.ibl.w < 0.5 && !traced && !screen) { return gi_diffuse; }
    float3 n = c.n;
    float nov = saturate(dot(n, v));
    float3 f0 = c.f0;
    if (has(c, FEATURE_THIN_FILM)) { f0 = thin_film(f0, nov, c.film_thickness, c.film_ior); }
    float3 r = reflect(-v, n);
    float2 ab = split_sum(frame, nov, c.roughness);
    // The light arriving along the reflection: traced (already exposed) or the environment's.
    float3 incoming = lobe_light(frame, k, n, r, c.roughness);
    float3 specular = incoming * (f0 * ab.x + ab.y) * multiscatter_gain(f0, ab);
    if (has(c, FEATURE_HAZE)) {
        float2 hz = split_sum(frame, nov, c.haze_roughness);
        float3 hazy = traced && k == g_haze_closure ? g_gi_reflection[2] : lobe_light(frame, k, n, r, c.haze_roughness);
        specular = lerp(specular, hazy * (f0 * hz.x + hz.y) * multiscatter_gain(f0, hz), c.haze_weight);
    }
    float3 diffuse = gi ? gi_diffuse : (frame.ibl.w < 0.5 ? float3(0.0) : c.diffuse * sh_irradiance(frame, n));
    float3 result = specular + diffuse;
    if (has(c, FEATURE_FUZZ) && frame.ibl.w >= 0.5) {
        float e = c.sheen_e;
        float3 sheen = c.fuzz * min(e, 1.0) * environment_light(frame, n, r, c.fuzz_roughness);
        result = sheen + (1.0 - max3(c.fuzz) * min(e, 1.0)) * result;
    }
    return result;
}

// ---- Custom lighting (M21 21.16, ADR-0441 6): with a custom-lit closure in the shape
// (`SHAPE_LIGHT`), each light's colour and attenuation are applied per closure, so a light model
// sees them (Godot's `light()`); without one the program is evaluated per unit light and scaled,
// exactly as before.
#ifdef SHAPE_LIGHT
// The light being applied (`begin_light`), and the closures' light models (`load_closure`).
static LightIn g_light;
static bool g_light_directional = false;
static LightModel g_models[SHAPE_CLOSURES];

// Ramp textures, read at mip 0 and clamped to their edges.
struct ClampedRamp : IRamp {
    float3 ramp(uint tex, float u) {
        if (tex == NO_TEXTURE) { return float3(1.0); }
        return g_textures.tex[NonUniformResourceIndex(in_table(tex))].SampleLevel(g_textures.samplers[SAMPLER_LINEAR_CLAMP], float2(u, 0.5), 0).rgb;
    }
};

#ifdef SHAPE_LIGHT_FN
// The material's graph context at the fragment (`begin_shader`), for its light function.
static ShaderCx<MaterialData> g_light_cx;

// The light function's diffuse and specular for closure `c` under `li` (`ShaderLight`).
void run_light_function(Closure c, inout LightIn li) {
    ShaderLight s;
    s.direction = li.l;
    s.color = li.color;
    s.attenuation = li.atten;
    s.directional = g_light_directional ? 1.0 : 0.0;
    s.normal = c.n;
    s.albedo = c.base;
    s.roughness = c.roughness;
    s.metallic = c.metallic;
    s.specular = c.specular;
    shader_light(g_light_cx, s, li.fn_diffuse, li.fn_specular);
}
#endif

// Closure `k` lit by the light `begin_light` set, from direction `l`: its light model's
// response, or its BSDF × the light's colour and attenuation.
float3 closure_light(Closure c, uint k, float3 v, float3 l) {
    if (!has(c, FEATURE_LIGHT)) { return eval_slab(c, v, l) * c.occlusion * g_light.color * g_light.atten; }
    LightIn li = g_light;
    li.l = l;
#ifdef SHAPE_LIGHT_FN
    run_light_function(c, li);
#endif
    ClampedRamp ramps;
    return custom_light(ramps, c, g_models[k], v, li) * c.occlusion;
}
#endif

// Starts a light of `radiance` and attenuation `atten` (distance, cone and shadow): returns what
// the program's result for it is multiplied by: radiance × attenuation, or 1 when the shape's
// closures apply them (`SHAPE_LIGHT`).
float3 begin_light(float3 radiance, float atten, bool directional) {
#ifdef SHAPE_LIGHT
    g_light.color = radiance;
    g_light.atten = max(atten, 0.0);
    g_light.fn_diffuse = float3(0.0);
    g_light.fn_specular = float3(0.0);
    g_light_directional = directional;
    return float3(1.0);
#else
    return radiance * atten;
#endif
}

// What each slab contributes: lit by one light, by the environment, its albedo, or a debug value.
static const uint EVAL_LIGHT = 0;
static const uint EVAL_AMBIENT = 1;
static const uint EVAL_ALBEDO = 2;
static const uint EVAL_VALUE = 3;

// A closure's value in a material view mode (10 haze .. 13 thin film; black without the feature).
float3 feature_value(Closure c, uint mode) {
    if (mode == 10) { return has(c, FEATURE_HAZE) ? float3(c.haze_weight) : float3(0.0); }
    if (mode == 11) { return has(c, FEATURE_FUZZ) ? c.fuzz : float3(0.0); }
    if (mode == 12) { return has(c, FEATURE_SUBSURFACE) ? max(c.mfp, 0.0) / (max(c.mfp, 0.0) + SSS_SCALE) : float3(0.0); }
    return has(c, FEATURE_THIN_FILM) ? float3(saturate(c.film_thickness / 1000.0)) : float3(0.0);
}

// Light-side transmittance is computed only when `layered`; `k` is the closure's index.
Entry slab_entry(Frame* frame, Closure c, uint k, uint eval, float3 v, float3 l, uint mode, bool layered) {
    Entry e;
    e.emissive = c.emissive;
    e.alpha = c.alpha;
    e.tv = c.tv;
    e.tl = c.tv;
    if (eval == EVAL_LIGHT) {
#ifdef SHAPE_LIGHT
        e.color = closure_light(c, k, v, l);
#else
        e.color = eval_slab(c, v, l) * c.occlusion;
#endif
        if (layered) { e.tl = transmittance(tables_of(frame), c, dot(c.n, l)); }
    } else if (eval == EVAL_AMBIENT) {
        // The mirror direction has the view's cosine, so light leaves the layer as it arrived.
        e.color = ambient(frame, c, v, k) * c.occlusion;
    } else {
        e.color = eval == EVAL_ALBEDO ? albedo_of(c) : feature_value(c, mode);
        if (layered) {
            e.tv = transmittance(tables_of(frame), c, 1.0);
            e.tl = e.tv;
        }
    }
    return e;
}

Entry covered(Entry e, bool blend) {
    if (!blend) { return e; }
    float a = e.alpha;
    Entry x = cover(e, a);
    x.alpha = a;
    return x;
}

// Runs the shape's ops (unrolled); slab alpha is coverage when `blend` (premultiplied results).
Entry run(Frame* frame, uint4* rows, uint eval, float3 v, float3 l, UvPoint at, uint mode, bool blend) {
    Entry stack[SHAPE_OPS];
    uint top = 0;
    [ForceUnroll]
    for (uint i = 0; i < SHAPE_OPS; i++) {
        uint4 op = rows[1 + i];
        if (SHAPE_KIND[i] == OP_SLAB) {
            stack[top] = covered(slab_entry(frame, g_closures[SHAPE_SLAB[i]], SHAPE_SLAB[i], eval, v, l, mode, LAYERED), blend);
            top++;
        } else if (SHAPE_KIND[i] == OP_COVERAGE) {
            float coverage = asfloat(op.z);
#ifdef SHAPE_SHADER
            coverage = op_drive(i, DRIVE_COVERAGE, coverage, g_drives);
#endif
            stack[top - 1] = cover(stack[top - 1], coverage);
        } else {
            Entry b = stack[top - 1];
            Entry a = stack[top - 2];
            top--;
            float mix = 0.0;
            if (SHAPE_KIND[i] != OP_VERTICAL) {
                mix = asfloat(op.z) * read_tex(rows, op.y, op.w, no_projection(), at, float4(1.0)).r;
#ifdef SHAPE_SHADER
                mix = op_drive(i, DRIVE_MIX, mix, g_drives);
#endif
            }
            stack[top - 1] = SHAPE_KIND[i] == OP_VERTICAL ? layer(a, b) : mix_entries(a, b, mix);
        }
    }
    return stack[0];
}

// ---- Decals (M21 21.18): the fragment's cluster's decals, lowest order first, laid over each
// closure's factors before lighting (`decal.slang`). Set per pixel by `shade_pixel`: whether decals
// apply (some exist, the mesh receives them, the material isn't blended), the materials buffer, and
// the world position's screen derivatives (decal textures are read with explicit gradients: the
// loop's control flow isn't uniform).
static const uint NO_DECALS = 32;
static bool g_decaled = false;
static uint g_material_buffer = 0;
static float3 g_dpdx = float3(0.0);
static float3 g_dpdy = float3(0.0);

// Decal textures, read with the gradients of the decal's UV; clamped to their edge for a decal
// with filtered edges (M21 21.123: `decal_edge` then fades them as a transparent border would).
struct DecalTexels : IDecalTexels {
    float2 dx; float2 dy; bool clamp;
    float4 texel(uint tex, float2 uv) {
        // The index is chosen, not the sampler: Metal can't hold a sampler in a mutable local.
        uint s = clamp && (tex & TEXTURE_NEAREST) == 0 ? SAMPLER_LINEAR_CLAMP : material_sampler_index(tex);
        return g_textures.tex[NonUniformResourceIndex(in_table(tex))].SampleGrad(g_textures.samplers[s], uv, dx, dy);
    }
    float2 texels_of(uint tex) {
        uint w, h;
        g_textures.tex[NonUniformResourceIndex(in_table(tex))].GetDimensions(w, h);
        return float2(w, h);
    }
};

// Every decal of fragment `i`'s cluster over closure `c` and its normal `n`, in order.
void apply_decals(Frame* frame, inout Closure c, inout float3 n, VsOut i) {
    uint cl = cluster_of(frame, i.position, i.world);
    uint* counts = (uint*)g_buffers.ptr[frame.decals.y];
    uint* indices = (uint*)g_buffers.ptr[frame.decals.z];
    float4* rows = (float4*)g_buffers.ptr[frame.decals.x - 1];
    uint4* materials = (uint4*)g_buffers.ptr[g_material_buffer];
    float3 ng = normalize(i.normal);
    for (uint k = 0; k < counts[cl]; k++) {
        float4* d = rows + indices[cl * frame.dims.w + k] * DECAL_ROWS;
        float3 local;
        if (!decal_local(d, i.world, local)) { continue; }
        float fade = decal_fade(d, local, ng);
        if (fade <= 0.0) { continue; }
        DecalTexels t;
        t.dx = float2(dot(d[0].xyz, g_dpdx), dot(d[2].xyz, g_dpdx));
        t.dy = float2(dot(d[0].xyz, g_dpdy), dot(d[2].xyz, g_dpdy));
        t.clamp = d[5].w != 0.0;
        DecalLayer l = decal_layer(t, materials + asuint(d[5].z), d, local, i.world, ng);
        decal_apply(c, n, l, fade, d[4].w);
    }
}

// ---- Lights.
// The cluster of a fragment: screen tile (rows from the top), then the depth slice.
uint cluster_of(Frame* frame, float4 frag, float3 world) {
    float view_z = -xform(frame.view, float4(world, 1.0)).z;
    float4 d = frame.cluster_depth;
    float t = d.z > 0.5 ? (view_z - d.x) / (d.y - d.x) : log(max(view_z, d.x) / d.x) / d.w;
    uint3 dims = frame.dims.xyz;
    uint z = min(uint(max(t, 0.0) * dims.z), dims.z - 1);
    uint x = min(uint(frag.x / frame.screen.x * dims.x), dims.x - 1);
    uint y = min(uint(frag.y / frame.screen.y * dims.y), dims.y - 1);
    return x + dims.x * (y + dims.y * z);
}

// A count as a heat color: blue at `low`, green at `mid`, red at `high` or more.
float3 heat(float count, float low, float mid, float high) {
    float3 blue = float3(0.0, 0.1, 0.6);
    float3 green = float3(0.0, 0.8, 0.1);
    float3 red = float3(0.9, 0.05, 0.0);
    return count <= mid ? lerp(blue, green, saturate((count - low) / (mid - low)))
                        : lerp(green, red, saturate((count - mid) / (high - mid)));
}

// Lights in the fragment's cluster: blue (none), green (8), red (16 or more).
float3 cluster_heat(Frame* frame, float4 frag, float3 world) {
    uint* counts = (uint*)g_buffers.ptr[frame.buffers.y];
    return heat(float(counts[cluster_of(frame, frag, world)]), 0.0, 8.0, 16.0);
}

// Edge coverage of a fragment from its barycentrics (about a pixel wide, antialiased).
float wire_edge(float3 bary) {
    float3 d = max(fwidth(bary), 1e-5);
    float3 a = smoothstep(float3(0.0), d * 1.2, bary);
    return 1.0 - min(a.x, min(a.y, a.z));
}

float3 punctual(Frame* frame, float4 frag, float3 world, float3 n, uint4* rows, float3 v, UvPoint at, bool blend) {
    uint c = cluster_of(frame, frag, world);
    uint* counts = (uint*)g_buffers.ptr[frame.buffers.y];
    uint* indices = (uint*)g_buffers.ptr[frame.buffers.z];
    Light* lights = (Light*)g_buffers.ptr[frame.buffers.x];
    uint cap = frame.dims.w;
    float3 sum = float3(0.0);
    for (uint i = 0; i < counts[c]; i++) {
        Light light = lights[indices[c * cap + i]];
        float3 to_light = light.position_range.xyz - world;
        float d2 = dot(to_light, to_light);
        float3 l = to_light * rsqrt(max(d2, 1e-8));
        float atten = distance_attenuation_pow(d2, light.position_range.w, light.spot.w) * spot_attenuation(dot(-l, light.direction.xyz), light.spot.x, light.spot.y);
        uint shadow_slot = g_no_shadows ? 0 : asuint(light.spot.z);
        if (shadow_slot != 0 && atten > 0.0) { atten *= vsm_local_shadow(frame, shadow_slot - 1, world, n, l, frag.xy); }
        float3 scale = begin_light(light.radiance.rgb, atten, false);
        g_specular_scale = light.radiance.w;
        if (shadow_slot != 0 && atten > 0.0 && local_layered(frame, shadow_slot - 1)) {
            sum += run(frame, rows, EVAL_LIGHT, v, l, at, 0, blend).color * scale * vsm_local_through(frame, shadow_slot - 1, world, n, l);
        } else {
            sum += run(frame, rows, EVAL_LIGHT, v, l, at, 0, blend).color * scale;
        }
    }
    g_specular_scale = 1.0;
    return sum;
}

// The mask test's alpha: `program_alpha`, with a shader graph's drives (run into a local, so no
// static is written before the discard).
float mask_alpha(Frame* frame, DrawPush push, uint4* rows) {
#ifdef SHAPE_SHADER
    float4 d[SHADER_DRIVE_SLOTS];
    run_shader(frame, push, d);
    return program_alpha_with(rows, g_at, d);
#else
    return program_alpha(rows, g_at);
#endif
}

#ifdef SHAPE_SHADER
// `program_alpha` with driven alphas, coverages and mixes (`d`).
float program_alpha_with(uint4* rows, UvPoint at, float4 d[SHADER_DRIVE_SLOTS]) {
    float stack[MAX_CLOSURES];
    uint top = 0;
    uint ops = rows[0].y;
    for (uint i = 0; i < ops; i++) {
        uint4 op = rows[1 + i];
        if (op.x == OP_SLAB) {
            uint k = min(op.y, MAX_CLOSURES - 1);
            uint4* r = rows + 1 + ops + k * CLOSURE_ROWS;
            float a = asfloat(r[0].w) * read_tex(rows, r[7].x, r[8].x, projection_of(r), at, float4(1.0)).a;
            stack[min(top, MAX_CLOSURES - 1)] = alpha_drive(k, a, d);
            top++;
        } else if (op.x == OP_COVERAGE) {
            if (top > 0) { stack[top - 1] *= op_drive(i, DRIVE_COVERAGE, asfloat(op.z), d); }
        } else if (top >= 2) {
            float b = stack[top - 1];
            float a = stack[top - 2];
            top--;
            float mix = op.x == OP_VERTICAL ? 0.0 : op_drive(i, DRIVE_MIX, asfloat(op.z) * read_tex(rows, op.y, op.w, no_projection(), at, float4(1.0)).r, d);
            stack[top - 1] = op.x == OP_VERTICAL ? 1.0 - (1.0 - a) * (1.0 - b) : a + (b - a) * mix;
        }
    }
    return top > 0 ? stack[0] : 0.0;
}
#endif

// The program's alpha alone (each slab's base alpha × texture, combined like `Entry::alpha`).
float program_alpha(uint4* rows, UvPoint at) {
    float stack[MAX_CLOSURES];
    uint top = 0;
    uint ops = rows[0].y;
    for (uint i = 0; i < ops; i++) {
        uint4 op = rows[1 + i];
        if (op.x == OP_SLAB) {
            uint4* r = rows + 1 + ops + min(op.y, MAX_CLOSURES - 1) * CLOSURE_ROWS;
            stack[min(top, MAX_CLOSURES - 1)] = asfloat(r[0].w) * read_tex(rows, r[7].x, r[8].x, projection_of(r), at, float4(1.0)).a;
            top++;
        } else if (op.x == OP_COVERAGE) {
            if (top > 0) { stack[top - 1] *= asfloat(op.z); }
        } else if (top >= 2) {
            float b = stack[top - 1];
            float a = stack[top - 2];
            top--;
            stack[top - 1] = op.x == OP_VERTICAL ? 1.0 - (1.0 - a) * (1.0 - b)
                                                  : a + (b - a) * asfloat(op.z) * read_tex(rows, op.y, op.w, no_projection(), at, float4(1.0)).r;
        }
    }
    return top > 0 ? stack[0] : 0.0;
}

// One closure lit by one light, as a one-op program returns it (premultiplied when blending).
float3 lit_single(Frame* frame, Closure c, float3 v, float3 l, bool blend) {
#ifdef SHAPE_LIGHT
    float3 color = closure_light(c, 0, v, l);
#else
    float3 color = eval_slab(c, v, l) * c.occlusion;
#endif
    return blend ? color * c.alpha : color;
}

// The clustered punctual lights on a one-slab material: the closure stays in registers.
float3 punctual_single(Frame* frame, float4 frag, float3 world, float3 n, Closure c, float3 v, bool blend) {
    uint cluster = cluster_of(frame, frag, world);
    uint* counts = (uint*)g_buffers.ptr[frame.buffers.y];
    uint* indices = (uint*)g_buffers.ptr[frame.buffers.z];
    Light* lights = (Light*)g_buffers.ptr[frame.buffers.x];
    uint cap = frame.dims.w;
    float3 sum = float3(0.0);
    for (uint i = 0; i < counts[cluster]; i++) {
        Light light = lights[indices[cluster * cap + i]];
        float3 to_light = light.position_range.xyz - world;
        float d2 = dot(to_light, to_light);
        float3 l = to_light * rsqrt(max(d2, 1e-8));
        float atten = distance_attenuation_pow(d2, light.position_range.w, light.spot.w) * spot_attenuation(dot(-l, light.direction.xyz), light.spot.x, light.spot.y);
        uint shadow_slot = g_no_shadows ? 0 : asuint(light.spot.z);
        if (shadow_slot != 0 && atten > 0.0) { atten *= vsm_local_shadow(frame, shadow_slot - 1, world, n, l, frag.xy); }
#ifndef SHAPE_LIGHT
        // Out of reach or in full shadow: nothing to add (a shape's own light may still).
        if (atten <= 0.0) { continue; }
#endif
        float3 scale = begin_light(light.radiance.rgb, atten, false);
        g_specular_scale = light.radiance.w;
        if (shadow_slot != 0 && atten > 0.0 && local_layered(frame, shadow_slot - 1)) {
            sum += lit_single(frame, c, v, l, blend) * scale * vsm_local_through(frame, shadow_slot - 1, world, n, l);
        } else {
            sum += lit_single(frame, c, v, l, blend) * scale;
        }
    }
    g_specular_scale = 1.0;
    return sum;
}

// The light the transmittance layers let through to `world` (the `shadow_transmittance` view):
// the sun's layer (`sun`, `fs`'s own `sun_through`) times each layered local light's that reaches
// it; 1 where none stands before. Taking the sun's term keeps `fs` to one inlined `sun_through`:
// a second crashes macOS 26.2's Metal compiler on some shapes.
float3 transmittance_seen(Frame* frame, float4 frag, float3 world, float3 n, float3 sun) {
    float3 t = sun;
    if (frame.layer.y == 0) { return t; }
    uint cluster = cluster_of(frame, frag, world);
    uint* counts = (uint*)g_buffers.ptr[frame.buffers.y];
    uint* indices = (uint*)g_buffers.ptr[frame.buffers.z];
    Light* lights = (Light*)g_buffers.ptr[frame.buffers.x];
    for (uint i = 0; i < counts[cluster]; i++) {
        Light light = lights[indices[cluster * frame.dims.w + i]];
        uint slot = asuint(light.spot.z);
        if (slot == 0 || !local_layered(frame, slot - 1)) { continue; }
        float3 to_light = light.position_range.xyz - world;
        float d2 = dot(to_light, to_light);
        float3 l = to_light * rsqrt(max(d2, 1e-8));
        float atten = distance_attenuation_pow(d2, light.position_range.w, light.spot.w) * spot_attenuation(dot(-l, light.direction.xyz), light.spot.x, light.spot.y);
        if (atten > 0.0) { t *= vsm_local_through(frame, slot - 1, world, n, l); }
    }
    return t;
}

// How far in front of a surface the lighting volume is read (metres): the froxels and probes
// beside a thin surface lie on both sides of it, and those behind see what it hides.
static const float VOLUME_BIAS = 0.25;

// The lighting volume's irradiance (exposed) on a surface at `world` facing `n` (M9 9.8b1), read
// on the side it faces.
float3 volume_irradiance(Frame* frame, float3 world, float3 n) {
    float3 p = world + n * VOLUME_BIAS;
    float2 uv = clip_uv(xform(frame.view_proj, float4(p, 1.0)));
    float depth = -xform(frame.view, float4(p, 1.0)).z;
    return light_irradiance(frame.fog.y - 1, saturate(uv), depth, n);
}

// `color` (exposed) at `world` seen through the fog, in the lit view and (with the fog's indirect
// light only) the `gi_only` view (M9 9.8a2, 9.8b1); `coverage` scales the fog's light for
// premultiplied blending.
float3 fogged(Frame* frame, float4 frag, float3 world, float3 color, float coverage) {
    if (g_no_fog || (frame.debug.x != 0 && frame.debug.x != MODE_GI_ONLY)) { return color; }
#ifdef SHAPE_FOG
    // The material's own fog replaces the scene's (M21 21.78): its colour as an unlit surface
    // shows it, over `a` of the pixel; `coverage` scales its light as the scene fog's.
    float4 own = g_drives[SHAPE_FOG];
    float amount = saturate(own.a);
    return color * (1.0 - amount) + max(own.rgb, 0.0) * amount * coverage;
#endif
    if (frame.fog.x != 0) {
        float depth = -xform(frame.view, float4(world, 1.0)).z;
        color = fog_apply(frame.fog.x - 1, frag.xy / frame.screen.xy, world, depth, color, coverage);
    }
    // Height fog beyond the froxel volume's reach (M21 21.44); its light is direct, so the
    // `gi_only` view leaves it out.
    if (frame.debug.x != 0) { return color; }
    float3 ray = world - frame.eye.xyz;
    float dist = length(ray);
    float3 dir = dist > 0.0 ? ray / dist : float3(0.0, 0.0, -1.0);
    return height_fog_apply(height_fog_of(frame), frame.eye.xyz, dir, dist, toward_sun(frame), fog_sky_light(frame, dir, dist), color, coverage);
}

// ---- UV views (M5 5.0).
// How much a debug view's surface faces the viewer, as a shade (0.55 edge-on to 1 facing).
float facing_shade(VsOut i, bool front, float3 v) {
    return 0.55 + 0.45 * saturate(dot(normalize(i.normal) * (front ? 1.0 : -1.0), v));
}

// The UV views: `cells` checker cells per UV unit, tinted red along u and green along v.
float3 uv_checker(float2 uv, float cells) {
    float2 cell = floor(uv * cells);
    bool dark = (int(cell.x + cell.y) & 1) != 0;
    float3 tint = float3(0.35 + 0.65 * frac(uv.x), 0.35 + 0.65 * frac(uv.y), 0.45);
    return tint * (dark ? 0.45 : 1.0);
}

// The first texture the first closure reads (base, normal, metallic-roughness, occlusion, then
// emissive), with its UV entry; NO_TEXTURE when it reads none.
uint2 density_texture(uint4* r) {
    if (r[7].x != NO_TEXTURE) { return uint2(r[7].x, r[8].x); }
    if (r[7].z != NO_TEXTURE) { return uint2(r[7].z, r[8].z); }
    if (r[7].y != NO_TEXTURE) { return uint2(r[7].y, r[8].y); }
    if (r[7].w != NO_TEXTURE) { return uint2(r[7].w, r[8].w); }
    return uint2(r[6].w, r[9].x);
}

// The UV a slot reads at the fragment, through the dominant axis when the slab projects.
float2 density_uv(SlotUv s, Projection pr) {
    if (!projected(pr)) { return transform_uv(s, s.set == 1 ? g_at.uv1 : g_at.uv0); }
    float3 w = triplanar_weights(projection_normal(pr, g_at), pr.sharpness);
    Projected c = triplanar_coords(projection_position(pr, g_at), pr.scale);
    float2 uv = w.x >= w.y && w.x >= w.z ? c.x : (w.y >= w.z ? c.y : c.z);
    return transform_uv(s, uv);
}

// The `texel_density` view: texels per metre of the first closure's first texture at mip 0
// (√(texels × UV area / world area) over the pixel's footprint), as a heat colour on a log scale.
float3 texel_density_color(uint4* rows) {
    uint4* r = rows + 1 + rows[0].y;
    uint2 t = density_texture(r);
    if (t.x == NO_TEXTURE) { return float3(0.3); }
    float2 uv = density_uv(slot_uv(rows, t.y), projection_of(r));
    uint w;
    uint h;
    g_textures.tex[NonUniformResourceIndex(in_table(t.x))].GetDimensions(w, h);
    float2 du = ddx(uv) * float2(w, h);
    float2 dv = ddy(uv) * float2(w, h);
    float texels = abs(du.x * dv.y - du.y * dv.x);
    float area = length(cross(ddx(g_at.world), ddy(g_at.world)));
    float density = sqrt(texels / max(area, 1e-12));
    return heat(log2(max(density, 1e-6) / TEXEL_DENSITY_TARGET), -2.0, 0.0, 2.0);
}

// Blended materials output premultiplied color (the program premultiplies); the rest are opaque.
float4 finish(bool blend, float3 color, float alpha) {
    return blend ? float4(color, alpha) : float4(color, 1.0);
}

// How much of the fog's own light a surface of `alpha` adds over what is behind (M21 21.12): all
// of it when opaque, `alpha` when blended or premultiplied, none when additive (what is behind
// already carries it).
float fog_coverage(uint flags, float alpha) {
    if ((flags & FLAG_BLEND) == 0) { return 1.0; }
    return (flags & FLAG_ADDITIVE) != 0 ? 0.0 : alpha;
}

// A modulating surface's multiplier for what is behind (Unreal's Modulate, M21): `lerp(1, color,
// alpha)`, faded toward 1 by the fog in front of it (`fog_apply` is linear in its color, so fogging
// `color - 1` with no fog light of its own gives `lerp(1, color, alpha * transmittance)`).
float4 modulated(Frame* frame, VsOut i, float3 color, float alpha) {
    return float4(1.0 + alpha * fogged(frame, i.position, i.world, color - 1.0, 0.0), 1.0);
}

// The forward fragment shader's color (`fs` adds the motion).
float4 shade_pixel(VsOut i, bool front, DrawPush push) {
    Frame* frame = (Frame*)g_buffers.ptr[push.frame];
    g_mip_bias = frame.temporal.z;
    begin_surface(i, push.instances);
    uint4* rows = ((uint4*)g_buffers.ptr[push.materials]) + push.material;
    uint count = min(rows[0].x, MAX_CLOSURES);
    uint flags = rows[0].z;
    bool blend = (flags & FLAG_BLEND) != 0;
    g_no_fog = (flags & FLAG_NO_FOG) != 0;
    g_no_shadows = (flags & FLAG_NO_SHADOWS) != 0;
#ifdef SHAPE_SHADER
    g_scene = blend;
#endif
    // Coverage scales the shading (premultiplying it), unless the colour arrives premultiplied.
    bool cover = blend && (flags & FLAG_PREMUL) == 0;
    float3 v = normalize(frame.eye.xyz - i.world);
    // The mask test comes first, from alphas alone: discarding after the closures are written to
    // `g_closures` miscompiles on Metal (every masked fragment is dropped).
    if ((flags & FLAG_MASK) != 0 && mask_alpha(frame, push, rows) < asfloat(rows[0].w)) { discard; }
    // A translucent material's depth pre-pass (M21 21.50): pixels at least as opaque as the
    // header's cutoff write depth, nothing else; the blended draw then meets that depth.
    if (i.pass == PASS_DEPTH_PREPASS) {
        if (mask_alpha(frame, push, rows) < asfloat(rows[0].w)) { discard; }
#ifdef SHAPE_PDO
        begin_shader(frame, push, rows);
#endif
        return float4(0.0);
    }
#ifdef SHAPE_SHADER
    begin_shader(frame, push, rows);
#endif
    g_decaled = frame.decals.x != 0 && (i.lod & NO_DECALS) == 0 && !blend;
    g_material_buffer = push.materials;
    g_dpdx = ddx(i.world);
    g_dpdy = ddy(i.world);
    uint mode = frame.debug.x;
    // The `hzb` view draws the HZB over everything at the end (`hzb_view_fs`); surfaces only need
    // their depth.
    if (mode == MODE_HZB) { return float4(0.0, 0.0, 0.0, 1.0); }
    if (mode == MODE_PREPASS_NORMALS) { return prepass_normal_view(frame, i.position.xy); }
    if ((mode >= MODE_SURFACE_CACHE && mode <= MODE_DISTANCE_FIELDS) || mode == MODE_RADIANCE_CACHE) { return gi_debug_view(frame, i.position.xy); }
    if (mode == MODE_UV) { return float4(uv_checker(i.uv.xy, UV_CELLS) * facing_shade(i, front, v), 1.0); }
    if (mode == MODE_UV1) { return float4(i.has_uv1 != 0 ? uv_checker(i.uv.zw, UV1_CELLS) * facing_shade(i, front, v) : MISSING_UV1, 1.0); }
    if (mode == MODE_TEXEL_DENSITY) { return float4(texel_density_color(rows) * facing_shade(i, front, v), 1.0); }
    // A one-slab material shaded lit (the common case) skips the interpreter; everything else
    // loads the shape's closures into `g_closures` and runs it.
    bool single = SHAPE_OPS == 1 && (flags & FLAG_UNLIT) == 0 && (mode == 0 || mode == 7 || mode == 8 || mode >= MODE_VSM_PAGES);
    Closure c0;
    if (single) {
        c0 = load_closure(frame, rows, rows + 2, i, front, v, false, closure_features(rows + 2, 0), 0);
    } else {
        [ForceUnroll]
        for (uint c = 0; c < SHAPE_CLOSURES; c++) {
            uint4* r = rows + 1 + rows[0].y + c * CLOSURE_ROWS;
            g_closures[c] = load_closure(frame, rows, r, i, front, v, LAYERED, closure_features(r, c), c);
        }
        c0 = g_closures[0];
    }
    if (mode == 2) {
        float edge = wire_edge(i.bary);
        if (edge < 0.02) { discard; }
        return float4(float3(0.85, 0.9, 1.0) * edge, 1.0);
    }
    if (mode == 6) { return float4(0.12, 0.06, 0.02, 1.0); } // added up per covering surface
    if (mode == MODE_VFX_OVERDRAW) { return float4(0.0); } // only particles count (M11 11.8.3)
    if (mode == 4) { return float4(run(frame, rows, EVAL_ALBEDO, v, v, g_at, 0, false).color, 1.0); }
    if (mode == MODE_GI_ONLY && (flags & FLAG_UNLIT) != 0) {
#ifdef SHAPE_SHADER
        float coverage = program_alpha_with(rows, g_at, g_drives);
#else
        float coverage = program_alpha(rows, g_at);
#endif
        return finish(blend, fogged(frame, i.position, i.world, float3(0.0), fog_coverage(flags, coverage)), coverage);
    }
    if (mode == 1 || (flags & FLAG_UNLIT) != 0) {
        Entry surface = run(frame, rows, EVAL_ALBEDO, v, v, g_at, 0, cover);
        if ((flags & FLAG_MODULATE) != 0) {
            return modulated(frame, i, surface.color + surface.emissive, surface.alpha);
        }
        float3 shown = fogged(frame, i.position, i.world, surface.color + surface.emissive, fog_coverage(flags, surface.alpha));
        return finish(blend, shown, surface.alpha);
    }
    if (mode == 3) { return float4(c0.n * 0.5 + 0.5, 1.0); }
    if (mode == 5) { return float4(0.0, c0.roughness, c0.metallic, 1.0); }
    if (mode == 9) { return float4(heat(float(count), 1.0, 4.0, 8.0), 1.0); }
    if (mode == MODE_OCCLUSION) {
        float facing = saturate(dot(normalize(i.normal) * (front ? 1.0 : -1.0), v));
        const float3 tints[3] = { float3(0.45), float3(0.2, 0.85, 0.3), float3(1.0, 0.55, 0.1) };
        return float4(tints[min(i.pass, 2u)] * (0.55 + 0.45 * facing), 1.0);
    }
    if (mode == 15 || mode == 16) {
        uint id = mode == 15 ? i.ids.x : i.ids.y;
        float facing = saturate(dot(normalize(i.normal) * (front ? 1.0 : -1.0), v));
        uint h = mix_id(id);
        float3 hue = float3(h & 255, (h >> 8) & 255, (h >> 16) & 255) / 255.0 * 0.8 + 0.2;
        return float4((id == NO_ID ? float3(0.3) : hue) * (0.55 + 0.45 * facing), 1.0);
    }
    if (mode == 14) {
        float facing = saturate(dot(normalize(i.normal) * (front ? 1.0 : -1.0), v));
        return float4(lod_color(i.lod) * (0.55 + 0.45 * facing), 1.0);
    }
    if (mode >= 10 && mode <= 13) { return float4(saturate(run(frame, rows, EVAL_VALUE, v, v, g_at, mode, false).color), 1.0); }

    float3 geometric = normalize(i.normal) * (front ? 1.0 : -1.0);
    float3 to_sun = -normalize(frame.light_dir.xyz);
    float3 lit = float3(0.0);
    // What the sun's transmittance layers let through (1 without them).
    float3 sun_layers = float3(1.0);
    if (any(frame.light_radiance.rgb > 0.0)) {
        float shadow = g_no_shadows ? 1.0 : frame.vsm.x != 0 ? vsm_sun_shadow(frame, i.world, geometric, to_sun, i.position.xy) : sun_shadow(frame, i.world, geometric, to_sun);
        if (mode == MODE_SHADOW_MASK) { return float4(float3(shadow), 1.0); }
        float3 scale = begin_light(frame.light_radiance.rgb, shadow, true);
        g_specular_scale = frame.light_dir.w;
        float3 sun = single ? lit_single(frame, c0, v, to_sun, cover) : run(frame, rows, EVAL_LIGHT, v, to_sun, g_at, 0, cover).color;
        g_specular_scale = 1.0;
        lit = sun * scale;
        if (frame.layer.x != 0 && !g_no_shadows) { sun_layers = sun_through(frame, i.world, geometric, to_sun); }
        lit *= sun_layers;
    } else if (mode == MODE_SHADOW_MASK) {
        return float4(1.0, 1.0, 1.0, 1.0);
    }
    lit += single ? punctual_single(frame, i.position, i.world, geometric, c0, v, cover) : punctual(frame, i.position, i.world, geometric, rows, v, g_at, cover);
    if (frame.gi.x != 0) {
        g_gi_irradiance = gi_irradiance(gi_volume(frame.gi.x - 1), i.world, geometric, v) * asfloat(frame.debug.y);
    }
    g_screen_gi = !blend;
    // Screen-space AO on opaque pixels (M21 21.99); blended ones see through to other depths.
    g_ssao = blend ? 1.0 : ssao_ambient(frame, i.position.xy, i.world, geometric);
    // A blended pixel under Photon reads the froxel lighting volume (M9 9.8b1); under probe GI it
    // keeps its own probes' light.
    g_volume_gi = blend && frame.gi.x == 0 && frame.fog.y != 0;
    if (g_volume_gi) { g_gi_irradiance = volume_irradiance(frame, i.world, geometric); }
    if (frame.gi.z != 0 && g_screen_gi) {
        g_gi_irradiance = g_textures.tex[in_table(frame.gi.z - 1)].Load(int3(int2(i.position.xy) / 2, 0)).rgb * asfloat(frame.debug.y);
    }
    if (frame.gi.w != 0 && g_screen_gi) {
        bool second_hazy = !single && SHAPE_CLOSURES > 1 && has(g_closures[min(1u, SHAPE_CLOSURES - 1u)], FEATURE_HAZE);
        load_reflections(frame, i.position.xy, distance(frame.eye.xyz, i.world), has(c0, FEATURE_HAZE), second_hazy);
    }
    if (mode == MODE_SCREEN_GATHER) { return float4(g_gi_irradiance / 3.14159265, 1.0); }
    Entry ambient_light = single ? covered(slab_entry(frame, c0, 0, EVAL_AMBIENT, v, v, 0, false), cover)
                                 : run(frame, rows, EVAL_AMBIENT, v, v, g_at, 0, cover);
    if (mode == MODE_GI_ONLY) {
        float3 shown = fogged(frame, i.position, i.world, ambient_light.color, fog_coverage(flags, ambient_light.alpha));
        return finish(blend, shown, ambient_light.alpha);
    }
    // A material with ambient off (M21 21.85) keeps its lights and emission, not the ambient.
    if ((flags & FLAG_NO_AMBIENT) == 0) { lit += ambient_light.color; }
    // Emission is luminance in nits, exposed like light (ADR-0102); unlit surfaces return above.
    float3 emissive = ambient_light.emissive * asfloat(frame.debug.y);
    float alpha = ambient_light.alpha;
    if (mode == 7) {
        const float3 tints[5] = { float3(1.0, 0.3, 0.3), float3(0.3, 1.0, 0.3), float3(0.3, 0.4, 1.0), float3(1.0, 1.0, 0.3), float3(1.0) };
        uint cascade = cascade_of(frame, i.world);
        uint tint = cascade >= uint(frame.shadow.w) ? 4 : min(cascade, 3u); // white: no cascade
        return finish(blend, (lit + emissive) * tints[tint], alpha);
    }
    if (mode == MODE_SHADOW_TRANSMITTANCE) {
        float shade = dot(lit + emissive, float3(0.2126, 0.7152, 0.0722));
        return finish(blend, shade * transmittance_seen(frame, i.position, i.world, geometric, sun_layers), alpha);
    }
    if (mode >= MODE_VSM_PAGES && mode <= MODE_VSM_CACHE) {
        return finish(blend, (lit + emissive) * vsm_tint(frame, i.world, geometric, mode), alpha);
    }
    if (mode == 8) {
        float shade = dot(lit, float3(0.2126, 0.7152, 0.0722));
        return float4(lerp(float3(shade), cluster_heat(frame, i.position, i.world), 0.7), 1.0);
    }
    return finish(blend, fogged(frame, i.position, i.world, lit + emissive, fog_coverage(flags, alpha)), alpha);
}

// The editor's ground grid (ADR-0047): a quad on y = 0 under the eye, depth-tested against the
// scene; antialiased lines every unit, brighter every ten, red X and blue Z axes, fading out.
struct GridPush { uint frame; float extent; };
// The `motion` view's color of a motion of `px` pixels: black when still, hue by direction (right
// red, up green-yellow, left cyan, down blue-violet), full brightness from 16 pixels.
float3 motion_color(float2 px) {
    float len = length(px);
    if (len == 0.0) { return float3(0.0, 0.0, 0.0); }
    float hue = atan2(-px.y, px.x) / (2.0 * 3.14159265) + 1.0;
    float3 rgb = saturate(abs(frac(hue + float3(0.0, 2.0 / 3.0, 1.0 / 3.0)) * 6.0 - 3.0) - 1.0);
    return rgb * min(len / 16.0, 1.0);
}

static const uint MODE_MOTION = 17;

// The prepass target's normal at pixel `px`, as the `normals` view colours it (black without one).
float4 prepass_normal_view(Frame* frame, float2 px) {
    if (frame.gi.y == 0) { return float4(0.0, 0.0, 0.0, 1.0); }
    float4 t = g_textures.tex[in_table(frame.gi.y - 1)].Load(int3(int2(px), 0));
    return float4(gi_octa_decode(t.xy) * 0.5 + 0.5, 1.0);
}

// GI's debug view at pixel `px` (M9 9.9b): radiance exposed where the view holds it (w 1), else
// its colour as is; black without one.
float4 gi_debug_view(Frame* frame, float2 px) {
    if (frame.gi_view.x == 0) { return float4(0.0, 0.0, 0.0, 1.0); }
    float4 t = g_textures.tex[in_table(frame.gi_view.x - 1)].Load(int3(int2(px) / 2, 0));
    return float4(t.w > 0.5 ? t.rgb * asfloat(frame.debug.y) : t.rgb, 1.0);
}

// The camera prepass's normals target (M9 9.0b4): the first closure's shading normal (normal maps
// applied, facing the viewer) octahedral in xy, its roughness in z, and 1 + the view distance in
// w where a surface was drawn (0 where none; Photon's gather rebuilds positions from it, M9 9.6a);
// the same closure the `normals` and `roughness_metallic` views show. Every meshlet
// route's push constants start like `DrawPush` (frame, instances, item, materials, material).
struct PrepassNormalsOut { float4 normals : SV_Target0; PDO_FIELD };

[shader("fragment")]
PrepassNormalsOut prepass_normals_fs(VsOut i, bool front : SV_IsFrontFace, uniform DrawPush push) {
    g_front = front;
    Frame* frame = (Frame*)g_buffers.ptr[push.frame];
    uint4* rows = ((uint4*)g_buffers.ptr[push.materials]) + push.material;
#ifdef SHAPE_SHADER
    begin_prepass_shader(frame, push, rows, i);
#endif
    PrepassNormalsOut o;
#ifdef SHAPE_PDO
    o.pdo_depth = pushed_depth(frame.view_proj, i.world, drive_pdo(g_drives), i.position.z);
#endif
    Closure c = prepass_closure(frame, rows, 0, i, front, push.instances);
    o.normals = float4(gi_octa_encode(c.n), c.roughness, 1.0 + distance(frame.eye.xyz, i.world));
    return o;
}

#ifdef SHAPE_SHADER
// The prepass's mask test with the material's graph (`mask_alpha`, a local run), then its drives
// into `g_drives` for `prepass_closure` (which then skips its own test; ADR-0386).
void begin_prepass_shader(Frame* frame, DrawPush push, uint4* rows, VsOut i) {
    g_mip_bias = frame.temporal.z;
    begin_surface(i, push.instances);
    if ((rows[0].z & FLAG_MASK) != 0 && mask_alpha(frame, push, rows) < asfloat(rows[0].w)) { discard; }
    begin_shader(frame, push, rows);
}
#endif

// Closure `k` of the material at `rows` for the prepass (masked fragments discarded; with a shader
// graph, by `begin_prepass_shader` before it).
Closure prepass_closure(Frame* frame, uint4* rows, uint k, VsOut i, bool front, uint instances) {
    g_mip_bias = frame.temporal.z;
    begin_surface(i, instances);
#ifndef SHAPE_SHADER
    if ((rows[0].z & FLAG_MASK) != 0 && program_alpha(rows, g_at) < asfloat(rows[0].w)) { discard; }
#endif
    float3 v = normalize(frame.eye.xyz - i.world);
    uint4* r = rows + 1 + rows[0].y + k * CLOSURE_ROWS;
    return load_closure(frame, rows, r, i, front, v, false, closure_features(r, k), k);
}

// The prepass with its lobes target (M9 9.7c): the normals target as `prepass_normals_fs` writes
// it, and the second closure's shading normal (octahedral, xy) and 1 + its roughness (z; 0 with
// one closure), and in w the haze lobe of the first of the first two closures with one: +(1 + its
// roughness) on the first, −(1 + its roughness) on the second (0: no haze).
struct PrepassLobesOut { float4 normals : SV_Target0; float4 lobes : SV_Target1; PDO_FIELD };

[shader("fragment")]
PrepassLobesOut prepass_lobes_fs(VsOut i, bool front : SV_IsFrontFace, uniform DrawPush push) {
    g_front = front;
    Frame* frame = (Frame*)g_buffers.ptr[push.frame];
    uint4* rows = ((uint4*)g_buffers.ptr[push.materials]) + push.material;
#ifdef SHAPE_SHADER
    begin_prepass_shader(frame, push, rows, i);
#endif
    PrepassLobesOut o;
#ifdef SHAPE_PDO
    o.pdo_depth = pushed_depth(frame.view_proj, i.world, drive_pdo(g_drives), i.position.z);
#endif
    Closure c = prepass_closure(frame, rows, 0, i, front, push.instances);
    o.normals = float4(gi_octa_encode(c.n), c.roughness, 1.0 + distance(frame.eye.xyz, i.world));
    o.lobes = float4(0.0);
    if (has(c, FEATURE_HAZE)) { o.lobes.w = 1.0 + c.haze_roughness; }
    if (rows[0].x > 1) {
        Closure b = prepass_closure(frame, rows, 1, i, front, push.instances);
        o.lobes.xyz = float3(gi_octa_encode(b.n), 1.0 + b.roughness);
        if (o.lobes.w == 0.0 && has(b, FEATURE_HAZE)) { o.lobes.w = -(1.0 + b.haze_roughness); }
    }
    return o;
}

// The surface cache's capture (M9 9.3b; `src/gi/photon/capture.rs`): what `run` gives the
// `albedo` view (albedo and opacity; emission in nits, unexposed) and the first closure's shading
// normal (octahedral), the depth across the card (0 at its face) and coverage, for one card's
// orthographic frame block.
struct CaptureOut { float4 albedo : SV_Target0; float4 normal : SV_Target1; float4 emission : SV_Target2; };

[shader("fragment")]
CaptureOut card_capture_fs(VsOut i, bool front : SV_IsFrontFace, uniform DrawPush push) {
    g_front = front;
    Frame* frame = (Frame*)g_buffers.ptr[push.frame];
    g_mip_bias = frame.temporal.z;
    begin_surface(i, push.instances);
    uint4* rows = ((uint4*)g_buffers.ptr[push.materials]) + push.material;
    if ((rows[0].z & FLAG_MASK) != 0 && mask_alpha(frame, push, rows) < asfloat(rows[0].w)) { discard; }
#ifdef SHAPE_SHADER
    begin_shader(frame, push, rows);
#endif
    float3 v = normalize(frame.eye.xyz - i.world);
    [ForceUnroll]
    for (uint c = 0; c < SHAPE_CLOSURES; c++) {
        uint4* r = rows + 1 + rows[0].y + c * CLOSURE_ROWS;
        g_closures[c] = load_closure(frame, rows, r, i, front, v, LAYERED, closure_features(r, c), c);
    }
    Entry surface = run(frame, rows, EVAL_ALBEDO, v, v, g_at, 0, false);
    CaptureOut o;
    o.albedo = float4(surface.color, surface.alpha);
    o.normal = float4(gi_octa_encode(g_closures[0].n), 1.0 - i.position.z, 1.0);
    o.emission = float4(surface.emissive, 1.0);
    return o;
}

// Clears a card's rectangle before its capture (drawn with `sky_vs`).
[shader("fragment")]
CaptureOut card_clear_fs() {
    CaptureOut o;
    o.albedo = float4(0.0);
    o.normal = float4(0.0);
    o.emission = float4(0.0);
    return o;
}

// The forward pass's outputs, and a Pixel Depth Offset's depth (M21 21.71).
struct ShadedOut { float4 color : SV_Target0; float2 motion : SV_Target1; PDO_FIELD };

[shader("fragment")]
ShadedOut fs(VsOut i, bool front : SV_IsFrontFace, uniform DrawPush push) {
    g_front = front;
    ShadedOut o;
    o.color = shade_pixel(i, front, push);
    Frame* frame = (Frame*)g_buffers.ptr[push.frame];
#ifdef SHAPE_PDO
    // `shade_pixel` ran the graph into `g_drives` on every path that keeps the fragment.
    o.pdo_depth = pushed_depth(frame.view_proj, i.world, drive_pdo(g_drives), i.position.z);
#endif
    // HDR alpha is the reactive mask (M4 4.6): blended draws add their coverage, opaque ones none.
    uint flags = (((uint4*)g_buffers.ptr[push.materials]) + push.material)[0].z;
    if ((flags & FLAG_BLEND) == 0) { o.color.a = 0.0; }
    o.motion = clip_uv(i.clip) - clip_uv(i.prev_clip);
    if (frame.debug.x == MODE_MOTION) {
        o.color = float4(motion_color(o.motion * frame.screen.xy), 1.0);
    }
    return o;
}

struct GridOut { float4 position : SV_Position; float3 world : WORLD; };

[shader("vertex")]
GridOut grid_vs(uint vid : SV_VertexID, uniform GridPush push) {
    Frame* frame = (Frame*)g_buffers.ptr[push.frame];
    const float2 corners[6] = { float2(-1, -1), float2(1, -1), float2(1, 1), float2(-1, -1), float2(1, 1), float2(-1, 1) };
    float2 c = corners[vid] * push.extent + frame.eye.xz;
    GridOut o;
    o.world = float3(c.x, 0.0, c.y);
    o.position = jittered(frame, xform(frame.view_proj, float4(o.world, 1.0)));
    return o;
}

/// Coverage of lines every `spacing` units at `p` (antialiased over about a pixel).
float grid_lines(float2 p, float spacing) {
    float2 q = p / spacing;
    float2 g = abs(frac(q - 0.5) - 0.5) / max(fwidth(q), 1e-4);
    return 1.0 - min(min(g.x, g.y), 1.0);
}

[shader("fragment")]
ForwardOut grid_fs(GridOut i, uniform GridPush push) {
    Frame* frame = (Frame*)g_buffers.ptr[push.frame];
    float2 p = i.world.xz;
    float minor = grid_lines(p, 1.0) * 0.35;
    float major = grid_lines(p, 10.0) * 0.6;
    float2 w = max(fwidth(p), 1e-4);
    float x_axis = 1.0 - min(abs(p.y) / w.y, 1.0);
    float z_axis = 1.0 - min(abs(p.x) / w.x, 1.0);
    float3 color = float3(0.35, 0.35, 0.35);
    float alpha = max(minor, major);
    if (x_axis > 0.0) { color = lerp(color, float3(0.75, 0.15, 0.15), x_axis); alpha = max(alpha, x_axis); }
    if (z_axis > 0.0) { color = lerp(color, float3(0.15, 0.3, 0.8), z_axis); alpha = max(alpha, z_axis); }
    float fade = 1.0 - smoothstep(push.extent * 0.4, push.extent, length(p - frame.eye.xz));
    alpha *= fade;
    ForwardOut o;
    o.color = float4(color * alpha, alpha);
    o.motion = float2(0.0, 0.0); // masked: the grid writes no motion
    return o;
}
