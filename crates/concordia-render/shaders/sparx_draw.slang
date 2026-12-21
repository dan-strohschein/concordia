// Sparx sprites (M11 11.8, ADR-0241 items 5, 7, 8): four corners per particle (two triangles,
// six vertices) pulled from the pool's attribute regions through the alive list, or the sorted
// list, drawn by `DrawIndirect` with the finalized arguments (first instance `s * capacity`, so
// the raw instance index names the slice). The fragment shades the material's first closure
// (closure budget 1) tinted by the particle's color, soft-faded against the camera prepass's
// depth, fogged with its coverage; `concordia_render::sparx::draw` mirrors the corners.
import bindless;
import forward;
import material;
import gi;
import vsm;
// A particle material's graph (M21 21.47): `forward`'s imports of it aren't re-exported.
#ifdef SHAPE_SHADER
import shader_lib;
import shader_graph;
#endif

// One sprite draw's description, `SPARX_ROW_WORDS` words (`draw::SpriteRow`).
// buffers = (attributes, list, instance matrices, scene depth texture + 1 (0: no soft fade));
// shape = (capacity, list stride per slice, words of a slice's attributes, flags);
// attrs = word offsets in a slice's region of position, velocity, size, color;
// more = of rotation, frame, age, lifetime (SPARX_NO_ATTRIBUTE: unwritten);
// axis = (facing axis or custom up, soft fade distance); grid = (flipbook columns, rows, pivot);
// mesh = a mesh particle's position, normal and UV streams and its orientation (M11 11.8.3);
// face = (custom facing normal, dynamic parameter attribute); quat, scale, spin = the mesh pose
// (its rotation, per-axis scale and spin axis; M21 21.47).
struct SpriteRow { uint4 buffers; uint4 shape; uint4 attrs; uint4 more; float4 axis; uint4 grid; uint4 mesh; uint4 face; float4 quat; float4 scale; float4 spin; };

struct SparxDrawPush { uint frame; uint materials; uint material; uint rows; uint row; };

static const uint SPARX_NO_ATTRIBUTE = 0xffffffffu;
// Flags: facing in bits 0-1 (0 camera, 1 velocity, 2 axis, 3 custom), then lit, additive, alpha
// clip.
static const uint SPRITE_FACING = 3u;
static const uint SPRITE_LIT = 4u;
static const uint SPRITE_ADDITIVE = 8u;
static const uint SPRITE_CLIP = 16u;
// An opaque (`AlphaClip`) mesh particle: writes depth, no reactive mask; blended meshes draw as
// sprites blend (M21 21.75).
static const uint SPRITE_OPAQUE = 32u;
// Mesh orientation (`mesh.w`): none, +Y along the velocity, spun by `rotation` about the spin
// axis, facing the camera (+Z back toward it) and spun about the spin axis.
static const uint ORIENT_VELOCITY = 1u;
static const uint ORIENT_ROTATION = 2u;
static const uint ORIENT_CAMERA = 3u;
// What an unwritten size or color reads (`draw::FALLBACK_SIZE`).
static const float SPRITE_FALLBACK_SIZE = 0.1;

struct SpriteOut {
    float4 position : SV_Position;
    float3 world : WORLD;
    float3 normal : NORMAL;
    float2 uv : UV;
    float4 tint : TINT;
    float distance : DISTANCE;
    // The particle's dynamic material parameters (the material's instance custom data).
    float4 custom : CUSTOM;
};

float sprite_f32(uint* pool, uint at, uint slot) { return asfloat(pool[at + slot]); }
float3 sprite_f3(uint* pool, uint at, uint slot) {
    uint w = at + slot * 4u;
    return asfloat(uint3(pool[w], pool[w + 1u], pool[w + 2u]));
}

// The corner offsets of a sprite at `center` (`draw::sprite_corners`): `right` and `up` span the
// quad, `size` wide and high, turned by `rotation` about the view when it faces the camera.
void sprite_axes(Frame* frame, uint facing, float3 center, float3 velocity, float3 axis, float3 normal, float rotation, out float3 right, out float3 up) {
    float3 cam_right = float3(frame.view[0].x, frame.view[1].x, frame.view[2].x);
    float3 cam_up = float3(frame.view[0].y, frame.view[1].y, frame.view[2].y);
    sprite_basis(cam_right, cam_up, frame.eye.xyz - center, facing, velocity, axis, normal, rotation, right, up);
}

