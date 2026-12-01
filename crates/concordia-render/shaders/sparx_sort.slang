// Sparx's per-emitter sort (M11 11.8, ADR-0241 item 4): every instance slice's alive particles
// ordered back to front by (quantized view depth, `Id`) with Batcher's bitonic network, all
// slices of a pool in each dispatch. Slice `s` sorts its own `padded` entries (a power of two at
// least `capacity`) at `s * padded`; entries past the slice's alive count get the largest key and
// sort last. Keys are unique within a slice (ids are), so the order is the same on every run.
import bindless;
import sparx_sim;

struct SparxSortPush
{
    uint attributes; // the pool's attribute regions
    uint counters; // SPARX_COUNTER_WORDS per slice
    uint alive; // the current alive lists
    uint instances; // per slice: its world matrix (4 float4 columns)
    uint keys; // 2 words per entry
    uint values; // the sorted slots, `padded` per slice
    uint capacity;
    uint padded;
    uint pool_words; // words of one slice's attribute region
    uint position; // word offset of `position` in a slice's region (Float3: 4 words a slot)
    uint id; // word offset of `id` (1 word a slot)
    uint slices;
    uint k; // the network's stage (sparx_sort_step)
    uint j; // and its distance
    float eye_x;
    float eye_y;
    float eye_z;
    float forward_x;
    float forward_y;
    float forward_z;
};

static const uint SPARX_SORT_LAST = 0xffffffffu;

float4 sparx_column(uint4* m, uint c) { return asfloat(m[c]); }

// `sparx_sort_keys`: one thread per entry; a listed particle's key is (bits of the largest depth
// minus its view depth, its id), so ascending keys run back to front, ties by id.
[shader("compute")]
[numthreads(64, 1, 1)]
void sparx_sort_keys(uint3 tid : SV_DispatchThreadID, uniform SparxSortPush push)
{
    uint t = sparx_thread(tid);
    if (t >= push.slices * push.padded)
    {
        return;
    }
    uint s = t / push.padded;
    uint i = t - s * push.padded;
    uint* counters = sparx_buffer(push.counters);
    uint* keys = sparx_buffer(push.keys);
    uint* values = sparx_buffer(push.values);
    if (i >= counters[s * SPARX_COUNTER_WORDS + SPARX_ALIVE] || i >= push.capacity)
    {
        keys[t * 2u] = SPARX_SORT_LAST;
        keys[t * 2u + 1u] = SPARX_SORT_LAST;
        values[t] = SPARX_SORT_LAST;
        return;
    }
    uint slot = sparx_buffer(push.alive)[s * push.capacity + i];
    uint* pool = sparx_buffer(push.attributes) + s * push.pool_words;
    float3 p = asfloat(uint3(pool[push.position + slot * 4u], pool[push.position + slot * 4u + 1u], pool[push.position + slot * 4u + 2u]));
    uint4* m = ((uint4*)g_buffers.ptr[push.instances]) + s * 4u;
    float3 world = (sparx_column(m, 0) * p.x + sparx_column(m, 1) * p.y + sparx_column(m, 2) * p.z + sparx_column(m, 3)).xyz;
    float depth = dot(world - float3(push.eye_x, push.eye_y, push.eye_z), float3(push.forward_x, push.forward_y, push.forward_z));
    keys[t * 2u] = 0x7f800000u - asuint(clamp(depth, 0.0, 3.0e38));
    keys[t * 2u + 1u] = pool[push.id + slot];
    values[t] = slot;
}

bool sparx_key_less(uint2 a, uint2 b) { return a.x < b.x || (a.x == b.x && a.y < b.y); }

// `sparx_sort_step`: one compare-exchange of stage `k`, distance `j` per entry pair (the lower
// index of each pair does it), ascending where bit `k` of the index is clear.
[shader("compute")]
[numthreads(64, 1, 1)]
void sparx_sort_step(uint3 tid : SV_DispatchThreadID, uniform SparxSortPush push)
{
    uint t = sparx_thread(tid);
    if (t >= push.slices * push.padded)
    {
        return;
    }
    uint s = t / push.padded;
    uint i = t - s * push.padded;
    uint l = i ^ push.j;
    if (l <= i)
    {
        return;
    }
    uint a = s * push.padded + i;
    uint b = s * push.padded + l;
    uint* keys = sparx_buffer(push.keys);
    uint* values = sparx_buffer(push.values);
    uint2 ka = uint2(keys[a * 2u], keys[a * 2u + 1u]);
    uint2 kb = uint2(keys[b * 2u], keys[b * 2u + 1u]);
    bool ascending = (i & push.k) == 0u;
    if (sparx_key_less(kb, ka) == ascending)
    {
        keys[a * 2u] = kb.x;
        keys[a * 2u + 1u] = kb.y;
        keys[b * 2u] = ka.x;
        keys[b * 2u + 1u] = ka.y;
        uint v = values[a];
        values[a] = values[b];
        values[b] = v;
    }
}

// `sparx_mesh_args` (M11 11.8.3), one thread per slice: a mesh particle pool's indexed indirect
// draw arguments from the finalized sprite arguments: the mesh's index count, the slice's drawn
// count (0 when hidden), first index 0, vertex offset 0, first instance `slice * capacity`.
struct SparxMeshArgsPush { uint draws; uint out; uint slices; uint indices; uint capacity; };

[shader("compute")]
[numthreads(64, 1, 1)]
void sparx_mesh_args(uint3 tid : SV_DispatchThreadID, uniform SparxMeshArgsPush push)
{
    uint s = sparx_thread(tid);
    if (s >= push.slices)
    {
        return;
    }
    uint* draws = sparx_buffer(push.draws);
    uint* out = sparx_buffer(push.out);
    out[s * 5u] = push.indices;
    out[s * 5u + 1u] = draws[s * 4u + 1u];
    out[s * 5u + 2u] = 0u;
    out[s * 5u + 3u] = 0u;
    out[s * 5u + 4u] = s * push.capacity;
}
