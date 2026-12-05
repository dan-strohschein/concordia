// Depth of field (M16 16.4, ADR-0343; `post/dof.rs`). The thin lens's signed circle of confusion
// from reverse-Z depth (Potmesil & Chakravarty 1981; `concordia_render_types::dof` is the CPU
// reference), then scatter-as-gather bokeh at half the internal size with separate near and far
// fields (Jimenez 2014, "Next Generation Post Processing in Call of Duty: Advanced Warfare"):
// `dof_prepare` halves colour and CoC, `dof_tiles` and `dof_dilate` find each tile's largest near
// radius, `dof_gather` gathers both fields, and `dof_composite` blends them into the internal HDR
// by coverage before the temporal resolve. CoCs are signed diameters in internal pixels: negative
// in front of the focus (near), positive behind it (far).
import bindless;

// One push for every kernel; each reads what it needs. Texture fields are bindless indices.
// color, depth: the internal HDR and depth; half_res: colour and CoC at half size; tiles,
// dilated: each tile's largest near radius; far_field, near_field: premultiplied colour and
// coverage; target: the composite's output. reach: how many tiles a near radius can cross.
// depth_terms linearize depth: z = -(x·d + y) / (z·d + w). coc: K · (1 − focus / z) clamped to
// ±2 · max_radius (internal pixels).
struct DofPush {
    uint color; uint depth; uint half_res; uint tiles;
    uint dilated; uint far_field; uint near_field; uint target;
    uint width; uint height; uint half_width; uint half_height;
    uint tiles_width; uint tiles_height; uint reach; uint pad0;
    float4 depth_terms;
    float coc_scale; float focus; float max_radius; float pad1;
};

// A tile is TILE internal pixels square (TILE / 2 half texels).
static const uint TILE = 16;
// The gather's rings: ring k (1..RINGS) has 8k taps at radius k / RINGS, so each tap stands for
// the same area, π R² / (4 RINGS²); with the centre, 1 + 4 RINGS (RINGS + 1) taps.
static const int RINGS = 4;
static const float PI = 3.14159265;

float linear_depth(float4 terms, float d) { return -(terms.x * d + terms.y) / (terms.z * d + terms.w); }

// The signed CoC diameter in internal pixels of reverse-Z depth `d` (0 for no positive depth).
float coc(DofPush push, float d) {
    float z = linear_depth(push.depth_terms, d);
    if (!(z > 0.0)) { return 0.0; }
    float limit = 2.0 * push.max_radius;
    return clamp(push.coc_scale * (1.0 - push.focus / z), -limit, limit);
}

float4 load(uint tex, int2 p, int2 size) {
    return g_textures.tex[NonUniformResourceIndex(tex)].Load(int3(clamp(p, int2(0, 0), size - 1), 0));
}

float4 bilinear(uint tex, float2 uv) {
    return g_textures.tex[NonUniformResourceIndex(tex)].SampleLevel(g_textures.samplers[SAMPLER_LINEAR_CLAMP], uv, 0);
}

bool finite3(float3 c) { return all(c == c) && all(abs(c) < 65504.0); }

// How much a sample at `radius` (internal pixels) is out of focus: none below half a pixel, all
// from one and a half.
float defocus(float radius) { return smoothstep(0.5, 1.5, radius); }

// Tap `i` of ring `r` (0 is the centre) on the unit disc; odd rings are turned half a tap so the
// taps don't line up radially.
float2 tap(int r, int i) {
    if (r == 0) { return float2(0.0, 0.0); }
    float angle = (float(i) + 0.5 * float(r & 1)) * (2.0 * PI / float(8 * r));
    return float(r) / float(RINGS) * float2(cos(angle), sin(angle));
}