// `sprite_axes` for a viewer at `to_eye` from the centre whose own right and up are `face_right`
// and `face_up` (the camera's, or a light's for the particle's shadow, M10 10.3b). A custom
// facing looks along its fixed `normal` whoever views it, turned by `rotation` in its plane.
void sprite_basis(float3 face_right, float3 face_up, float3 to_eye, uint facing, float3 velocity, float3 axis, float3 normal, float rotation, out float3 right, out float3 up) {
    float3 along = facing == 1u ? velocity : axis;
    if (facing == 3u) { to_eye = normal; }
    float3 across = cross(along, to_eye);
    if (facing == 0u || dot(along, along) < 1e-12 || dot(across, across) < 1e-12 * dot(along, along) * dot(to_eye, to_eye)) {
        float c = cos(rotation);
        float s = sin(rotation);
        right = face_right * c + face_up * s;
        up = face_up * c - face_right * s;
        return;
    }
    up = normalize(along);
    right = normalize(cross(up, to_eye));
    if (facing == 3u) {
        float c = cos(rotation);
        float s = sin(rotation);
        float3 r0 = right;
        right = r0 * c + up * s;
        up = up * c - r0 * s;
    }
}

// One particle as a sprite reads it (slot `i` of slice `s`'s list): its centre and velocity in
// world space, size, tint, rotation and flipbook cell.
struct SpriteParticle { float3 center; float3 velocity; float2 size; float4 tint; float rotation; uint cell; float4 custom; };

// Attribute `at`'s `float4` of slot `slot` (zero when the layout lacks it).
float4 sprite_f4_or_zero(uint* pool, uint at, uint slot) {
    if (at == SPARX_NO_ATTRIBUTE) { return float4(0.0); }
    uint w = at + slot * 4u;
    return asfloat(uint4(pool[w], pool[w + 1u], pool[w + 2u], pool[w + 3u]));
}

SpriteParticle sprite_particle(SpriteRow r, uint s, uint i) {
    uint slot = ((uint*)g_buffers.ptr[r.buffers.y])[s * r.shape.y + i];
    uint* pool = ((uint*)g_buffers.ptr[r.buffers.x]) + s * r.shape.z;
    uint4* m = ((uint4*)g_buffers.ptr[r.buffers.z]) + s * 4u;
    float4 model[4] = { asfloat(m[0]), asfloat(m[1]), asfloat(m[2]), asfloat(m[3]) };
    SpriteParticle p;
    p.center = xform(model, float4(sprite_f3(pool, r.attrs.x, slot), 1.0)).xyz;
    p.velocity = xform(model, float4(sprite_f3(pool, r.attrs.y, slot), 0.0)).xyz;
    p.size = float2(SPRITE_FALLBACK_SIZE);
    if (r.attrs.z != SPARX_NO_ATTRIBUTE) { p.size = asfloat(uint2(pool[r.attrs.z + slot * 2u], pool[r.attrs.z + slot * 2u + 1u])); }
    p.tint = float4(1.0);
    if (r.attrs.w != SPARX_NO_ATTRIBUTE) {
        uint w = r.attrs.w + slot * 4u;
        p.tint = asfloat(uint4(pool[w], pool[w + 1u], pool[w + 2u], pool[w + 3u]));
    }
    p.rotation = r.more.x != SPARX_NO_ATTRIBUTE ? sprite_f32(pool, r.more.x, slot) : 0.0;
    p.custom = sprite_f4_or_zero(pool, r.face.w, slot);
    // The flipbook cell: the `frame` attribute, else the particle's share of its life.
    uint cells = max(r.grid.x, 1u) * max(r.grid.y, 1u);
    p.cell = 0u;
    if (r.more.y != SPARX_NO_ATTRIBUTE) {
        p.cell = pool[r.more.y + slot] % cells;
    } else if (cells > 1u) {
        float life = sprite_f32(pool, r.more.z, slot) / max(sprite_f32(pool, r.more.w, slot), 1e-6);
        p.cell = min(uint(max(life, 0.0) * float(cells)), cells - 1u);
    }
    return p;
}

