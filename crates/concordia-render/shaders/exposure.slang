// Auto-exposure's metering histogram (M16 16.2, ADR-0341; `exposure.rs`). Mirrors
// concordia_render_types::exposure (the CPU reference; a test keeps them equal): 64 bins of log2
// absolute luminance over -8..16 (cd/m²), each pixel adding its integer metering weight. Integer
// atomics add in any order to the same sums, so the histogram is deterministic.
import bindless;

// hdr: the pre-exposed HDR texture; buffer: the 64 bins; width, height: the image; metering: 0
// average, 1 centre-weighted, 2 spot; exposure: the frame's (luminance is divided by it).
struct ExposurePush { uint hdr; uint buffer; uint width; uint height; uint metering; float exposure; };

static const uint BINS = 64;
static const float LOG2_MIN = -8.0;
static const float LOG2_MAX = 16.0;
static const uint FULL_WEIGHT = 16;
static const float SPOT_RADIUS = 0.2;

groupshared uint g_bins[BINS];

// The metering weight of pixel `p` (distances in half image heights from the centre).
uint metering_weight(uint metering, uint2 p, uint2 size) {
    if (metering == 0) { return FULL_WEIGHT; }
    float h = float(size.y);
    float dx = (2.0 * float(p.x) + 1.0 - float(size.x)) / h;
    float dy = (2.0 * float(p.y) + 1.0 - h) / h;
    float d2 = dx * dx + dy * dy;
    if (metering == 1) { return 1 + uint(floor(15.0 * max(0.0, 1.0 - d2))); }
    return d2 <= SPOT_RADIUS * SPOT_RADIUS ? FULL_WEIGHT : 0;
}

// The bin of absolute luminance `l`, or -1 when it is not finite or no light (empty background).
int luminance_bin(float l) {
    if (isnan(l) || isinf(l) || l <= 0.0) { return -1; }
    float t = (log2(l) - LOG2_MIN) * (float(BINS) / (LOG2_MAX - LOG2_MIN));
    return clamp(int(floor(t)), 0, int(BINS) - 1);
}

// Zeroes the bins (before `exposure_histogram`).
[shader("compute")]
[numthreads(64, 1, 1)]
void exposure_clear(uint3 id : SV_DispatchThreadID, uniform ExposurePush push) {
    if (id.x < BINS) { g_buffers.ptr[push.buffer][id.x] = 0; }
}

// One thread per pixel: the group's bins in shared memory, then added to the buffer's.
[shader("compute")]
[numthreads(16, 16, 1)]
void exposure_histogram(uint3 id : SV_DispatchThreadID, uint index : SV_GroupIndex, uniform ExposurePush push) {
    if (index < BINS) { g_bins[index] = 0; }
    GroupMemoryBarrierWithGroupSync();
    if (id.x < push.width && id.y < push.height) {
        float3 c = g_textures.tex[push.hdr].Load(int3(int2(id.xy), 0)).rgb;
        float l = (0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b) / push.exposure;
        int bin = luminance_bin(l);
        uint w = metering_weight(push.metering, id.xy, uint2(push.width, push.height));
        if (bin >= 0 && w > 0) { InterlockedAdd(g_bins[bin], w); }
    }
    GroupMemoryBarrierWithGroupSync();
    if (index < BINS && g_bins[index] > 0) {
        uint old;
        InterlockedAdd(g_buffers.ptr[push.buffer][index], g_bins[index], old);
    }
}