// Half size: each texel the 2 × 2 internal pixels' colour, weighted toward the nearest CoC, and
// that CoC (alpha), so a texel straddling a depth edge belongs to its nearer surface.
[shader("compute")]
[numthreads(8, 8, 1)]
void dof_prepare(uint3 id : SV_DispatchThreadID, uniform DofPush push) {
    if (id.x >= push.half_width || id.y >= push.half_height) { return; }
    int2 size = int2(push.width, push.height);
    float c[4]; float3 rgb[4];
    float nearest = 1e9;
    [ForceUnroll]
    for (int k = 0; k < 4; k++) {
        int2 p = int2(id.xy) * 2 + int2(k & 1, k >> 1);
        float3 s = load(push.color, p, size).rgb;
        rgb[k] = finite3(s) ? max(s, 0.0) : 0.0;
        c[k] = coc(push, load(push.depth, p, size).r);
        nearest = min(nearest, c[k]);
    }
    float3 sum = 0.0; float weight = 0.0;
    [ForceUnroll]
    for (int k = 0; k < 4; k++) {
        float w = 1.0 / (1.0 + abs(c[k] - nearest));
        sum += rgb[k] * w; weight += w;
    }
    g_storage.tex[push.half_res][id.xy] = float4(sum / weight, nearest);
}

// Per tile: the largest near radius (internal pixels) of its half texels.
[shader("compute")]
[numthreads(8, 8, 1)]
void dof_tiles(uint3 id : SV_DispatchThreadID, uniform DofPush push) {
    if (id.x >= push.tiles_width || id.y >= push.tiles_height) { return; }
    int2 half_size = int2(push.half_width, push.half_height);
    int side = int(TILE / 2);
    float largest = 0.0;
    for (int y = 0; y < side; y++) {
        for (int x = 0; x < side; x++) {
            int2 p = int2(id.xy) * side + int2(x, y);
            if (any(p >= half_size)) { continue; }
            largest = max(largest, -load(push.half_res, p, half_size).a * 0.5);
        }
    }
    g_storage.tex[push.tiles][id.xy] = float4(largest, 0.0, 0.0, 0.0);
}

// Per tile: the largest near radius within `reach` tiles, which is how far a near circle spreads.
[shader("compute")]
[numthreads(8, 8, 1)]
void dof_dilate(uint3 id : SV_DispatchThreadID, uniform DofPush push) {
    if (id.x >= push.tiles_width || id.y >= push.tiles_height) { return; }
    int2 size = int2(push.tiles_width, push.tiles_height);
    int reach = int(push.reach);
    float largest = 0.0;
    for (int y = -reach; y <= reach; y++) {
        for (int x = -reach; x <= reach; x++) {
            int2 p = int2(id.xy) + int2(x, y);
            if (any(p < 0) || any(p >= size)) { continue; }
            float r = load(push.tiles, p, size).r;
            // A circle of radius r reaches the tile only if it spans the tiles between.
            float gap = max(float(max(abs(x), abs(y)) - 1), 0.0) * float(TILE);
            largest = r > gap ? max(largest, r) : largest;
        }
    }
    g_storage.tex[push.dilated][id.xy] = float4(largest, 0.0, 0.0, 0.0);
}

// The fraction of a sample's circle of `radius` that reaches `dist` away (both internal pixels):
// a one-pixel ramp at its rim.
float covers(float radius, float dist) { return saturate(radius - dist + 0.5); }

// Scatter as gather over the disc of `radius` (internal pixels) around half texel `p`: each tap
// adds its colour where its own circle covers `p`, weighted by the tap's area over its circle's
// area (so a uniform field sums to 1, whatever the radii). `far` picks the field: far taps
// behind the centre spread no further than the centre's own circle (a far background never
// covers a nearer far surface past its blur); near taps count by how defocused they are.
float4 gather(DofPush push, int2 p, float radius, float centre, bool far) {
    int2 half_size = int2(push.half_width, push.half_height);
    float3 sum = 0.0; float weight = 0.0;
    float area = radius * radius / float(4 * RINGS * RINGS);
    for (int k = 0; k < 1 + 4 * RINGS * (RINGS + 1); k++) {
        // Ring r holds taps 4r(r − 1) + 1 ..= 4r(r + 1).
        int r = 0;
        while (4 * r * (r + 1) < k) { r++; }
        float2 offset = tap(r, k - max(4 * r * (r - 1) + 1, 0)) * radius;
        float dist = length(offset);
        float4 s = load(push.half_res, p + int2(round(offset * 0.5)), half_size);
        float own = abs(s.a) * 0.5;
        float w;
        if (far) {
            if (s.a <= 0.0) { continue; }
            float reach = s.a > centre ? min(own, centre * 0.5) : own;
            w = covers(reach, dist) / max(reach * reach, 0.25);
        } else {
            if (s.a >= 0.0) { continue; }
            w = covers(own, dist) * defocus(own) / max(own * own, 0.25);
        }
        w *= area;
        sum += s.rgb * w; weight += w;
    }
    if (weight <= 0.0) { return 0.0; }
    float coverage = saturate(weight);
    return float4(sum / weight * coverage, coverage);
}

