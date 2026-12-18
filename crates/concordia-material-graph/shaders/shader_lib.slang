// The helpers generated shader-graph code imports (ADR-0386): the GPU twin of the crate's
// `noise.rs` and op evaluations. Change the Rust and the Slang together.
module shader_lib;

// What a caller supplies: the program's literal values and its textures.
public interface IShaderData
{
    // Literal slot `n` (unused components zero).
    float4 slot(uint n);
    // Texture `k` of the program at `uv`, linear RGBA.
    float4 sample(uint k, float2 uv);
    // Texture `k` at `uv` at mip level `lod` (M21 21.52; Unreal's MipValueMode MipLevel, Godot's
    // `textureLod`): needs no derivatives, so any stage may call it.
    float4 sample_level(uint k, float2 uv, float lod);
    // Texture `k` at `uv` with explicit UV gradients (M21 21.52; MipValueMode Derivative, Godot's
    // `textureGrad`).
    float4 sample_grad(uint k, float2 uv, float2 dx, float2 dy);
    // Texture `k`'s size in texels at mip level `lod` (M21 21.64; HLSL `GetDimensions`, Godot's
    // `textureSize`); 1 × 1 without a texture.
    uint2 texture_size(uint k, uint lod);
    // Texture `k`'s texel `texel` at mip level `lod`, unfiltered (M21 21.64; HLSL `Load`, Godot's
    // `texelFetch`).
    float4 load(uint k, int2 texel, uint lod);
    // Whether the drawn face is the front one (M21 21.64; `SV_IsFrontFace`, Unreal's
    // TwoSidedSign, Godot's `FRONT_FACING`); true where the pass has no faces.
    bool front_facing();
    // Row `k` of the drawn instance's block (M21 21.10): 0 its custom data, then its
    // per-instance parameters (`ShaderProgram::instance_block`); zero without one.
    float4 instance(uint k);
    // The lit opaque scene's colour at screen UV `uv`, linear and exposed (M21 21.15; black
    // where the pass has no copy).
    float3 scene_color(float2 uv);
    // The opaque scene's device depth at `uv` (reverse-Z: 0 is the far plane, and where the
    // pass has no depth).
    float scene_depth(float2 uv);
}

// The surface point (see `ShaderIn`).
public struct ShaderIn
{
    public float2 uv0;
    public float2 uv1;
    public float3 world;
    public float3 object;
    public float3 normal;
    public float3 object_normal;
    // The world-space vertex tangent frame the surface's normal input is read in: tangent xyz,
    // bitangent sign w (M21 21.66; zero where the pass has none).
    public float4 tangent;
    public float3 view;
    public float3 camera;
    public float time;
    public float random;
    // The mesh's vertex colour, linear RGBA (white without one).
    public float4 color;
    // The mesh's custom vertex data (Godot's `CUSTOM0`–`3`; zero without any; M21 21.50, 21.56).
    public float4 custom0;
    public float4 custom1;
    public float4 custom2;
    public float4 custom3;
    // Matrices store a column per row (`mul(v, m)` is m · v): object to world and its normal
    // matrix, world to view and back, view to clip and back; the viewport in pixels.
    public float4x4 model;
    public float3x3 model_normal;
    public float4x4 view_matrix;
    public float4x4 inv_view_matrix;
    public float4x4 projection;
    public float4x4 inv_projection;
    public float2 viewport;
    // The pixel's position from the viewport's top left, centres at .5 (M21 21.15).
    public float2 pixel;
    // The sky's or fog volume's own inputs (M21 21.17; `SkyIn`, `FogIn`): sky: eye direction, sun
    // direction, sun colour × lux; fog: UVW, size, signed distance (x).
    public float4 domain[3];
}

// One light at the surface point, for a light function (M21 21.16; `ShaderLight`): Godot's
// `light()` inputs.
public struct ShaderLight
{
    public float3 direction;
    public float3 color;
    public float attenuation;
    public float directional;
    public float3 normal;
    public float3 albedo;
    public float roughness;
    public float metallic;
    public float specular;
}

public struct ShaderCx<D : IShaderData>
{
    public ShaderIn i;
    public D d;
}

// ---- texture arrays (M21 21.40) ----

// Layer `layer` (rounded, clamped) of the texture array packed in texture `k` at `uv`, as
// `concordia_script_protocol::asset::array::TextureArray` packs it: layers stacked top to bottom,
// each between gutters holding its wrapped edge rows (M21 21.44: 2^(mips - 1) rows each, so the
// mip chain keeps layers apart). `layout` = (layers, rows per layer, gutter rows (0: one), mips).
public float4 sample_layer<D : IShaderData>(D d, uint k, float4 layout, float2 uv, float layer)
{
    return d.sample(k, layer_uv(layout, uv, layer));
}

