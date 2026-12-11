// Sparx prelude: the module context, the particle RNG and the pool's word access.

// What a module sees besides its structs: the step, the emitter's age, the RNG key, and where
// its data interfaces' records are (the dispatch's interface buffer and the instance).
struct SparxCtx
{
    float dt;
    float emitter_age;
    uint2 seed;
    uint id;
    uint module;
    uint tick;
    uint interfaces;
    uint instance;
};

// The PCG hash of one word (Jarzynski and Olano, JCGT 2020, `pcg_hash`).
uint sparx_pcg(uint v)
{
    uint state = v * 747796405u + 2891336453u;
    uint word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

// A uniform float in [0, 1): the PCG hash chained over (seed low, seed high, id, module, tick,
// stream), each word xored into the previous hash, top 24 bits kept.
// `reference::random::sparx_random` computes the same bits.
float sparx_random(SparxCtx ctx, uint stream)
{
    uint h = sparx_pcg(ctx.seed.x);
    h = sparx_pcg(h ^ ctx.seed.y);
    h = sparx_pcg(h ^ ctx.id);
    h = sparx_pcg(h ^ ctx.module);
    h = sparx_pcg(h ^ ctx.tick);
    h = sparx_pcg(h ^ stream);
    return float(h >> 8u) * (1.0 / 16777216.0);
}

// Two unit tangents completing the unit `n` to an orthonormal basis: the branchless basis of
// Duff et al. (JCGT 2017). `reference::modules::basis` computes the same.
void sparx_basis(float3 n, out float3 t1, out float3 t2)
{
    float s = n.z >= 0.0 ? 1.0 : -1.0;
    float a = -1.0 / (s + n.z);
    float b = n.x * n.y * a;
    t1 = float3(1.0 + s * n.x * n.x * a, s * b, -s * n.x);
    t2 = float3(b, s + n.y * n.y * a, -n.y);
}

// `Random` module arguments draw from their own streams: argument k (in the descriptor's
// parameter order), component c, draws stream SPARX_ARGUMENT_STREAM + 4k + c. The tick is left
// out, so a particle keeps its draw for life.
static const uint SPARX_ARGUMENT_STREAM = 0x80000000u;

float sparx_argument_random(SparxCtx ctx, uint stream)
{
    ctx.tick = 0u;
    return sparx_random(ctx, SPARX_ARGUMENT_STREAM + stream);
}

// A uniform integer between lo and hi, both included.
uint sparx_argument_between(SparxCtx ctx, uint stream, uint lo, uint hi)
{
    uint a = min(lo, hi);
    uint b = max(lo, hi);
    return min(b, a + uint(sparx_argument_random(ctx, stream) * float(b - a + 1u)));
}

int sparx_argument_between(SparxCtx ctx, uint stream, int lo, int hi)
{
    int a = min(lo, hi);
    int b = max(lo, hi);
    return min(b, a + int(sparx_argument_random(ctx, stream) * float(b - a + 1)));
}

// Pool access by byte address (`sparx_<name>_address`) through a bindless buffer pointer.
uint sparx_get_uint(uint* p, uint a) { return p[a >> 2u]; }
int sparx_get_int(uint* p, uint a) { return asint(p[a >> 2u]); }
float sparx_get_float(uint* p, uint a) { return asfloat(p[a >> 2u]); }
float2 sparx_get_float2(uint* p, uint a) { uint w = a >> 2u; return asfloat(uint2(p[w], p[w + 1u])); }
float3 sparx_get_float3(uint* p, uint a) { uint w = a >> 2u; return asfloat(uint3(p[w], p[w + 1u], p[w + 2u])); }
float4 sparx_get_float4(uint* p, uint a) { uint w = a >> 2u; return asfloat(uint4(p[w], p[w + 1u], p[w + 2u], p[w + 3u])); }
void sparx_set_uint(uint* p, uint a, uint v) { p[a >> 2u] = v; }
void sparx_set_int(uint* p, uint a, int v) { p[a >> 2u] = asuint(v); }
void sparx_set_float(uint* p, uint a, float v) { p[a >> 2u] = asuint(v); }
void sparx_set_float2(uint* p, uint a, float2 v) { uint w = a >> 2u; uint2 b = asuint(v); p[w] = b.x; p[w + 1u] = b.y; }
void sparx_set_float3(uint* p, uint a, float3 v) { uint w = a >> 2u; uint3 b = asuint(v); p[w] = b.x; p[w + 1u] = b.y; p[w + 2u] = b.z; }
void sparx_set_float4(uint* p, uint a, float4 v) { uint w = a >> 2u; uint4 b = asuint(v); p[w] = b.x; p[w + 1u] = b.y; p[w + 2u] = b.z; p[w + 3u] = b.w; }