// Per half texel: the far field over its own circle, and the near field over its tile's largest
// near circle; both premultiplied by coverage.
[shader("compute")]
[numthreads(8, 8, 1)]
void dof_gather(uint3 id : SV_DispatchThreadID, uniform DofPush push) {
    if (id.x >= push.half_width || id.y >= push.half_height) { return; }
    int2 half_size = int2(push.half_width, push.half_height);
    int2 p = int2(id.xy);
    float centre = load(push.half_res, p, half_size).a;
    float4 far = 0.0;
    if (centre > 0.0) { far = gather(push, p, centre * 0.5, centre, true); }
    int2 tiles = int2(push.tiles_width, push.tiles_height);
    float near_radius = load(push.dilated, p / int(TILE / 2), tiles).r;
    float4 near = 0.0;
    if (near_radius >= 0.5) { near = gather(push, p, near_radius, centre, false); }
    g_storage.tex[push.far_field][id.xy] = far;
    g_storage.tex[push.near_field][id.xy] = near;
}

// Per internal pixel: the sharp colour, the far field where the pixel itself is defocused behind
// the focus (by its own full-resolution CoC, so in-focus pixels never take a neighbour's blur),
// then the near field over it by its coverage. Alpha (the reactive mask) is kept.
[shader("compute")]
[numthreads(8, 8, 1)]
void dof_composite(uint3 id : SV_DispatchThreadID, uniform DofPush push) {
    if (id.x >= push.width || id.y >= push.height) { return; }
    int2 size = int2(push.width, push.height);
    float4 sharp = load(push.color, int2(id.xy), size);
    float c = coc(push, load(push.depth, int2(id.xy), size).r);
    float2 uv = (float2(id.xy) + 0.5) * 0.5 / float2(push.half_width, push.half_height);
    float3 result = sharp.rgb;
    float4 far = bilinear(push.far_field, uv);
    float far_blend = c > 0.0 && far.a > 1e-4 ? defocus(c * 0.5) : 0.0;
    if (far_blend > 0.0) { result = lerp(result, far.rgb / far.a, far_blend); }
    float4 near = bilinear(push.near_field, uv);
    if (near.a > 1e-4) { result = lerp(result, near.rgb / near.a, saturate(near.a)); }
    g_storage.tex[push.target][id.xy] = float4(result, sharp.a);
}

// The `coc` view (M16 16.7a): each internal pixel's signed circle of confusion, near (in front of
// the focus) orange and far blue, scaled by its share of the limit (±2 · max_radius); black in
// focus. Writes `target` only; nothing else of depth of field runs.
[shader("compute")]
[numthreads(8, 8, 1)]
void dof_coc_view(uint3 id : SV_DispatchThreadID, uniform DofPush push) {
    if (id.x >= push.width || id.y >= push.height) { return; }
    int2 size = int2(push.width, push.height);
    float c = coc(push, load(push.depth, int2(id.xy), size).r);
    float share = saturate(abs(c) / max(2.0 * push.max_radius, 1e-6));
    float3 hue = c < 0.0 ? float3(1.0, 0.45, 0.05) : float3(0.1, 0.4, 1.0);
    g_storage.tex[push.target][id.xy] = float4(hue * share, 1.0);
}