// Corner `vid % 6` of a quad (two triangles), in [0, 1]².
float2 sprite_corner(uint vid) {
    const float2 corners[6] = { float2(0, 0), float2(1, 0), float2(1, 1), float2(0, 0), float2(1, 1), float2(0, 1) };
    return corners[vid % 6u];
}

// Corner `c` of particle `p` spanned by `right` and `up`, in world space, with the row's pivot
// (texture coordinates, v down) on the particle.
float3 sprite_world(SpriteRow r, SpriteParticle p, float3 right, float3 up, float2 c) {
    float2 pivot = float2(asfloat(r.grid.z), 1.0 - asfloat(r.grid.w));
    return p.center + right * ((c.x - pivot.x) * p.size.x) + up * ((c.y - pivot.y) * p.size.y);
}

// Corner `c`'s texture coordinate in particle `p`'s flipbook cell.
float2 sprite_uv(SpriteRow r, SpriteParticle p, float2 c) {
    uint columns = max(r.grid.x, 1u);
    uint rows = max(r.grid.y, 1u);
    float2 cell_at = float2(float(p.cell % columns), float(p.cell / columns));
    return (cell_at + float2(c.x, 1.0 - c.y)) / float2(float(columns), float(rows));
}

[shader("vertex")]
SpriteOut sparx_sprite_vs(uint vid : SV_VertexID, uint raw : SV_VulkanInstanceID, uniform SparxDrawPush push) {
    Frame* frame = (Frame*)g_buffers.ptr[push.frame];
    SpriteRow r = ((SpriteRow*)g_buffers.ptr[push.rows])[push.row];
    uint capacity = r.shape.x;
    uint s = raw / capacity;
    SpriteParticle p = sprite_particle(r, s, raw - s * capacity);
    float3 right;
    float3 up;
    sprite_axes(frame, r.shape.w & SPRITE_FACING, p.center, p.velocity, r.axis.xyz, asfloat(r.face.xyz), p.rotation, right, up);
    float2 c = sprite_corner(vid);
    float3 world = sprite_world(r, p, right, up, c);
    SpriteOut o;
    o.world = world;
    float4 clip = xform(frame.view_proj, float4(world, 1.0));
    o.position = jittered(frame, clip);
    o.normal = normalize(frame.eye.xyz - p.center);
    o.uv = sprite_uv(r, p, c);
    o.tint = p.tint;
    o.distance = -xform(frame.view, float4(world, 1.0)).z;
    o.custom = p.custom;
    return o;
}

// Ribbons (M11 11.9): segment `i` of slice `s` (the raw instance index `s * padded + i`, from
// `sparx_ribbon.slang`'s draw arguments) joins strip records `i` and `i + 1`; an entry that
// doesn't join its successor gives an empty segment. The row's `buffers.x` is the strip records,
// `shape.x` the entries per slice; the fragment is `sparx_sprite_fs`, so ribbons shade, fog and
// write the reactive mask exactly as sprites do.
static const uint RIBBON_STRIP_WORDS = 16u;

float3 ribbon_f3(uint* r, uint at) { return asfloat(uint3(r[at], r[at + 1u], r[at + 2u])); }

[shader("vertex")]
SpriteOut sparx_ribbon_vs(uint vid : SV_VertexID, uint raw : SV_VulkanInstanceID, uniform SparxDrawPush push) {
    Frame* frame = (Frame*)g_buffers.ptr[push.frame];
    SpriteRow r = ((SpriteRow*)g_buffers.ptr[push.rows])[push.row];
    uint* strips = (uint*)g_buffers.ptr[r.buffers.x];
    uint* here = strips + raw * RIBBON_STRIP_WORDS;
    // Corners as (which point, which edge): two triangles over the segment.
    const uint2 corners[6] = { uint2(0, 0), uint2(0, 1), uint2(1, 1), uint2(0, 0), uint2(1, 1), uint2(1, 0) };
    uint2 c = corners[vid % 6u];
    uint* at = here + c.x * RIBBON_STRIP_WORDS;
    float3 world = ribbon_f3(at, c.y == 0u ? 0u : 4u);
    SpriteOut o;
    o.world = world;
    o.position = here[7] != 0u ? jittered(frame, xform(frame.view_proj, float4(world, 1.0))) : float4(0.0, 0.0, 0.0, 1.0);
    o.normal = normalize(ribbon_f3(at, 12u));
    o.uv = float2(asfloat(at[3]), float(c.y));
    o.tint = asfloat(uint4(at[8], at[9], at[10], at[11]));
    o.distance = -xform(frame.view, float4(world, 1.0)).z;
    o.custom = float4(0.0);
    return o;
}

