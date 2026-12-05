// Motion blur (M16 16.5, ADR-0344; `post/motion_blur.rs`). McGuire, Hennessy, Bukowski and Osman,
// "A Reconstruction Filter for Plausible Motion Blur" (I3D 2012), after the temporal resolve at the
// output size. A pixel's blur is a radius vector: its motion (UV units, internal size, now − then)
// in output pixels times half the shutter. `motion_blur_tiles` keeps each TILE-pixel tile's longest
// vector, `motion_blur_neighbours` the longest within `reach` tiles (clamped to the longest radius),
// and `motion_blur_gather` gathers along that with McGuire's depth-aware weights. A pixel whose
// neighbourhood moves under half a pixel is copied as is, so a still frame is bit for bit.
// The tile kernels mirror concordia_render_types::motion_blur (a test keeps them equal).
import bindless;

// One push for every kernel; texture fields are bindless indices. color, target: the HDR in and
// out (output size); depth, motion: the internal targets; tiles, neighbours: one texel per tile.
// depth_terms linearize depth: z = -(x·d + y) / (z·d + w).
struct MotionBlurPush {
    uint color; uint depth; uint motion; uint tiles;
    uint neighbours; uint target; uint width; uint height;
    uint internal_width; uint internal_height; uint tiles_width; uint tiles_height;
    uint reach; uint pad0; uint pad1; uint pad2;
    float4 depth_terms;
    float half_shutter; float max_radius; float pad3; float pad4;
};

// A tile's side in output pixels (mirrors `TILE`).
static const uint TILE = 20;
// Gather taps on each side of the pixel along the neighbourhood's vector.
static const int SIDE_TAPS = 7;
// Depths closer than this fraction of the nearer one are the same surface (soft compare).
static const float SOFT_Z = 0.05;
// Depth for the sky and anything past it.
static const float FAR_Z = 1e6;

float4 load(uint tex, int2 p, int2 size) {
    return g_textures.tex[NonUniformResourceIndex(tex)].Load(int3(clamp(p, int2(0, 0), size - 1), 0));
}

int2 internal_size(MotionBlurPush push) { return int2(push.internal_width, push.internal_height); }

// The internal pixel output pixel `p` reads.
int2 internal_pixel(MotionBlurPush push, int2 p) {
    float2 at = (float2(p) + 0.5) * float2(internal_size(push)) / float2(push.width, push.height);
    return min(int2(floor(at)), internal_size(push) - 1);
}

// Output pixel `p`'s radius vector, before the clamp.
float2 velocity(MotionBlurPush push, int2 p) {
    float2 m = load(push.motion, internal_pixel(push, p), internal_size(push)).rg;
    return m * float2(push.width, push.height) * push.half_shutter;
}

float2 clamp_length(float2 v, float most) {
    float l = sqrt(v.x * v.x + v.y * v.y);
    return l > most ? v * (most / l) : v;
}

float length_squared(float2 v) { return v.x * v.x + v.y * v.y; }

// Each tile's longest radius vector (unclamped; the first in row order on a tie).
[shader("compute")]
[numthreads(8, 8, 1)]
void motion_blur_tiles(uint3 id : SV_DispatchThreadID, uniform MotionBlurPush push) {
    if (id.x >= push.tiles_width || id.y >= push.tiles_height) { return; }
    int2 lo = int2(id.xy) * int(TILE);
    int2 hi = min(lo + int(TILE), int2(push.width, push.height));
    float2 best = float2(0.0, 0.0);
    float longest = 0.0;
    for (int y = lo.y; y < hi.y; y++) {
        for (int x = lo.x; x < hi.x; x++) {
            float2 v = velocity(push, int2(x, y));
            float l = length_squared(v);
            if (l > longest) { longest = l; best = v; }
        }
    }
    g_storage.tex[push.tiles][id.xy] = float4(best, 0.0, 0.0);
}

