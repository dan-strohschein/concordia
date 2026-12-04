// The GPU path tracer (M4 4.1b3): the CPU backend's algorithm (`src/cpu.rs`), step for step, over
// the scene packed by `src/gpu.rs`. One thread per pixel adds samples [first, first + count) to
// its running sum; the CPU divides and exposes after the last batch.
import bindless;
import wrap;
import bvh;
import material;
import fog_medium;
#ifdef PT_RAY_QUERY
import raytracing;
#endif

static const uint OP_SLAB = 0;
static const uint OP_VERTICAL = 1;
static const uint OP_HORIZONTAL = 2;
static const uint OP_COVERAGE = 3;
static const uint FLAG_BLEND = 4;
static const uint CLOSURE_ROWS = 10;
// Rows per instance in `shading`: the normal matrix (3), [mesh, material], object → world (3).
static const uint SHADING_ROWS = 7;
static const uint MAX_STACK = 8;
static const uint MAX_PASSES = 64;
static const float TABLE = 32.0;
static const float INF = 1.0 / 0.0;
static const uint NO_TEXTURE = 0xffffffff;
// What `run_program` evaluates: lit by one light, or the unlit surface (`MaterialProgram::unlit`).
static const uint RUN_LIGHT = 0;
static const uint RUN_UNLIT = 1;

struct Push { uint header; uint first; uint count; uint out; };

// Everything the kernel reads, resolved from the header once per thread. Buffers are held by
// bindless index (a struct passed by value must not hold pointers on Vulkan, ADR-0088) and read
// through properties.
struct Ctx {
    Bvh bvh;
    uint tris_index; uint normals_index; uint meshes_index; uint shading_index; uint mtab_index;
    uint mrows_index; uint lights_index; uint emitters_index; uint ecdf_index; uint tables_index;
    uint env_index; uint erows_index; uint ecols_index; uint uvs_index; uint ttab_index;
    uint texels_index;
    uint has_env; uint sky_visible; uint light_count;
    uint emitter_count; uint env_w; uint env_h; uint width; uint height; uint seed; uint max_bounces;
    uint proj_kind; float proj_param; float exposure; float emitter_area; float3 clear;
    float4 cam0; float4 cam1; float4 cam2; uint texture_count;
    // The top level's bindless index for hardware traversal (M9 9.0c; unused in software).
    uint tlas;
    // The brightest one sample of light over two or more surfaces may be (0: no cap; M9 9.0c).
    float firefly_cap;
    // 1: indirect light only (`LightPaths::Indirect`, M9 9.6c): the first surface's lights and
    // emission and the camera's misses are left out.
    uint indirect;
    property float4* tris { get { return (float4*)g_buffers.ptr[tris_index]; } }
    property float4* normals { get { return (float4*)g_buffers.ptr[normals_index]; } }
    property uint4* meshes { get { return (uint4*)g_buffers.ptr[meshes_index]; } }
    property float4* shading { get { return (float4*)g_buffers.ptr[shading_index]; } }
    property uint4* mtab { get { return (uint4*)g_buffers.ptr[mtab_index]; } }
    property uint4* mrows { get { return (uint4*)g_buffers.ptr[mrows_index]; } }
    property float4* lights { get { return (float4*)g_buffers.ptr[lights_index]; } }
    property float4* emitters { get { return (float4*)g_buffers.ptr[emitters_index]; } }
    property float* ecdf { get { return (float*)g_buffers.ptr[ecdf_index]; } }
    property float4* tables { get { return (float4*)g_buffers.ptr[tables_index]; } }
    property float4* env { get { return (float4*)g_buffers.ptr[env_index]; } }
    property float* erows { get { return (float*)g_buffers.ptr[erows_index]; } }
    property float* ecols { get { return (float*)g_buffers.ptr[ecols_index]; } }
    property float4* uvs { get { return (float4*)g_buffers.ptr[uvs_index]; } }
    property uint4* ttab { get { return (uint4*)g_buffers.ptr[ttab_index]; } }
    property float4* texels { get { return (float4*)g_buffers.ptr[texels_index]; } }
    // Fog between the camera and what it sees (M9 9.8a2; has_fog 0: none).
    FogMedium fog; float3 fog_albedo; uint has_fog;
};

// `term`, scaled down to the cap's luminance when it reached the camera over `surfaces` >= 2.
float3 capped(Ctx c, float3 term, uint surfaces) {
    if (c.firefly_cap <= 0.0 || surfaces < 2) { return term; }
    float l = dot(term, float3(0.2126, 0.7152, 0.0722));
    return l > c.firefly_cap ? term * (c.firefly_cap / l) : term;
}