// `sample_layer` at mip level `lod` (M21 21.52; the gutters keep layers apart to level mips - 1).
public float4 sample_layer_level<D : IShaderData>(D d, uint k, float4 layout, float2 uv, float layer, float lod)
{
    return d.sample_level(k, layer_uv(layout, uv, layer), lod);
}

// `sample_layer` with explicit UV gradients `dx`, `dy` (M21 21.52), scaled into the packed texture.
public float4 sample_layer_grad<D : IShaderData>(D d, uint k, float4 layout, float2 uv, float layer, float2 dx, float2 dy)
{
    float2 s = float2(1.0, layer_v_scale(layout));
    return d.sample_grad(k, layer_uv(layout, uv, layer), dx * s, dy * s);
}

// Volume `k` packed as square slices (M21 21.59; Unreal's pseudo volume texture, layout as a
// texture array's: slices, rows, gutter, mips) at `uvw`: the two slices around w, blended, so
// depth filters linearly and wraps like the slices' own repeat.
public float4 sample_volume<D : IShaderData>(D d, uint k, float4 layout, float3 uvw)
{
    float2 at = volume_slices(layout, uvw.z);
    float l0 = floor(at.x);
    float l1 = fmod(l0 + 1.0, max(floor(layout.x), 1.0));
    float t = at.y;
    return lerp(d.sample(k, layer_uv(layout, uvw.xy, l0)), d.sample(k, layer_uv(layout, uvw.xy, l1)), t);
}

// `sample_volume` at mip level `lod`.
public float4 sample_volume_level<D : IShaderData>(D d, uint k, float4 layout, float3 uvw, float lod)
{
    float2 at = volume_slices(layout, uvw.z);
    float l0 = floor(at.x);
    float l1 = fmod(l0 + 1.0, max(floor(layout.x), 1.0));
    return lerp(d.sample_level(k, layer_uv(layout, uvw.xy, l0), lod), d.sample_level(k, layer_uv(layout, uvw.xy, l1), lod), at.y);
}

// The lower slice of depth `w` (slice centres at (i + 0.5) / slices, wrapping) and the blend
// toward the next.
float2 volume_slices(float4 layout, float w)
{
    float slices = max(floor(layout.x), 1.0);
    float z = frac(w) * slices - 0.5;
    float lower = floor(z);
    float t = z - lower;
    return float2(lower < 0.0 ? slices - 1.0 : lower, t);
}

// How much of the packed texture's height one layer's V spans.
float layer_v_scale(float4 layout)
{
    float layers = max(floor(layout.x), 1.0);
    float rows = max(floor(layout.y), 1.0);
    float gutter = max(floor(layout.z), 1.0);
    return rows / (layers * (rows + 2.0 * gutter));
}

// Where `uv` of layer `layer` lies in the packed texture (`sample_layer`).
float2 layer_uv(float4 layout, float2 uv, float layer)
{
    float layers = max(floor(layout.x), 1.0);
    float rows = max(floor(layout.y), 1.0);
    float gutter = max(floor(layout.z), 1.0);
    float stride = rows + 2.0 * gutter;
    float l = clamp(floor(layer + 0.5), 0.0, layers - 1.0);
    float v = (l * stride + gutter + frac(uv.y) * rows) / (layers * stride);
    return float2(uv.x, v);
}

// ---- safe arithmetic ----

public float sg_sdiv(float a, float b) { return b == 0.0 ? 0.0 : a / b; }
// `v` shortened to length `bound` when longer (World Position Offset; `stage::clamp_length`).
public float3 sg_clamp_length(float3 v, float bound)
{
    float l = length(v);
    return l > bound ? v * (bound / l) : v;
}
public vector<float, N> sg_sdiv<let N : int>(vector<float, N> a, vector<float, N> b)
{
    vector<float, N> r;
    for (int k = 0; k < N; k++) r[k] = sg_sdiv(a[k], b[k]);
    return r;
}

