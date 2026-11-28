// Euclidean remainders for toroidal addressing (M8 8.12b): `wrap(a, n)` is in [0, n) for any `a`
// and `n > 0`, like Rust's `rem_euclid`. Only unsigned remainders are taken: NVIDIA's driver (580)
// computes `OpSRem` with a negative dividend as if it were unsigned, so `((a % n) + n) % n` breaks
// there. Use this, never `%` on a signed value that can be negative.
module wrap;

public int wrap(int a, int n) {
    uint m = uint(n);
    // -(a + 1) can't overflow, and a = -1 - k wraps to n - 1 - (k mod n).
    return a >= 0 ? int(uint(a) % m) : int(m - 1u - uint(-(a + 1)) % m);
}
public int2 wrap(int2 a, int2 n) { return int2(wrap(a.x, n.x), wrap(a.y, n.y)); }
public int3 wrap(int3 a, int3 n) { return int3(wrap(a.x, n.x), wrap(a.y, n.y), wrap(a.z, n.z)); }