Ctx context(uint header) {
    uint4* h = (uint4*)g_buffers.ptr[header];
    Ctx c;
    c.tris_index = h[0].z;
    c.normals_index = h[0].w;
    c.meshes_index = h[1].x;
    c.bvh = bvh_from_rows(uint4(h[0].x, h[0].y, h[0].z, h[1].x), uint4(h[1].y, h[4].x, h[4].y, 0));
    c.shading_index = h[13].x;
    c.tlas = h[13].y;
    c.indirect = h[13].z;
    c.mtab_index = h[1].z;
    c.mrows_index = h[1].w;
    c.lights_index = h[2].x;
    c.emitters_index = h[2].y;
    c.ecdf_index = h[2].z;
    c.tables_index = h[2].w;
    c.env_index = h[3].x;
    c.erows_index = h[3].y;
    c.ecols_index = h[3].z;
    c.has_env = h[3].w & 1;
    c.sky_visible = (h[3].w >> 1) & 1;
    c.light_count = h[4].z;
    c.emitter_count = h[4].w;
    c.env_w = h[5].x;
    c.env_h = h[5].y;
    c.width = h[5].z;
    c.height = h[5].w;
    c.seed = h[6].y;
    c.max_bounces = h[6].z;
    c.firefly_cap = asfloat(h[6].w);
    c.cam0 = asfloat(h[7]);
    c.cam1 = asfloat(h[8]);
    c.cam2 = asfloat(h[9]);
    c.proj_kind = h[10].x;
    c.proj_param = asfloat(h[10].y);
    c.exposure = asfloat(h[10].z);
    c.emitter_area = asfloat(h[10].w);
    c.clear = asfloat(h[11].xyz);
    c.uvs_index = h[12].x;
    c.ttab_index = h[12].y;
    c.texels_index = h[12].z;
    c.texture_count = h[12].w;
    float4 medium = asfloat(h[14]);
    c.fog.density = medium.x;
    c.fog.falloff = medium.y;
    c.fog.base = medium.z;
    c.fog.g = medium.w;
    c.fog_albedo = asfloat(h[15].xyz);
    c.has_fog = h[15].w;
    return c;
}

