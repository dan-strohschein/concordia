// Test kernel (M8 8.12b, `wrap_check.rs`): `wrap` over values the compiler can't fold. Thread i
// writes wrap(a, n) for a = i - count / 2 and n = 1 + i % 13, then the int3 form for
// (a, a - 7, a + 5) and n = (12, 6, 6).
import bindless;
import wrap;

struct WrapPush { uint out; uint count; };

[shader("compute")]
[numthreads(64, 1, 1)]
void wrap_check(uint3 id : SV_DispatchThreadID, uniform WrapPush push) {
    if (id.x >= push.count) return;
    int a = int(id.x) - int(push.count / 2);
    int n = 1 + int(id.x % 13u);
    int3 v = wrap(int3(a, a - 7, a + 5), int3(12, 6, 6));
    uint* out = g_buffers.ptr[push.out];
    out[id.x * 4] = asuint(wrap(a, n));
    out[id.x * 4 + 1] = asuint(v.x);
    out[id.x * 4 + 2] = asuint(v.y);
    out[id.x * 4 + 3] = asuint(v.z);
}