public float sg_ssmooth(float lo, float hi, float x)
{
    if (hi == lo) return x >= lo ? 1.0 : 0.0;
    float t = clamp((x - lo) / (hi - lo), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}
public vector<float, N> sg_ssmooth<let N : int>(vector<float, N> lo, vector<float, N> hi, vector<float, N> x)
{
    vector<float, N> r;
    for (int k = 0; k < N; k++) r[k] = sg_ssmooth(lo[k], hi[k], x[k]);
    return r;
}

public float sg_snorm(float v) { return v > 0.0 ? 1.0 : (v < 0.0 ? -1.0 : 0.0); }
public vector<float, N> sg_snorm<let N : int>(vector<float, N> v)
{
    float len = sqrt(dot(v, v));
    return len > 0.0 ? v / len : vector<float, N>(0.0);
}

public float sg_vlength(float v) { return abs(v); }
public float sg_vlength<let N : int>(vector<float, N> v) { return sqrt(dot(v, v)); }

public float sg_vdot(float a, float b) { return a * b; }
public float sg_vdot<let N : int>(vector<float, N> a, vector<float, N> b) { return dot(a, b); }

// ---- scene reads (M21 21.15; `ops/scene.rs`) ----

// The pixel's screen UV, 0..1 from the top left.
// The panorama UV of direction `d` (`domain::equirect_uv`; M21 21.17): u 0.5 toward -Z,
// increasing toward +X; v 0 straight up.
public float2 sg_equirect_uv(float3 d)
{
    float3 n = sg_snorm(d);
    if (all(n == float3(0.0))) { n = float3(0.0, 0.0, -1.0); }
    return float2(0.5 + atan2(n.x, -n.z) / 6.28318530718, acos(clamp(n.y, -1.0, 1.0)) / 3.14159265359);
}
public float2 sg_screen_uv(ShaderIn i) { return sg_sdiv(i.pixel, i.viewport); }
// Metres ahead of the camera of device depth `z`, through the inverse projection.
public float sg_linear_depth(ShaderIn i, float z)
{
    float4 v = mul(float4(0.0, 0.0, z, 1.0), i.inv_projection);
    return -sg_sdiv(v.z, v.w);
}
// Metres ahead of the camera of the surface itself.
public float sg_pixel_depth(ShaderIn i) { return -mul(float4(i.world, 1.0), i.view_matrix).z; }

// ---- widths ----

public float3 sg_pad3(float v) { return float3(v, 0.0, 0.0); }
public float3 sg_pad3(float2 v) { return float3(v, 0.0); }
public float3 sg_pad3(float3 v) { return v; }
public float3 sg_pad3(float4 v) { return v.xyz; }
public float4 sg_pad4(float v) { return float4(v, 0.0, 0.0, 0.0); }
public float4 sg_pad4(float2 v) { return float4(v, 0.0, 0.0); }
public float4 sg_pad4(float3 v) { return float4(v, 0.0); }
public float4 sg_pad4(float4 v) { return v; }

// ---- colour ----

public float sg_overlay(float a, float b) { return a < 0.5 ? 2.0 * a * b : 1.0 - 2.0 * (1.0 - a) * (1.0 - b); }
public vector<float, N> sg_overlay<let N : int>(vector<float, N> a, vector<float, N> b)
{
    vector<float, N> r;
    for (int k = 0; k < N; k++) r[k] = sg_overlay(a[k], b[k]);
    return r;
}

public float sg_soft_light(float a, float b) { return (1.0 - 2.0 * b) * a * a + 2.0 * b * a; }
public vector<float, N> sg_soft_light<let N : int>(vector<float, N> a, vector<float, N> b)
{
    vector<float, N> r;
    for (int k = 0; k < N; k++) r[k] = sg_soft_light(a[k], b[k]);
    return r;
}

public float3 sg_hue_shift(float3 c, float turns)
{
    float k = 1.0 / sqrt(3.0);
    float s = sin(turns * 6.28318530718);
    float co = cos(turns * 6.28318530718);
    float d = k * (c.x + c.y + c.z);
    float3 cross_ = float3(k * (c.z - c.y), k * (c.x - c.z), k * (c.y - c.x));
    return c * co + cross_ * s + k * d * (1.0 - co);
}

// ---- noise (integer hashing: lowbias32) ----

public uint sg_hash(uint x)
{
    x ^= x >> 16;
    x *= 0x7feb352du;
    x ^= x >> 15;
    x *= 0x846ca68bu;
    return x ^ (x >> 16);
}

public uint sg_hash3(int3 i)
{
    uint h = sg_hash(uint(i.z));
    h = sg_hash(uint(i.y) + h);
    return sg_hash(uint(i.x) + h);
}

public float sg_unit_of(uint h) { return float(h >> 8) * (1.0 / 16777216.0); }

float sg_fade(float t) { return t * t * t * (t * (t * 6.0 - 15.0) + 10.0); }

float sg_grad(uint h, float3 d)
{
    h = h & 15u;
    float u = h < 8u ? d.x : d.y;
    float v = h < 4u ? d.y : ((h == 12u || h == 14u) ? d.x : d.z);
    return ((h & 1u) == 0u ? u : -u) + ((h & 2u) == 0u ? v : -v);
}

// Trilinear blend of corner values over the lattice cell of `p`; `gradient` picks the corner kind.
float sg_lattice(float3 p, bool gradient)
{
    float3 fl = floor(p);
    int3 i = int3(fl);
    float3 f = p - fl;
    float c[8];
    for (int k = 0; k < 8; k++)
    {
        int3 o = int3(k & 1, (k >> 1) & 1, (k >> 2) & 1);
        uint h = sg_hash3(i + o);
        c[k] = gradient ? sg_grad(h, f - float3(o)) : sg_unit_of(h);
    }
    float u = sg_fade(f.x), v = sg_fade(f.y), w = sg_fade(f.z);
    float x00 = lerp(c[0], c[1], u);
    float x10 = lerp(c[2], c[3], u);
    float x01 = lerp(c[4], c[5], u);
    float x11 = lerp(c[6], c[7], u);
    return lerp(lerp(x00, x10, v), lerp(x01, x11, v), w);
}

public float sg_value_noise(float3 p) { return sg_lattice(p, false); }
public float sg_gradient_signed(float3 p) { return sg_lattice(p, true); }
public float sg_gradient_noise(float3 p) { return 0.5 + 0.5 * sg_gradient_signed(p); }

public float sg_fbm(float3 p, float octaves, float lacunarity, float gain)
{
    uint n = uint(clamp(floor(octaves), 1.0, 8.0));
    float sum = 0.0, norm = 0.0, amp = 1.0, freq = 1.0;
    for (uint k = 0; k < 8u; k++)
    {
        if (k >= n) break;
        sum += amp * sg_gradient_signed(p * freq);
        norm += amp;
        amp *= gain;
        freq *= lacunarity;
    }
    return norm == 0.0 ? 0.5 : 0.5 + 0.5 * sum / norm;
}

public float2 sg_voronoi(float3 p, float jitter)
{
    int3 i = int3(floor(p));
    float best = 3.402823e38;
    float id = 0.0;
    for (int dz = -1; dz <= 1; dz++)
    for (int dy = -1; dy <= 1; dy++)
    for (int dx = -1; dx <= 1; dx++)
    {
        int3 c = i + int3(dx, dy, dz);
        uint h0 = sg_hash3(c);
        uint h1 = sg_hash(h0);
        uint h2 = sg_hash(h1);
        float3 pt = float3(c) + jitter * float3(sg_unit_of(h0), sg_unit_of(h1), sg_unit_of(h2));
        float dist = length(p - pt);
        if (dist < best)
        {
            best = dist;
            id = sg_unit_of(sg_hash(h2));
        }
    }
    return float2(best, id);
}

public float sg_checker(float3 p)
{
    float s = floor(p.x) + floor(p.y) + floor(p.z);
    return s - 2.0 * floor(s * 0.5);
}

public float sg_grid(float2 g, float width)
{
    float w = width * 0.5;
    float2 f = g - floor(g);
    float2 edge = min(f, 1.0 - f);
    return (edge.x < w || edge.y < w) ? 1.0 : 0.0;
}

// ---- UVs ----

public float2 sg_rotate_uv(float2 uv, float2 center, float angle)
{
    float s = sin(angle), c = cos(angle);
    float2 d = uv - center;
    return float2(c * d.x - s * d.y, s * d.x + c * d.y) + center;
}

public float2 sg_polar(float2 uv, float2 center)
{
    float2 d = uv - center;
    return float2(atan2(d.y, d.x) / 6.28318530718 + 0.5, 2.0 * length(d));
}

// ---- view ----

public float sg_fresnel(float3 normal, float3 view, float exponent, float base)
{
    float c = saturate(dot(sg_snorm(normal), view));
    return base + (1.0 - base) * pow(1.0 - c, max(exponent, 0.0));
}

// ---- textures ----

public float4 sg_sample_tex<D : IShaderData>(ShaderCx<D> cx, uint k, float2 uv) { return cx.d.sample(k, uv); }

public float3 sg_triplanar_weights(float3 n, float sharpness)
{
    float3 w = pow(abs(n), float3(max(sharpness, 1.0)));
    float sum = w.x + w.y + w.z;
    return sum > 0.0 ? w / sum : float3(1.0 / 3.0);
}

public float4 sg_sample_triplanar<D : IShaderData>(ShaderCx<D> cx, uint k, float3 p, float3 n, float scale, float sharpness)
{
    float3 w = sg_triplanar_weights(n, sharpness);
    return cx.d.sample(k, p.yz * scale) * w.x + cx.d.sample(k, p.xz * scale) * w.y + cx.d.sample(k, p.xy * scale) * w.z;
}

public float3 sg_sample_normal<D : IShaderData>(ShaderCx<D> cx, uint k, float2 uv, float strength)
{
    float4 t = cx.d.sample(k, uv);
    return sg_snorm(float3((t.x * 2.0 - 1.0) * strength, (t.y * 2.0 - 1.0) * strength, t.z * 2.0 - 1.0));
}

public float3 sg_normal_from_height<D : IShaderData>(ShaderCx<D> cx, uint k, float2 uv, float strength, float step_)
{
    float h0 = cx.d.sample(k, uv).x;
    float hu = cx.d.sample(k, uv + float2(step_, 0.0)).x;
    float hv = cx.d.sample(k, uv + float2(0.0, step_)).x;
    return sg_snorm(float3((h0 - hu) * strength, (h0 - hv) * strength, 1.0));
}

// ---- Domain inputs (M21 21.17; `domain.rs`) ----

// `ShaderIn::default()`: the origin of a mesh without vertex colours, identity matrices and a 1×1
// viewport whose centre is the pixel.
public ShaderIn sg_default_in()
{
    ShaderIn i;
    i.uv0 = float2(0.0); i.uv1 = float2(0.0);
    i.world = float3(0.0); i.object = float3(0.0);
    i.normal = float3(0.0); i.object_normal = float3(0.0);
    i.tangent = float4(0.0);
    i.view = float3(0.0); i.camera = float3(0.0);
    i.time = 0.0; i.random = 0.0;
    i.color = float4(1.0);
    i.custom0 = float4(0.0);
    i.custom1 = float4(0.0);
    i.custom2 = float4(0.0);
    i.custom3 = float4(0.0);
    float4x4 id = float4x4(1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1);
    i.model = id; i.view_matrix = id; i.inv_view_matrix = id; i.projection = id; i.inv_projection = id;
    i.model_normal = float3x3(1, 0, 0, 0, 1, 0, 0, 0, 1);
    i.viewport = float2(1.0); i.pixel = float2(0.5);
    i.domain[0] = float4(0.0); i.domain[1] = float4(0.0); i.domain[2] = float4(0.0);
    return i;
}

// `SkyIn::shader_in`: the sky toward unit `eye`, the sun toward `sun_dir` with colour × lux
// `sun_color`, seen from `camera` at `time`.
public ShaderIn sg_sky_in(float3 eye, float3 sun_dir, float3 sun_color, float3 camera, float time)
{
    ShaderIn i = sg_default_in();
    i.camera = camera;
    i.time = time;
    i.domain[0] = float4(eye, 0.0);
    i.domain[1] = float4(sun_dir, 0.0);
    i.domain[2] = float4(sun_color, 0.0);
    return i;
}

// `UiIn::shader_in` (M21 21.57): point `uv` of a `size`-pixel box tinted `tint`, at screen
// `pixel` of a `viewport`-pixel screen, at `time`.
public ShaderIn sg_ui_in(float2 uv, float2 size, float4 tint, float2 pixel, float2 viewport, float time)
{
    ShaderIn i = sg_default_in();
    i.uv0 = uv;
    i.color = tint;
    i.pixel = pixel;
    i.viewport = viewport;
    i.time = time;
    i.domain[0] = float4(size, 0.0, 0.0);
    return i;
}

// `FogIn::shader_in`: point `world` (`object` in the volume's metres, `uvw` in its box, `sdf` from
// its surface) of a volume of `size` placed by `model`, seen from `camera` at `time`.
public ShaderIn sg_fog_in(float3 world, float3 object, float4x4 model, float3 uvw, float3 size, float sdf, float3 camera, float time)
{
    ShaderIn i = sg_default_in();
    i.world = world;
    i.object = object;
    i.model = model;
    i.camera = camera;
    i.view = sg_snorm(camera - world);
    i.time = time;
    i.domain[0] = float4(uvw, 0.0);
    i.domain[1] = float4(size, 0.0);
    i.domain[2] = float4(sdf, 0.0, 0.0, 0.0);
    return i;
}