// A rotation taking +Y to `dir` (unit), any twist: the shortest arc.
float3x3 sparx_turn_y_to(float3 dir) {
    float3 y = float3(0.0, 1.0, 0.0);
    float c = dot(y, dir);
    if (c > 0.9999) { return float3x3(1, 0, 0, 0, 1, 0, 0, 0, 1); }
    if (c < -0.9999) { return float3x3(1, 0, 0, 0, -1, 0, 0, 0, -1); }
    float3 a = normalize(cross(y, dir));
    float s = sqrt(1.0 - c * c);
    float t = 1.0 - c;
    return float3x3(
        t * a.x * a.x + c, t * a.x * a.y - s * a.z, t * a.x * a.z + s * a.y,
        t * a.x * a.y + s * a.z, t * a.y * a.y + c, t * a.y * a.z - s * a.x,
        t * a.x * a.z - s * a.y, t * a.y * a.z + s * a.x, t * a.z * a.z + c);
}

// `v` turned by unit quaternion `q` (x, y, z, w).
float3 sparx_quat_rotate(float4 q, float3 v) {
    float3 t = 2.0 * cross(q.xyz, v);
    return v + q.w * t + cross(q.xyz, t);
}

// `v` turned by `angle` radians about unit `axis` (Rodrigues).
float3 sparx_axis_rotate(float3 axis, float angle, float3 v) {
    float c = cos(angle);
    float s = sin(angle);
    return v * c + cross(axis, v) * s + axis * (dot(axis, v) * (1.0 - c));
}

// A mesh particle's vertex (M11 11.8.3; the pose M21 21.47): `DrawIndexedIndirect` over the mesh's
// indices, one instance per particle (first instance `slice * capacity`). The mesh is scaled by
// the pose per axis, turned by its rotation, spun by the `rotation` attribute about the spin axis
// (`Rotation`, `Camera`), scaled by the size attribute's x (1 when unwritten), turned as `mesh.w`
// says (`Camera`: its axes along the camera's), placed at the particle and moved with the
// instance (Local) like a sprite. `draw::mesh_vertex` mirrors it.
[shader("vertex")]
SpriteOut sparx_mesh_vs(uint vid : SV_VertexID, uint raw : SV_VulkanInstanceID, uniform SparxDrawPush push) {
    Frame* frame = (Frame*)g_buffers.ptr[push.frame];
    SpriteRow r = ((SpriteRow*)g_buffers.ptr[push.rows])[push.row];
    uint capacity = r.shape.x;
    uint s = raw / capacity;
    uint i = raw - s * capacity;
    uint slot = ((uint*)g_buffers.ptr[r.buffers.y])[s * r.shape.y + i];
    uint* pool = ((uint*)g_buffers.ptr[r.buffers.x]) + s * r.shape.z;
    uint4* m = ((uint4*)g_buffers.ptr[r.buffers.z]) + s * 4u;
    float4 model[4] = { asfloat(m[0]), asfloat(m[1]), asfloat(m[2]), asfloat(m[3]) };
    float3 velocity = sprite_f3(pool, r.attrs.y, slot);
    float size = r.attrs.z != SPARX_NO_ATTRIBUTE ? asfloat(pool[r.attrs.z + slot * 2u]) : 1.0;
    float angle = r.more.x != SPARX_NO_ATTRIBUTE ? sprite_f32(pool, r.more.x, slot) : 0.0;
    uint orient = r.mesh.w;
    bool spins = orient == ORIENT_ROTATION || orient == ORIENT_CAMERA;
    float3 v = sparx_quat_rotate(r.quat, read3(r.mesh.x, vid) * r.scale.xyz);
    float3 n = sparx_quat_rotate(r.quat, read3(r.mesh.y, vid) / max(abs(r.scale.xyz), float3(1e-6)) * sign(r.scale.xyz));
    if (spins) {
        v = sparx_axis_rotate(r.spin.xyz, angle, v);
        n = sparx_axis_rotate(r.spin.xyz, angle, n);
    }
    v *= size;
    float3 center = xform(model, float4(sprite_f3(pool, r.attrs.x, slot), 1.0)).xyz;
    float3 world;
    if (orient == ORIENT_CAMERA) {
        float3 cam_right = float3(frame.view[0].x, frame.view[1].x, frame.view[2].x);
        float3 cam_up = float3(frame.view[0].y, frame.view[1].y, frame.view[2].y);
        float3 cam_back = float3(frame.view[0].z, frame.view[1].z, frame.view[2].z);
        world = center + cam_right * v.x + cam_up * v.y + cam_back * v.z;
        n = cam_right * n.x + cam_up * n.y + cam_back * n.z;
    } else {
        float3x3 turn = float3x3(1, 0, 0, 0, 1, 0, 0, 0, 1);
        if (orient == ORIENT_VELOCITY && dot(velocity, velocity) > 1e-12) {
            turn = sparx_turn_y_to(normalize(velocity));
        }
        world = center + xform(model, float4(mul(turn, v), 0.0)).xyz;
        n = xform(model, float4(mul(turn, n), 0.0)).xyz;
    }
    SpriteOut o;
    o.world = world;
    o.position = jittered(frame, xform(frame.view_proj, float4(world, 1.0)));
    o.normal = normalize(n);
    o.uv = ((float2*)g_buffers.ptr[r.mesh.z])[vid];
    o.tint = sprite_f4_or_zero(pool, r.attrs.w, slot);
    if (r.attrs.w == SPARX_NO_ATTRIBUTE) { o.tint = float4(1.0); }
    o.distance = -xform(frame.view, float4(world, 1.0)).z;
    o.custom = sprite_f4_or_zero(pool, r.face.w, slot);
    return o;
}

