// Culling statistics on the GPU (M8 8.14): the counts `render.stats` reports, tallied from the
// frame's cull codes so only a few words cross to the CPU, not a word per meshlet. The rules are
// `cull_stats::tally`'s (its CPU reference): a code word is the code in bits 0-7 (1..=7 known)
// and the meshlet's triangles in bits 8-15; a meshlet reached a stage if its code is past it.
// Integer atomics add in any order to the same sums, so the counts are deterministic.
import bindless;
import dispatch;

// codes, spans (or 0), how many spans (or codes), out: bindless buffer indices.
struct TallyPush { uint codes; uint spans; uint count; uint out; };

static const uint INSTANCE = 1;
static const uint FRUSTUM = 2;
static const uint CONE = 3;
static const uint OCCLUDED = 4;
static const uint DRAWN = 5;
static const uint DRAWN_LATE = 6;
static const uint KNOWN_MAX = 7;

bool known(uint code) { return code >= 1 && code <= KNOWN_MAX; }
uint past(uint code, uint stage) { return known(code) && code > stage ? 1 : 0; }

void add(uint* out, uint word, uint value) {
    if (value == 0) return;
    uint old;
    InterlockedAdd(out[word], value, old);
}

// One thread per span (`cull_stats::span_table`: first, meshlets, view, 0). Out words are
// `CullTally`'s fields in order: candidates, after_instance_frustum, after_frustum, after_cone,
// after_occlusion, drawn, drawn_late, triangles, instances, instances_culled, shadow_drawn.
[shader("compute")]
[numthreads(64, 1, 1)]
void cull_tally(uint3 dtid : SV_DispatchThreadID, uniform TallyPush push) {
    uint idx = dispatch_index(dtid, 64);
    if (idx >= push.count) return;
    uint* spans = g_buffers.ptr[push.spans];
    uint* codes = g_buffers.ptr[push.codes];
    uint* out = g_buffers.ptr[push.out];
    uint first = spans[idx * 4], meshlets = spans[idx * 4 + 1], view = spans[idx * 4 + 2];
    if (view > 0) {
        uint shadow = 0;
        for (uint m = 0; m < meshlets; m++) {
            shadow += (codes[first + m] & 0xff) == DRAWN ? 1 : 0;
        }
        add(out, 10, shadow);
        return;
    }
    uint inst = 0, frustum = 0, cone = 0, occl = 0, drawn = 0, late = 0, triangles = 0;
    for (uint m = 0; m < meshlets; m++) {
        uint word = codes[first + m];
        uint code = word & 0xff;
        inst += past(code, INSTANCE);
        frustum += past(code, FRUSTUM);
        cone += past(code, CONE);
        uint shown = past(code, OCCLUDED);
        occl += shown;
        drawn += shown;
        triangles += shown * ((word >> 8) & 0xff);
        late += code == DRAWN_LATE ? 1 : 0;
    }
    add(out, 0, meshlets);
    add(out, 1, inst);
    add(out, 2, frustum);
    add(out, 3, cone);
    add(out, 4, occl);
    add(out, 5, drawn);
    add(out, 6, late);
    add(out, 7, triangles);
    add(out, drawn > 0 ? 8 : 9, 1);
}

// One thread per code: how many say Drawn, added to out word 0 (the VSM's `shadow_meshlets`).
[shader("compute")]
[numthreads(64, 1, 1)]
void count_drawn(uint3 dtid : SV_DispatchThreadID, uniform TallyPush push) {
    uint idx = dispatch_index(dtid, 64);
    if (idx >= push.count) return;
    uint* codes = g_buffers.ptr[push.codes];
    if ((codes[idx] & 0xff) == DRAWN) {
        add(g_buffers.ptr[push.out], 0, 1);
    }
}