// Each tile's longest tile vector within `reach` tiles (the first in row order on a tie), clamped
// to the longest radius.
[shader("compute")]
[numthreads(8, 8, 1)]
void motion_blur_neighbours(uint3 id : SV_DispatchThreadID, uniform MotionBlurPush push) {
    if (id.x >= push.tiles_width || id.y >= push.tiles_height) { return; }
    int2 size = int2(push.tiles_width, push.tiles_height);
    int r = int(push.reach);
    float2 best = float2(0.0, 0.0);
    float longest = 0.0;
    for (int dy = -r; dy <= r; dy++) {
        for (int dx = -r; dx <= r; dx++) {
            int2 t = int2(id.xy) + int2(dx, dy);
            if (any(t < int2(0, 0)) || any(t >= size)) { continue; }
            float2 v = load(push.tiles, t, size).rg;
            float l = length_squared(v);
            if (l > longest) { longest = l; best = v; }
        }
    }
    g_storage.tex[push.neighbours][id.xy] = float4(clamp_length(best, push.max_radius), 0.0, 0.0);
}

float linear_depth(float4 terms, float d) { return -(terms.x * d + terms.y) / (terms.z * d + terms.w); }

// Output pixel `p`'s linear depth (the sky and anything not finite read as far).
float depth_at(MotionBlurPush push, int2 p) {
    float d = load(push.depth, internal_pixel(push, p), internal_size(push)).r;
    float z = linear_depth(push.depth_terms, d);
    return z > 0.0 && z < FAR_Z ? z : FAR_Z;
}

// How much depth `a` is in front of `b`: 1 at or in front, 0 once behind by SOFT_Z of the nearer.
float closer(float a, float b) { return saturate(1.0 - (a - b) / (SOFT_Z * min(a, b))); }

// A blur of radius `l` covers a tap `d` away this much (linear falloff), measured to the tap
// pixel's near edge, so a smear spans its whole radius (a still pixel's half-pixel radius still
// covers no neighbour).
float cone(float d, float l) { return saturate(1.0 - (d - 0.5) / l); }

// A blur of radius `l` covers distance `d` (a soft step at `l`).
float cylinder(float d, float l) { return 1.0 - smoothstep(0.95 * l, 1.05 * l, d); }

// A fixed per-pixel jitter in [0, 1): an integer hash, so the CPU reference computes the same bits.
float noise(int2 p) {
    uint h = uint(p.x) * 0x8da6b343u ^ uint(p.y) * 0xd8163841u;
    h ^= h >> 13;
    h *= 0x5bd1e995u;
    h ^= h >> 15;
    return float(h >> 8) / 16777216.0;
}

// The reconstruction: the pixel, then 2 · SIDE_TAPS taps along the neighbourhood's vector, each
// weighted by whether it blurs over this pixel (in front), this pixel blurs over it (behind), or
// both blur alike (McGuire 2012's three cases).
[shader("compute")]
[numthreads(8, 8, 1)]
void motion_blur_gather(uint3 id : SV_DispatchThreadID, uniform MotionBlurPush push) {
    if (id.x >= push.width || id.y >= push.height) { return; }
    int2 size = int2(push.width, push.height);
    int2 x = int2(id.xy);
    float4 centre = load(push.color, x, size);
    float2 vn = load(push.neighbours, x / int(TILE), int2(push.tiles_width, push.tiles_height)).rg;
    if (length_squared(vn) <= 0.25) {
        g_storage.tex[push.target][id.xy] = centre;
        return;
    }
    float lx = max(length(clamp_length(velocity(push, x), push.max_radius)), 0.5);
    float zx = depth_at(push, x);
    float weight = 1.0 / lx;
    float3 sum = centre.rgb * weight;
    float jitter = noise(x);
    for (int i = 0; i < 2 * SIDE_TAPS; i++) {
        // Stratified along the vector out to its tip on both sides: tap k of a side lies in
        // ((k − 1) / SIDE_TAPS, k / SIDE_TAPS] of the radius.
        float side = i < SIDE_TAPS ? -1.0 : 1.0;
        float t = side * (float(i % SIDE_TAPS + 1) - jitter) / float(SIDE_TAPS);
        int2 y = clamp(int2(floor(float2(x) + vn * t + 0.5)), int2(0, 0), size - 1);
        float d = length(float2(y - x));
        float ly = max(length(clamp_length(velocity(push, y), push.max_radius)), 0.5);
        float zy = depth_at(push, y);
        float a = closer(zy, zx) * cone(d, ly) + closer(zx, zy) * cone(d, lx)
            + cylinder(d, ly) * cylinder(d, lx) * 2.0;
        weight += a;
        sum += load(push.color, y, size).rgb * a;
    }
    g_storage.tex[push.target][id.xy] = float4(sum / weight, centre.a);
}