// How far in front of the opaque surface under it the fragment is, over the fade distance, in
// [0, 1] (Lorach 2007); 1 without a fade.
float soft_fade(Frame* frame, SpriteRow r, SpriteOut i) {
    if (r.buffers.w == 0u) { return 1.0; }
    float depth = g_textures.tex[in_table(r.buffers.w - 1u)].Load(int3(int2(i.position.xy), 0)).r;
    if (depth <= 0.0) { return 1.0; } // nothing drawn there: the sky
    // The surface's view distance from its reverse-Z depth: unproject the pixel at that depth.
    float2 ndc = (i.position.xy / frame.screen.xy) * float2(2.0, -2.0) + float2(-1.0, 1.0);
    float4 p = xform(frame.inv_view_proj, float4(ndc, depth, 1.0));
    float surface = -xform(frame.view, float4(p.xyz / p.w, 1.0)).z;
    return saturate((surface - i.distance) / max(r.axis.w, 1e-6));
}

#ifdef SHAPE_SHADER
// The material's graph run at the particle's point, its custom data the graph's instance custom
// data (M21 21.47); the first closure's driven factors replace its own, as `drive_closure` does.
void drive_sprite(Frame* frame, SparxDrawPush push, uint4* rows, inout Closure c, UvPoint at, SpriteOut i) {
    float4x4 one = float4x4(1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1);
    ShaderCx<MaterialData> cx = shader_cx_of(frame, push.materials, push.material, at, 0, 0.0, one, float3x3(1, 0, 0, 0, 1, 0, 0, 0, 1));
    cx.d.particle = 1;
    cx.d.custom = i.custom;
    cx.i.pixel = i.position.xy;
    float4 d[SHADER_DRIVE_SLOTS];
    shader_run(cx, d);
    uint4 raw = rows[shader_base(rows)];
    float3 e = asfloat(raw.xyz);
    float strength = asfloat(raw.w);
    bool emission = false;
    [ForceUnroll]
    for (uint u = 0; u < SHAPE_DRIVE_USES; u++) {
        uint field = DRIVE_FIELD[u];
        if (DRIVE_DST[u] != 0 || field > DRIVE_TRANSMITTANCE || field == DRIVE_OCCLUSION || field == DRIVE_NORMAL) { continue; }
        drive_factor(c, field, d[DRIVE_SRC[u]], e, strength, emission);
    }
    if (emission) { c.emissive = e * strength; }
}
#endif