// ---- Random numbers: the CPU's PCG hash of (seed, pixel, sample, dimension).
uint pcg(uint v) {
    uint state = v * 747796405u + 2891336453u;
    uint word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

struct Rng { uint seed; uint pixel; uint sample; uint dim; };

float next(inout Rng r) {
    uint h = pcg(r.seed ^ pcg(r.pixel ^ pcg(r.sample ^ pcg(r.dim))));
    r.dim++;
    return float(h >> 8) * (1.0 / 16777216.0);
}

// ---- Albedo tables, bilinear at texel centres like `dfg::bilinear` (x: N·V, y: roughness).
float4 table(uint rows_index, float nov, float roughness) {
    float4* rows = (float4*)g_buffers.ptr[rows_index];
    float x = clamp(saturate(nov) * TABLE - 0.5, 0.0, TABLE - 1.0);
    float y = clamp(saturate(roughness) * TABLE - 0.5, 0.0, TABLE - 1.0);
    uint x0 = uint(floor(x)), y0 = uint(floor(y));
    uint x1 = min(x0 + 1, 31u), y1 = min(y0 + 1, 31u);
    float fx = x - float(x0), fy = y - float(y0);
    float4 r0 = lerp(rows[y0 * 32 + x0], rows[y0 * 32 + x1], fx);
    float4 r1 = lerp(rows[y1 * 32 + x0], rows[y1 * 32 + x1], fx);
    return lerp(r0, r1, fy);
}

// The tables by bindless index (a pointer field passed to a generic spills on Vulkan).
struct Tables : IAlbedoTables {
    uint rows;
    float2 direct_albedo(float nov, float roughness) { return table(rows, nov, roughness).xy; }
    float sheen_albedo(float nov, float roughness) { return table(rows, nov, roughness).z; }
};

// ---- Rays and the two-level hierarchy (`bvh.rs`, `accel.rs`).
typealias Ray = BvhRay;
typealias Hit = BvhHit;

float max3v(float3 v) { return max(v.x, max(v.y, v.z)); }
float min3v(float3 v) { return min(v.x, min(v.y, v.z)); }

// ---- Textures (`texture.rs`): bilinear between the nearest texel centres, repeating, rows from
// the top; `fallback` without a texture.
float4 texel_at(Ctx c, uint4 t, int x, int y) {
    int w = int(t.y), h = int(t.z);
    uint col = uint(wrap(x, w)), row = uint(wrap(y, h));
    return c.texels[t.x + row * t.y + col];
}

float4 sample_tex(Ctx c, uint tex, float2 uv, float4 fallback) {
    if (tex == NO_TEXTURE || tex >= c.texture_count) return fallback;
    uint4 t = c.ttab[tex];
    float x = uv.x * float(t.y) - 0.5, y = uv.y * float(t.z) - 0.5;
    if (!isfinite(x) || !isfinite(y)) { x = 0.0; y = 0.0; }
    float fx0 = floor(x), fy0 = floor(y);
    int x0 = int(fx0), y0 = int(fy0);
    float fx = x - fx0, fy = y - fy0;
    float4 top = lerp(texel_at(c, t, x0, y0), texel_at(c, t, x0 + 1, y0), fx);
    float4 bottom = lerp(texel_at(c, t, x0, y0 + 1), texel_at(c, t, x0 + 1, y0 + 1), fx);
    return lerp(top, bottom, fy);
}

// The tracer's textures for `read_slot`.
struct TracerTexels : ITexels {
    Ctx c;
    float4 texel(uint tex, float2 uv) { return sample_tex(c, tex, uv, float4(1.0)); }
};

// Slot texture `tex` at `p` through UV entry `entry` and projection `pr` (`Scene::slot_texel`).
float4 read_tex(Ctx c, uint4* rows, uint tex, uint entry, Projection pr, UvPoint p) {
    if (tex == NO_TEXTURE || tex >= c.texture_count) return float4(1.0);
    TracerTexels t;
    t.c = c;
    return read_slot(t, tex, slot_uv(rows, entry), pr, p);
}

// Where instance `inst`'s triangle `prim` is at barycentrics (u, w) (`Scene::uv_point`): both UV
// sets (uv0 in xy, uv1 in zw), and position and normal in object and world space.
UvPoint uv_point(Ctx c, uint inst, uint prim, float u, float w) {
    uint mesh = asuint(c.shading[inst * SHADING_ROWS + 3].x);
    uint base = (c.meshes[mesh].y + prim) * 3;
    float b0 = 1.0 - u - w;
    float4 uv = c.uvs[base] * b0 + c.uvs[base + 1] * u + c.uvs[base + 2] * w;
    UvPoint p;
    p.uv0 = uv.xy;
    p.uv1 = uv.zw;
    p.object = c.tris[base].xyz * b0 + c.tris[base + 1].xyz * u + c.tris[base + 2].xyz * w;
    p.object_normal = c.normals[base].xyz * b0 + c.normals[base + 1].xyz * u + c.normals[base + 2].xyz * w;
    float4 h = float4(p.object, 1.0);
    uint row = inst * SHADING_ROWS;
    p.world = float3(dot(c.shading[row + 4], h), dot(c.shading[row + 5], h), dot(c.shading[row + 6], h));
    float3 m0 = c.shading[row].xyz, m1 = c.shading[row + 1].xyz, m2 = c.shading[row + 2].xyz;
    p.world_normal = float3(dot(m0, p.object_normal), dot(m1, p.object_normal), dot(m2, p.object_normal));
    return p;
}

// ---- Materials: table rows [rows, lobes, alpha mode, unlit], [cutoff, alpha, textured], emission,
// unlit color, lobe alphas ×8 (the untextured values); then `MaterialProgram` over the shared rows.
bool textured(Ctx c, uint mat) { return c.mtab[mat * 6 + 1].z != 0; }

// A slab's closure factors with the point's texels applied (`MaterialProgram::textured`).
Closure load_slab(Ctx c, uint4* rows, uint4* r, UvPoint uv) {
    Closure cl = closure_factors(r, r[3].w);
    Projection pr = projection_of(r);
    apply_texels(cl, read_tex(c, rows, r[7].x, r[8].x, pr, uv), read_tex(c, rows, r[6].w, r[9].x, pr, uv),
                 read_tex(c, rows, r[7].y, r[8].y, pr, uv));
    return cl;
}

// The program's result at a point: lit by direction `l` (RUN_LIGHT, `eval`) or unlit (`unlit`).
Entry run_program(Ctx c, uint mat, UvPoint uv, uint mode, float3 n, float3 v, float3 l) {
    uint4* rows = c.mrows + c.mtab[mat * 6].x;
    uint ops = rows[0].y;
    bool blend = (rows[0].z & FLAG_BLEND) != 0;
    Tables tables;
    tables.rows = c.tables_index;
    Entry stack[MAX_STACK];
    uint top = 0;
    for (uint i = 0; i < ops; i++) {
        uint4 op = rows[1 + i];
        if (op.x == OP_SLAB) {
            Closure cl = load_slab(c, rows, rows + 1 + ops + op.y * CLOSURE_ROWS, uv);
            Entry e;
            e.emissive = cl.emissive;
            e.alpha = cl.alpha;
            if (mode == RUN_LIGHT) {
                finish_closure(cl, tables, n, v, true);
                e.color = eval_slab(cl, v, l) * cl.occlusion;
                e.tv = transmittance(tables, cl, dot(n, v));
                e.tl = transmittance(tables, cl, dot(n, l));
            } else {
                finish_closure(cl, tables, float3(0, 0, 1), float3(0, 0, 1), true);
                e.color = albedo_of(cl);
                e.tv = transmittance(tables, cl, 1.0);
                e.tl = e.tv;
            }
            if (blend) { float a = e.alpha; e = cover(e, a); e.alpha = a; }
            if (top < MAX_STACK) stack[top++] = e;
        } else if (op.x == OP_COVERAGE) {
            if (top > 0) stack[top - 1] = cover(stack[top - 1], asfloat(op.z));
        } else if (top >= 2) {
            Entry b = stack[top - 1];
            Entry a = stack[top - 2];
            top--;
            float mix = asfloat(op.z) * read_tex(c, rows, op.y, op.w, no_projection(), uv).r;
            stack[top - 1] = op.x == OP_VERTICAL ? layer(a, b) : mix_entries(a, b, mix);
        }
    }
    return top > 0 ? stack[0] : nothing();
}

float3 eval_program(Ctx c, uint mat, UvPoint uv, float3 n, float3 v, float3 l) {
    return run_program(c, mat, uv, RUN_LIGHT, n, v, l).color;
}

// The unlit surface: albedo, emission and alpha (precomputed without textures).
Entry shown(Ctx c, uint mat, UvPoint uv) {
    if (textured(c, mat)) return run_program(c, mat, uv, RUN_UNLIT, float3(0.0), float3(0.0), float3(0.0));
    Entry e = nothing();
    e.color = asfloat(c.mtab[mat * 6 + 3].xyz);
    e.emissive = asfloat(c.mtab[mat * 6 + 2].xyz);
    e.alpha = asfloat(c.mtab[mat * 6 + 1].y);
    return e;
}

// Slab k's GGX alpha at the point (`scene.rs` `lobes`).
float lobe_alpha(Ctx c, uint mat, UvPoint uv, uint k) {
    if (!textured(c, mat)) return asfloat(c.mtab[mat * 6 + 4 + k / 4][k % 4]);
    uint4* rows = c.mrows + c.mtab[mat * 6].x;
    Closure cl = load_slab(c, rows, rows + 1 + rows[0].y + k * CLOSURE_ROWS, uv);
    float r = clamp(cl.roughness, 0.045, 1.0);
    return r * r;
}

// ---- Sampling (`cpu.rs`).
float d_ggx_pdf(float noh, float a) { float a2 = a * a; float f = noh * noh * (a2 - 1.0) + 1.0; return a2 / (PI * f * f); }

float bsdf_pdf(Ctx c, uint mat, UvPoint uv, float3 n, float3 v, float3 l) {
    float cosv = max(dot(n, l), 0.0) / PI;
    uint lobes = c.mtab[mat * 6].y;
    if (lobes == 0) return cosv;
    float3 h = v + l;
    h = dot(h, h) > 0.0 ? normalize(h) : float3(0.0);
    float noh = max(dot(n, h), 0.0), voh = max(abs(dot(v, h)), 1e-6);
    float ggx = 0.0;
    for (uint k = 0; k < lobes; k++) {
        ggx += d_ggx_pdf(noh, lobe_alpha(c, mat, uv, k)) * noh / (4.0 * voh);
    }
    return 0.5 * cosv + 0.5 * ggx / float(lobes);
}

float3 onb(float3 n, float3 v) {
    float3 up = abs(n.z) < 0.999 ? float3(0, 0, 1) : float3(1, 0, 0);
    float3 tx = normalize(cross(up, n));
    float3 ty = cross(n, tx);
    return tx * v.x + ty * v.y + n * v.z;
}

float3 cosine_dir(float3 n, float u, float w) {
    float r = sqrt(u), phi = 2.0 * PI * w;
    return normalize(onb(n, float3(r * cos(phi), r * sin(phi), sqrt(max(1.0 - u, 0.0)))));
}

float3 ggx_half(float3 n, float u, float w, float alpha) {
    float phi = TAU * u;
    float cos_t = sqrt(max((1.0 - w) / (1.0 + (alpha * alpha - 1.0) * w), 0.0));
    float sin_t = sqrt(max(1.0 - cos_t * cos_t, 0.0));
    return normalize(onb(n, float3(sin_t * cos(phi), sin_t * sin(phi), cos_t)));
}

bool sample_bsdf(Ctx c, uint mat, UvPoint uv, float3 n, float3 v, inout Rng rng, out float3 l, out float pdf) {
    float choice = next(rng), u = next(rng), w = next(rng);
    uint lobes = c.mtab[mat * 6].y;
    if (lobes == 0 || choice < 0.5) {
        l = cosine_dir(n, u, w);
    } else {
        uint k = min(uint((choice - 0.5) * 2.0 * float(lobes)), lobes - 1);
        float3 h = ggx_half(n, u, w, lobe_alpha(c, mat, uv, k));
        l = 2.0 * dot(v, h) * h - v;
        l = dot(l, l) > 0.0 ? normalize(l) : float3(0.0);
    }
    pdf = 0.0;
    if (dot(l, l) == 0.0) return false;
    pdf = bsdf_pdf(c, mat, uv, n, v, l);
    return true;
}

float power(float a, float b) { float a2 = a * a, b2 = b * b; return a2 + b2 > 0.0 ? a2 / (a2 + b2) : 0.0; }

float offset_of(float3 p) { return 1e-4 * (1.0 + max3v(abs(p))); }

// ---- The sky (`env.rs`): equirect u = 0.5 at -Z toward +X, v = 0 up; piecewise constant.
float2 dir_to_uv(float3 d) {
    d = dot(d, d) > 0.0 ? normalize(d) : float3(0, 0, -1);
    return float2(0.5 + atan2(d.x, -d.z) / TAU, acos(clamp(d.y, -1.0, 1.0)) / PI);
}

float3 uv_to_dir(float2 uv) {
    float phi = (uv.x - 0.5) * TAU, theta = uv.y * PI;
    return float3(sin(theta) * sin(phi), cos(theta), -sin(theta) * cos(phi));
}

uint2 env_texel(Ctx c, float2 uv) {
    float u = uv.x - floor(uv.x);
    uint x = min(uint(u * float(c.env_w)), c.env_w - 1);
    uint y = min(uint(clamp(uv.y, 0.0, 1.0) * float(c.env_h)), c.env_h - 1);
    return uint2(x, y);
}

float band_cos(Ctx c, uint y) { return cos(float(y) / float(c.env_h) * PI); }

float env_texel_pdf(Ctx c, uint x, uint y) {
    uint w = c.env_w + 1;
    float p_row = c.erows[y + 1] - c.erows[y];
    float p_col = c.ecols[y * w + x + 1] - c.ecols[y * w + x];
    float solid = (band_cos(c, y) - band_cos(c, y + 1)) * 2.0 * PI / float(c.env_w);
    return solid <= 0.0 ? 0.0 : p_row * p_col / solid;
}

float3 env_radiance(Ctx c, float3 d) { uint2 t = env_texel(c, dir_to_uv(d)); return c.env[t.y * c.env_w + t.x].xyz; }
float env_pdf(Ctx c, float3 d) { uint2 t = env_texel(c, dir_to_uv(d)); return env_texel_pdf(c, t.x, t.y); }

// The bin of `u` in cumulative weights `cdf[0..n]`, skipping empty bins (`env.rs` `pick`).
uint pick(float* cdf, uint n, float u) {
    uint lo = 0, hi = n + 1;
    while (lo < hi) { uint mid = (lo + hi) / 2; if (cdf[mid] <= u) lo = mid + 1; else hi = mid; }
    uint i = min(lo > 0 ? lo - 1 : 0, n - 1);
    for (uint k = i; k < n; k++) { if (cdf[k + 1] > cdf[k]) return k; }
    return i;
}

float frac_in(float* cdf, uint i, float u) {
    float span = cdf[i + 1] - cdf[i];
    return span > 0.0 ? clamp((u - cdf[i]) / span, 0.0, 0.999999) : 0.5;
}

void env_sample(Ctx c, float u, float v, out float3 dir, out float3 radiance, out float pdf) {
    uint y = pick(c.erows, c.env_h, v);
    float* row = c.ecols + y * (c.env_w + 1);
    uint x = pick(row, c.env_w, u);
    float fu = frac_in(row, x, u), fv = frac_in(c.erows, y, v);
    float c0 = band_cos(c, y), c1 = band_cos(c, y + 1);
    float theta = acos(clamp(c0 - fv * (c0 - c1), -1.0, 1.0));
    dir = uv_to_dir(float2((float(x) + fu) / float(c.env_w), theta / PI));
    radiance = c.env[y * c.env_w + x].xyz;
    pdf = env_texel_pdf(c, x, y);
}

// ---- The camera ray through a jittered point of pixel (x, y).
Ray camera_ray(Ctx c, uint x, uint y, inout Rng rng) {
    float jx = next(rng), jy = next(rng);
    float nx = (float(x) + jx) / float(c.width) * 2.0 - 1.0;
    float ny = 1.0 - (float(y) + jy) / float(c.height) * 2.0;
    float aspect = float(c.width) / float(c.height);
    float3 o = float3(0.0), d;
    if (c.proj_kind == 0) {
        d = float3(nx * c.proj_param * aspect, ny * c.proj_param, -1.0);
    } else {
        o = float3(nx * c.proj_param * aspect, ny * c.proj_param, 0.0);
        d = float3(0, 0, -1);
    }
    Ray r;
    r.o = float3(dot(c.cam0, float4(o, 1.0)), dot(c.cam1, float4(o, 1.0)), dot(c.cam2, float4(o, 1.0)));
    r.d = normalize(float3(dot(c.cam0.xyz, d), dot(c.cam1.xyz, d), dot(c.cam2.xyz, d)));
    r.tmin = 0.0;
    r.tmax = INF;
    return r;
}

// ---- The surface a hit lands on, facing the incoming ray.
struct Surface { float3 p; float3 n; float3 ng; uint mat; float t; UvPoint uv; };

Surface surface(Ctx c, Ray r, Hit h) {
    uint mesh = asuint(c.shading[h.inst * SHADING_ROWS + 3].x);
    uint base = (c.meshes[mesh].y + h.prim) * 3;
    float b0 = 1.0 - h.u - h.w;
    float3 n_obj = c.normals[base].xyz * b0 + c.normals[base + 1].xyz * h.u + c.normals[base + 2].xyz * h.w;
    float3 g_obj = cross(c.tris[base + 1].xyz - c.tris[base].xyz, c.tris[base + 2].xyz - c.tris[base].xyz);
    float3 m0 = c.shading[h.inst * SHADING_ROWS].xyz, m1 = c.shading[h.inst * SHADING_ROWS + 1].xyz, m2 = c.shading[h.inst * SHADING_ROWS + 2].xyz;
    float3 ng = float3(dot(m0, g_obj), dot(m1, g_obj), dot(m2, g_obj));
    ng = dot(ng, ng) > 0.0 ? normalize(ng) : float3(0, 1, 0);
    float3 n = float3(dot(m0, n_obj), dot(m1, n_obj), dot(m2, n_obj));
    n = dot(n, n) > 0.0 ? normalize(n) : ng;
    if (dot(ng, r.d) > 0.0) ng = -ng;
    if (dot(n, ng) < 0.0) n = -n;
    Surface s;
    s.p = r.o + r.d * h.t;
    s.n = n;
    s.ng = ng;
    s.mat = asuint(c.shading[h.inst * SHADING_ROWS + 3].y);
    s.t = h.t;
    s.uv = uv_point(c, h.inst, h.prim, h.u, h.w);
    return s;
}

// The nearest hit along `r` (`any`: any hit, for shadow rays): the device's ray queries over the
// scene's acceleration structures when built with PT_RAY_QUERY (M9 9.0c), else the software BVH.
// Both report the instance, the triangle (the software BVH's order) and its barycentrics.
Hit intersect(Ctx c, Ray r, bool any) {
#ifdef PT_RAY_QUERY
    RayDesc d;
    d.Origin = r.o;
    d.Direction = r.d;
    d.TMin = r.tmin;
    d.TMax = r.tmax;
    RayQuery<RAY_FLAG_FORCE_OPAQUE> q;
    q.TraceRayInline(g_accels.accel[c.tlas], any ? RAY_FLAG_ACCEPT_FIRST_HIT_AND_END_SEARCH : RAY_FLAG_NONE, 0xff, d);
    while (q.Proceed()) {}
    Hit h;
    h.found = q.CommittedStatus() == COMMITTED_TRIANGLE_HIT;
    float2 bary = h.found ? q.CommittedTriangleBarycentrics() : float2(0.0);
    h.t = h.found ? q.CommittedRayT() : 0.0;
    h.u = bary.x;
    h.w = bary.y;
    h.prim = h.found ? q.CommittedPrimitiveIndex() : 0;
    h.inst = h.found ? q.CommittedInstanceID() : 0;
    return h;
#else
    return bvh_intersect(c.bvh, r, any);
#endif
}

// What a shadow ray carries past a surface it meets, per channel (`cpu.rs` `shadow_through`): none
// past an opaque one or a cut-out at or above its cutoff, all past one below it, its hue ×
// (1 - alpha) past a blended one (`blended_transmittance`, M10 10.3).
float3 shadow_through(Ctx c, Hit h) {
    uint mat = asuint(c.shading[h.inst * SHADING_ROWS + 3].y);
    uint mode = c.mtab[mat * 6].z;
    if (mode == 0) return float3(0.0);
    Entry e = shown(c, mat, uv_point(c, h.inst, h.prim, h.u, h.w));
    if (mode == 1) return float3(e.alpha < asfloat(c.mtab[mat * 6 + 1].x) ? 1.0 : 0.0);
    return blended_transmittance(e.color, e.alpha);
}

// The fraction of light reaching the surface from the point `dist` along `l` (or from anywhere
// when `dist` is infinite); aimed at that point from the offset origin (`cpu.rs` `transmittance`).
float3 transmittance(Ctx c, Surface s, float3 l, float dist) {
    return transmittance_from(c, s.p + s.ng * offset_of(s.p), s.p, l, dist);
}

// The fraction of light reaching `origin` from the point `dist` along `l` from `p`: 1 when nothing
// lies between, else the product of what each surface between lets through (`transmittance_from`).
float3 transmittance_from(Ctx c, float3 origin, float3 p, float3 l, float dist) {
    Ray r;
    r.o = origin;
    r.tmin = 0.0;
    if (isinf(dist)) { r.d = l; r.tmax = INF; }
    else { r.d = p + l * dist - r.o; r.tmax = 1.0 - 1e-4; }
    if (!intersect(c, r, true).found) return float3(1.0);
    float len = length(r.d);
    float3 through = float3(1.0);
    for (uint i = 0; i < MAX_PASSES; i++) {
        Hit h = intersect(c, r, false);
        if (!h.found) return through;
        through *= shadow_through(c, h);
        if (max3(through) <= 0.0) return float3(0.0);
        r.tmin = h.t + offset_of(r.o + r.d * h.t) / len;
    }
    return float3(0.0);
}

// Two unit vectors perpendicular to `n` and to each other (`orthonormal`).
void orthonormal_basis(float3 n, out float3 t, out float3 b) {
    float3 a = abs(n.x) > 0.9 ? float3(0.0, 1.0, 0.0) : float3(1.0, 0.0, 0.0);
    t = normalize(cross(n, a));
    b = cross(n, t);
}

float window(float d2, float range) { float q = d2 / (range * range); float w = saturate(1.0 - q * q); return w * w / max(d2, 1e-4); }

// Light i at `x` (`cpu.rs` `arriving`): direction, distance and the irradiance it delivers; false
// where it delivers none.
bool arriving(Ctx c, uint i, float3 x, out float3 l, out float dist, out float3 irradiance) {
    float4 p = c.lights[i * 4], a = c.lights[i * 4 + 1], e = c.lights[i * 4 + 2], cone = c.lights[i * 4 + 3];
    uint kind = asuint(a.w);
    l = float3(0.0); dist = 0.0; irradiance = float3(0.0);
    if (kind == 2) {
        l = -a.xyz; dist = INF; irradiance = e.xyz;
        return true;
    }
    float3 to = p.xyz - x;
    float d2 = dot(to, to);
    dist = sqrt(d2);
    if (dist <= 0.0) return false;
    l = to / dist;
    irradiance = e.xyz * window(d2, p.w);
    if (kind == 1) {
        float t = saturate(dot(-l, a.xyz) * cone.x + cone.y);
        if (t <= 0.0) return false;
        irradiance *= t * t;
    }
    return true;
}

// The shadow ray toward light i (`toward_size`): aimed at a point on a sized light (M4 4.7d),
// drawing random numbers only for one; `l` and `dist` become the ray's direction and length.
void toward_size(Ctx c, uint i, inout float3 l, inout float dist, inout Rng rng) {
    uint kind = asuint(c.lights[i * 4 + 1].w);
    float size = c.lights[i * 4 + 2].w;
    float cos_max = 1.0;
    float radius = 0.0;
    if (kind == 2 && size > 0.0) { cos_max = cos(size); }
    else if (kind != 2 && size > 0.0 && dist > size) { float r = size / dist; cos_max = sqrt(1.0 - r * r); radius = size; }
    if (cos_max >= 1.0) return;
    float u = next(rng), w = next(rng);
    float cos_t = 1.0 - u * (1.0 - cos_max);
    float sin_t = sqrt(max(1.0 - cos_t * cos_t, 0.0));
    float phi = 6.28318530718 * w;
    float3 t, b;
    orthonormal_basis(l, t, b);
    float3 centre = l;
    l = normalize(t * (cos(phi) * sin_t) + b * (sin(phi) * sin_t) + centre * cos_t);
    if (!isinf(dist)) { dist = dist * cos_t - sqrt(max(radius * radius - dist * dist * sin_t * sin_t, 0.0)); }
}

// Direct light from every light (only when `lights`; their random numbers are drawn either way),
// one sky sample and one emitting triangle.
float3 direct(Ctx c, Surface s, float3 v, inout Rng rng, bool lights) {
    float3 sum = float3(0.0);
    for (uint i = 0; i < c.light_count; i++) {
        float3 l; float dist; float3 irradiance;
        if (!arriving(c, i, s.p, l, dist, irradiance)) continue;
        if (dot(l, s.ng) > 0.0) {
            float3 sl = l;
            float sdist = dist;
            toward_size(c, i, sl, sdist, rng);
            float3 through = float3(0.0);
            if (lights && dot(sl, s.ng) > 0.0) through = transmittance(c, s, sl, sdist);
            if (max3(through) > 0.0) {
                sum += eval_program(c, s.mat, s.uv, s.n, v, l) * irradiance * through;
            }
        }
    }
    if (c.has_env != 0) {
        float3 dir, radiance; float pdf;
        env_sample(c, next(rng), next(rng), dir, radiance, pdf);
        float3 through = float3(0.0);
        if (pdf > 0.0 && dot(dir, s.ng) > 0.0) through = transmittance(c, s, dir, INF);
        if (max3(through) > 0.0) {
            float3 f = eval_program(c, s.mat, s.uv, s.n, v, dir);
            sum += f * radiance / pdf * power(pdf, bsdf_pdf(c, s.mat, s.uv, s.n, v, dir)) * through;
        }
    }
    float u0 = next(rng), u1 = next(rng), u2 = next(rng);
    if (c.emitter_count > 0) {
        uint k = pick(c.ecdf, c.emitter_count, u0);
        float4 a = c.emitters[k * 3], b = c.emitters[k * 3 + 1], d = c.emitters[k * 3 + 2];
        float su = sqrt(u1);
        float3 q = a.xyz * (1.0 - su) + b.xyz * (su * (1.0 - u2)) + d.xyz * (su * u2);
        float3 to = q - s.p;
        float d2 = dot(to, to), dist = sqrt(d2);
        if (dist > 0.0) {
            float3 l = to / dist;
            float3 normal = cross(b.xyz - a.xyz, d.xyz - a.xyz);
            normal = dot(normal, normal) > 0.0 ? normalize(normal) : float3(0.0);
            float cos_l = abs(dot(normal, l));
            float3 through = float3(0.0);
            if (cos_l > 0.0 && dot(l, s.ng) > 0.0) through = transmittance(c, s, l, dist);
            if (max3(through) > 0.0) {
                uint inst = asuint(a.w);
                uint mat = asuint(c.shading[inst * SHADING_ROWS + 3].y);
                UvPoint at = uv_point(c, inst, asuint(b.w), su * (1.0 - u2), su * u2);
                float3 le = shown(c, mat, at).emissive;
                float pdf = d2 / (cos_l * c.emitter_area);
                float3 f = eval_program(c, s.mat, s.uv, s.n, v, l);
                sum += f * le / pdf * power(pdf, bsdf_pdf(c, s.mat, s.uv, s.n, v, l)) * through;
            }
        }
    }
    return sum;
}

// Where the fog's scattered light continues (`cpu.rs` `FogPath`, M9 9.8b1): one of the camera's
// fog segments' scattering points, kept with probability 1 / the segments so far.
struct FogPath { Ray ray; float3 beta; uint seen; };

// Offers a continuation; draws a number only from the second on.
void offer(inout FogPath f, Ray ray, float3 beta, inout Rng rng) {
    f.seen++;
    if (f.seen == 1 || next(rng) * float(f.seen) < 1.0) { f.ray = ray; f.beta = beta; }
}

// The light the fog scatters once toward the camera along `ray` before `reach` (`through_fog`, M9
// 9.8a2): one point drawn by optical depth, lit by every light it sees; `onward` is the ray the
// light it gathers from the scene arrives along, drawn by the phase function, and `weight` its
// weight (M9 9.8b1; weight 0: none).
float3 through_fog(Ctx c, Ray ray, float reach, inout Rng rng, out Ray onward, out float3 weight) {
    onward = ray;
    weight = float3(0.0);
    float u = next(rng);
    float scatter = 1.0 - exp(-fog_optical_depth(c.fog, ray.o, ray.d, reach));
    if (scatter <= 0.0) return float3(0.0);
    float depth = -log(max(1.0 - u * scatter, 1.17549435e-38));
    float t = fog_distance_for_depth(c.fog, ray.o, ray.d, depth);
    t = t < 0.0 ? reach : min(t, reach);
    float3 x = ray.o + ray.d * t;
    float3 sum = float3(0.0);
    for (uint i = 0; i < c.light_count; i++) {
        float3 l; float dist; float3 irradiance;
        if (!arriving(c, i, x, l, dist, irradiance)) continue;
        float phase = fog_phase(c.fog, dot(l, ray.d));
        toward_size(c, i, l, dist, rng);
        float3 through = transmittance_from(c, x, x, l, dist);
        if (max3(through) > 0.0) { sum += irradiance * phase * through; }
    }
    weight = c.fog_albedo * scatter;
    float cos_t = fog_sample_phase_cos(c.fog, next(rng));
    float phi = 6.28318530718 * next(rng);
    float sin_t = sqrt(max(1.0 - cos_t * cos_t, 0.0));
    float3 across, up;
    orthonormal_basis(ray.d, across, up);
    onward.o = x;
    onward.d = normalize(across * (cos(phi) * sin_t) + up * (sin(phi) * sin_t) + ray.d * cos_t);
    onward.tmin = 0.0;
    onward.tmax = INF;
    return weight * sum;
}

// One path from `ray` with throughput `beta` at `bounce` (`cpu.rs` `walk`); with `camera`, its fog
// segments offer their continuations to `fog`.
float3 walk(Ctx c, Ray ray, float3 beta, uint bounce, bool camera, inout Rng rng, inout FogPath fog) {
    float exposure = max(c.exposure, 1.17549435e-38);
    float3 radiance = float3(0.0);
    float last_pdf = -1.0;
    uint passes = 0;
    for (;;) {
        // Whether the lights' direct light and emission here count (not at an indirect render's
        // first surface).
        bool kept = c.indirect == 0 || bounce > 0;
        Hit h = intersect(c, ray, false);
        if (bounce == 0 && camera && c.has_fog != 0) {
            float reach = h.found ? h.t : INF;
            // An indirect render leaves out the lights' single scattering too (drawn either way).
            Ray onward; float3 weight;
            float3 scattered = through_fog(c, ray, reach, rng, onward, weight);
            if (kept) radiance += beta * scattered;
            if (max3v(weight) > 0.0) offer(fog, onward, beta * weight, rng);
            beta *= exp(-fog_optical_depth(c.fog, ray.o, ray.d, reach));
        }
        if (!h.found) {
            if (!kept) {
                // An indirect render's camera misses are black.
            } else if (bounce == 0 && last_pdf < 0.0 && c.sky_visible == 0) {
                radiance += beta * c.clear / exposure;
            } else if (c.has_env != 0) {
                float w = last_pdf < 0.0 ? 1.0 : power(last_pdf, env_pdf(c, ray.d));
                radiance += capped(c, beta * env_radiance(c, ray.d) * w, bounce);
            }
            break;
        }
        Surface s = surface(c, ray, h);
        uint4 m0 = c.mtab[s.mat * 6];
        Entry sh = shown(c, s.mat, s.uv);
        // `cpu.rs` `meet`: a blended surface met with probability alpha weighs 1 / alpha (its
        // shading is premultiplied), so on average it shows alpha x the surface.
        bool through = false;
        float weight = 1.0;
        if (m0.z == 1) through = sh.alpha < asfloat(c.mtab[s.mat * 6 + 1].x);
        else if (m0.z == 2) {
            float u = next(rng);
            through = u >= sh.alpha;
            if (!through) weight = 1.0 / sh.alpha;
        }
        if (through && passes < MAX_PASSES) {
            passes++;
            ray.o = s.p + ray.d * offset_of(s.p);
            continue;
        }
        beta *= weight;
        passes = 0;
        float3 emission = sh.emissive;
        if (m0.w != 0) {
            if (kept) { radiance += beta * (sh.color + emission) / exposure; }
            break;
        }
        if (kept && max3v(emission) > 0.0) {
            float w = 1.0;
            if (last_pdf >= 0.0) {
                float cos_l = abs(dot(s.ng, -ray.d));
                float epdf = (c.emitter_count == 0 || cos_l <= 0.0) ? 0.0 : s.t * s.t / (cos_l * c.emitter_area);
                w = power(last_pdf, epdf);
            }
            radiance += capped(c, beta * emission * w, bounce);
        }
        if (bounce >= c.max_bounces) break;
        float3 v = -ray.d;
        radiance += capped(c, beta * direct(c, s, v, rng, kept), bounce + 1);
        float3 l; float pdf;
        if (!sample_bsdf(c, s.mat, s.uv, s.n, v, rng, l, pdf)) break;
        if (dot(l, s.ng) <= 0.0 || pdf <= 0.0) break;
        float3 f = eval_program(c, s.mat, s.uv, s.n, v, l);
        if (max3v(f) <= 0.0) break;
        beta *= f / pdf;
        last_pdf = pdf;
        bounce++;
        if (bounce >= 3) {
            float survive = min(max3v(beta), 0.95);
            if (next(rng) >= survive) break;
            beta /= survive;
        }
        ray.o = s.p + s.ng * offset_of(s.p);
        ray.d = l;
        ray.tmin = 0.0;
        ray.tmax = INF;
    }
    return radiance;
}

// The radiance arriving along `ray` (not yet exposed): `cpu.rs` `trace`. The camera's path, then the
// path the fog's light continues on from one of its scattering points (M9 9.8b1).
float3 trace(Ctx c, Ray ray, inout Rng rng) {
    FogPath fog;
    fog.ray = ray;
    fog.beta = float3(0.0);
    fog.seen = 0;
    float3 radiance = walk(c, ray, float3(1.0), 0, true, rng, fog);
    if (fog.seen > 0) {
        FogPath none = fog;
        radiance += walk(c, fog.ray, fog.beta * float(fog.seen), 1, false, rng, none);
    }
    return radiance;
}

[shader("compute")]
[numthreads(8, 8, 1)]
void trace_pixels(uint3 id : SV_DispatchThreadID, uniform Push push) {
    Ctx c = context(push.header);
    if (id.x >= c.width || id.y >= c.height) return;
    uint pixel = id.y * c.width + id.x;
    float3 sum = float3(0.0);
    for (uint s = push.first; s < push.first + push.count; s++) {
        Rng rng;
        rng.seed = c.seed; rng.pixel = pixel; rng.sample = s; rng.dim = 0;
        Ray r = camera_ray(c, id.x, id.y, rng);
        sum += trace(c, r, rng);
    }
    float4* out = (float4*)g_buffers.ptr[push.out];
    out[pixel] += float4(sum, 0.0);
}
