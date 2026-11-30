// Test kernel (M7 7.0d, `src/gi/photon/card_lookup_tests.rs`): `card_find_counted` at each point
// (rows: the point with its slack, the normal), written as (card, nodes visited).
import bindless;
import card_cache;

struct CheckPush { uint cards; uint instances; uint instance_count; uint normal; uint radiance; uint points; uint out; uint count; };

[shader("compute")]
[numthreads(64, 1, 1)]
void card_probe(uint3 id : SV_DispatchThreadID, uniform CheckPush push) {
    if (id.x >= push.count) return;
    float4* p = ((float4*)g_buffers.ptr[push.points]) + id.x * 2;
    CardTables t;
    t.cards = push.cards;
    t.instances = push.instances;
    t.instance_count = push.instance_count;
    t.normal = push.normal;
    t.radiance = push.radiance;
    int2 texel;
    uint visited;
    uint card = card_find_counted(t, p[0].xyz, p[1].xyz, p[0].w, texel, visited);
    ((uint2*)g_buffers.ptr[push.out])[id.x] = uint2(card, visited);
}