// The particle's closure: the material's first (its graph's drives applied when it has one), its
// color and alpha times the particle's tint.
Closure sprite_closure(Frame* frame, SparxDrawPush push, uint4* rows, SpriteOut i, float3 v, float fade) {
    uint4* r = rows + 1 + rows[0].y;
    Closure c = closure_factors(r, closure_features(r, 0));
    UvPoint at = flat_point(i.uv, i.world, i.normal);
    Projection pr = projection_of(r);
    float4 one = float4(1.0);
    apply_texels(c, read_tex(rows, r[7].x, r[8].x, pr, at, one), read_tex(rows, r[6].w, r[9].x, pr, at, one),
                 read_tex(rows, r[7].y, r[8].y, pr, at, one));
#ifdef SHAPE_SHADER
    drive_sprite(frame, push, rows, c, at, i);
#endif
    c.base *= i.tint.rgb;
    c.emissive *= i.tint.rgb;
    c.alpha *= i.tint.a * fade;
    finish_closure(c, tables_of(frame), normalize(i.normal), v, false);
    return c;
}

// A lit sprite (V6): one closure facing the camera, lit by the sun through the same VSM or CSM
// sampling blended surfaces use (shadows received, none cast: V8), the clustered lights, and
// indirect light: the froxel lighting volume under Photon, the probes under probe GI, the
// environment without GI; additive sprites take no indirect light. Premultiplied by coverage.
float3 sprite_lit(Frame* frame, Closure c, SpriteOut i, float3 v, bool additive) {
    float3 n = normalize(i.normal);
    float3 to_sun = -normalize(frame.light_dir.xyz);
    uint mode = frame.debug.x;
    float3 lit = float3(0.0);
    if (mode != MODE_GI_ONLY) {
        if (any(frame.light_radiance.rgb > 0.0)) {
            float shadow = frame.vsm.x != 0 ? vsm_sun_shadow(frame, i.world, n, to_sun, i.position.xy) : sun_shadow(frame, i.world, n, to_sun);
            lit = lit_single(frame, c, v, to_sun, true) * frame.light_radiance.rgb * shadow;
            if (frame.layer.x != 0) { lit *= sun_through(frame, i.world, n, to_sun); }
        }
        lit += punctual_single(frame, i.position, i.world, n, c, v, true);
        lit += c.emissive * c.alpha * asfloat(frame.debug.y);
    }
    if (additive) { return lit; }
    if (frame.gi.x != 0) {
        g_gi_irradiance = gi_irradiance(gi_volume(frame.gi.x - 1), i.world, n, v) * asfloat(frame.debug.y);
    }
    g_screen_gi = false;
    g_volume_gi = frame.gi.x == 0 && frame.fog.y != 0;
    if (g_volume_gi) { g_gi_irradiance = volume_irradiance(frame, i.world, n); }
    return lit + covered(slab_entry(frame, c, 0, EVAL_AMBIENT, v, v, 0, false), true).color;
}

[shader("fragment")]
ForwardOut sparx_sprite_fs(SpriteOut i, uniform SparxDrawPush push) {
    Frame* frame = (Frame*)g_buffers.ptr[push.frame];
    SpriteRow r = ((SpriteRow*)g_buffers.ptr[push.rows])[push.row];
    uint4* rows = ((uint4*)g_buffers.ptr[push.materials]) + push.material;
    float3 v = normalize(frame.eye.xyz - i.world);
    Closure c = sprite_closure(frame, push, rows, i, v, soft_fade(frame, r, i));
    uint flags = r.shape.w;
    bool clip = (flags & SPRITE_CLIP) != 0u;
    if (clip && c.alpha < 0.5) { discard; }
    // The overdraw views count each covering particle (the pipeline adds; M11 11.8.3).
    if (frame.debug.x == 6u || frame.debug.x == MODE_VFX_OVERDRAW) {
        if (c.alpha < 1.0 / 255.0) { discard; }
        ForwardOut counted;
        counted.color = float4(0.12, 0.06, 0.02, 1.0);
        counted.motion = float2(0.0);
        return counted;
    }
    bool opaque = (flags & SPRITE_OPAQUE) != 0u;
    clip = clip || opaque;
    float alpha = clip ? 1.0 : saturate(c.alpha);
    bool additive = (flags & SPRITE_ADDITIVE) != 0u;
    float cover = clip ? 1.0 : alpha;
    float3 shown;
    if ((flags & SPRITE_LIT) != 0u) {
        shown = sprite_lit(frame, c, i, v, additive) * (clip ? 1.0 / max(c.alpha, 1e-4) : 1.0);
    } else if (frame.debug.x == MODE_GI_ONLY) {
        shown = float3(0.0); // unlit: no indirect light (9.8b1's `gi_only` shows unlit surfaces black)
    } else {
        // Unlit: the material's albedo plus its emission, read as luminance and exposed like light
        // (scene-referred, ADR-0102's 2026-12-01 amendment; forward's unlit surfaces aren't).
        shown = (albedo_of(c) + c.emissive) * asfloat(frame.debug.y) * cover;
    }
    // Additive light adds no fog of its own: the fog only dims it.
    shown = fogged(frame, i.position, i.world, shown, additive ? 0.0 : alpha);
    ForwardOut o;
    // Alpha: the reactive mask (M4 4.6), as blended surfaces write it; none for opaque meshes.
    o.color = float4(shown, opaque ? 0.0 : alpha);
    o.motion = float2(0.0);
    return o;
}

// Particle shadows (M10 10.3b, ADR-0221; additive sprites cast whole quads, M21 21.94): a casting sprite's quad faces the light (the sun, or a
// local light's position), so its whole area shades what lies behind it, and writes its coverage
// into the light's transmittance layer as a blended caster does: the nearest depth and its optical
// depth, hue × (1 − alpha) under `blended_transmittance`. Never opaque depth. Both draw six vertices
// per slot of the slice, those past its alive count (the pool's counters, seen or not) collapsed:
// CSM per cascade (`sparx_shadow_vs`), VSM per binned page pair (`sparx_page_vs`).
struct SparxShadowPush { uint frame; uint materials; uint material; uint rows; uint row; uint cascade; uint pairs; uint bases; uint draw; uint counters; uint alive; uint slice; };

struct SparxShadowOut {
    float4 position : SV_Position;
    float2 uv : UV;
    float4 tint : TINT;
    nointerpolation uint2 page : PAGE;
};

// A basis across direction `n` (unit): right and up, so a quad spanned by them faces `n`.
void facing_basis(float3 n, out float3 right, out float3 up) {
    float3 helper = abs(n.y) < 0.99 ? float3(0.0, 1.0, 0.0) : float3(1.0, 0.0, 0.0);
    right = normalize(cross(helper, n));
    up = cross(n, right);
}

// Corner `c` of particle `p`'s quad facing a light at `to_light` from its centre (a direction for
// the sun), turned and oriented as the renderer's facing says.
float3 shadow_sprite_world(SpriteRow r, SpriteParticle p, float3 to_light, float2 c) {
    float3 face_right;
    float3 face_up;
    facing_basis(normalize(to_light), face_right, face_up);
    float3 right;
    float3 up;
    sprite_basis(face_right, face_up, to_light, r.shape.w & SPRITE_FACING, p.velocity, r.axis.xyz, asfloat(r.face.xyz), p.rotation, right, up);
    return sprite_world(r, p, right, up, c);
}

SparxShadowOut shadow_out(float4 position, SpriteRow r, SpriteParticle p, float2 c, uint2 page) {
    SparxShadowOut o;
    o.position = position;
    o.uv = sprite_uv(r, p, c);
    o.tint = p.tint;
    o.page = page;
    return o;
}

// Whether slot `vid / 6` of the push's slice holds a live particle.
bool shadow_alive(SparxShadowPush push, uint vid) {
    return vid / 6u < g_buffers.ptr[push.counters][push.alive];
}

// A collapsed vertex (no triangle).
SparxShadowOut shadow_none() {
    SparxShadowOut o;
    o.position = float4(0.0, 0.0, 0.0, 1.0);
    o.uv = float2(0.0);
    o.tint = float4(0.0);
    o.page = uint2(0u);
    return o;
}

[shader("vertex")]
SparxShadowOut sparx_shadow_vs(uint vid : SV_VertexID, uniform SparxShadowPush push) {
    Frame* frame = (Frame*)g_buffers.ptr[push.frame];
    SpriteRow r = ((SpriteRow*)g_buffers.ptr[push.rows])[push.row];
    if (!shadow_alive(push, vid)) { return shadow_none(); }
    SpriteParticle p = sprite_particle(r, push.slice, vid / 6u);
    float2 c = sprite_corner(vid);
    float3 world = shadow_sprite_world(r, p, -normalize(frame.light_dir.xyz), c);
    return shadow_out(cascade_xform(frame, push.cascade, float4(world, 1.0)), r, p, c, uint2(0u));
}

[shader("vertex")]
SparxShadowOut sparx_page_vs(uint vid : SV_VertexID, uint iid : SV_InstanceID, uniform SparxShadowPush push) {
    Frame* frame = (Frame*)g_buffers.ptr[push.frame];
    SpriteRow r = ((SpriteRow*)g_buffers.ptr[push.rows])[push.row];
    if (!shadow_alive(push, vid)) { return shadow_none(); }
    uint4 pair = ((uint4*)g_buffers.ptr[push.pairs])[g_buffers.ptr[push.bases][push.draw] + iid];
    SpriteParticle p = sprite_particle(r, push.slice, vid / 6u);
    VsmParams* vp = vsm_params(frame.vsm.y);
    float3 to_light = -normalize(frame.light_dir.xyz);
    if (pair.y >= vp.counts.x) {
        uint slot = (pair.y - vp.counts.x) / VSM_LOCAL_MIPS / VSM_FACES;
        to_light = vsm_local(vp, slot).position_range.xyz - p.center;
    }
    float2 c = sprite_corner(vid);
    float3 world = shadow_sprite_world(r, p, to_light, c);
    float4 position = vsm_page_position(frame.vsm.y, frame.vsm.x - 1, pair.y, pair.z, world);
    return shadow_out(position, r, p, c, uint2(pair.w, frame.vsm.y));
}

// What particle fragment `i` of the material at `rows` lets through (`t`); false where it covers
// nothing (alpha 0, or below one half when it clips). An additive sprite covers its whole quad and
// lets nothing through, as Godot's additive material with transparency off casts (M21 21.94).
bool particle_transmittance(SpriteRow r, uint4* rows, SparxShadowOut i, out float3 t) {
    if ((r.shape.w & SPRITE_ADDITIVE) != 0u) {
        t = float3(0.0);
        return true;
    }
    // Shadow quads carry no position: a projected particle material reads its first projection.
    UvPoint at = flat_point(i.uv, float3(0.0), float3(1.0, 0.0, 0.0));
    float alpha = saturate(program_alpha(rows, at) * i.tint.a);
    t = float3(1.0);
    if ((r.shape.w & SPRITE_CLIP) != 0u) {
        if (alpha < 0.5) { return false; }
        alpha = 1.0;
    }
    if (alpha <= 0.0) { return false; }
    t = blended_transmittance(program_tint(rows, at) * i.tint.rgb, alpha);
    return true;
}

bool shadow_fragment(SparxShadowOut i, SparxShadowPush push, out float3 t) {
    SpriteRow r = ((SpriteRow*)g_buffers.ptr[push.rows])[push.row];
    return particle_transmittance(r, ((uint4*)g_buffers.ptr[push.materials]) + push.material, i, t);
}

// A cascade layer's nearest depth: covering fragments only.
[shader("fragment")]
void sparx_shadow_cover_fs(SparxShadowOut i, uniform SparxShadowPush push) {
    float3 t;
    if (!shadow_fragment(i, push, t)) { discard; }
}

// A cascade layer's optical depth (additive blending sums the casters).
[shader("fragment")]
float4 sparx_shadow_optical_fs(SparxShadowOut i, uniform SparxShadowPush push) : SV_Target0 {
    float3 t;
    if (!shadow_fragment(i, push, t)) { discard; }
    return float4(optical_stops(t), 0.0);
}

// A page's layer: the nearest depth and the optical depth added (`vsm_layer_write`).
[shader("fragment")]
void sparx_page_fs(SparxShadowOut i, uniform SparxShadowPush push) {
    Frame* frame = (Frame*)g_buffers.ptr[push.frame];
    float3 t;
    if (frame.layer.y == 0 || !shadow_fragment(i, push, t)) { return; }
    vsm_layer_write(frame.layer.y - 1, i.page.x, i.position, t);
}
