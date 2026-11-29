// The camera prepass as Photon's screen passes read it (M9 9.6a; the gathers and the debug views,
// `src/gi/photon/gather.rs`): the parameter rows' clip → world (0-3), eye (4), the prepass's and
// the target's sizes (5), the normals target (6.x) and, for lobes past the first, the prepass
// lobes target + 1 (12.x, 0: none; M9 9.7c).
module gi_screen;
import bindless;
import gi;

// The prepass lobes target's texel at full-resolution `full` (M9 9.7c; zeros without one, or for
// the first lobe, which needs none).
public float4 lobes_at(float4* p, uint2 full, uint lobe) {
    uint lobes = asuint(p[12]).x;
    if (lobe == 0 || lobes == 0) { return float4(0.0); }
    return g_textures.tex[lobes - 1].Load(int3(int2(full), 0));
}

// Lobe `lobe`'s normal and roughness from a prepass normals texel `nd` and its lobes texel `l`:
// the first closure's from `nd`; the second's from `l` (z = 1 + roughness, 0: no second closure);
// the haze lobe's roughness from |l.w| - 1, on the first closure's normal where l.w > 0 and the
// second's where it is negative (0: no haze). False where the pixel has no such lobe.
public bool lobe_of(float4 nd, float4 l, uint lobe, out float3 n, out float roughness) {
    n = gi_octa_decode(nd.xy);
    roughness = nd.z;
    if (lobe == 1) {
        if (l.z < 0.5) { return false; }
        n = gi_octa_decode(l.xy);
        roughness = l.z - 1.0;
    } else if (lobe == 2) {
        if (abs(l.w) < 0.5) { return false; }
        if (l.w < 0.0) { n = gi_octa_decode(l.xy); }
        roughness = abs(l.w) - 1.0;
    }
    return true;
}

// The prepass surface under target pixel `at` (its top-left full-resolution texel): its world
// position and first closure's normal (false where nothing was drawn).
public bool surface(float4* p, uint2 at, out float3 x, out float3 n) {
    float r;
    return surface_rough(p, at, 0, x, n, r);
}

// `surface` with lobe `lobe`'s normal and roughness (false also where the pixel lacks the lobe).
public bool surface_rough(float4* p, uint2 at, uint lobe, out float3 x, out float3 n, out float roughness) {
    uint4 sizes = asuint(p[5]);
    uint2 full = min(at * 2u, sizes.xy - 1u);
    float4 nd = g_textures.tex[asuint(p[6]).x].Load(int3(int2(full), 0));
    x = float3(0.0);
    n = float3(0.0, 1.0, 0.0);
    roughness = nd.z;
    if (nd.w < 0.5) { return false; }
    float2 ndc = float2((float(full.x) + 0.5) / float(sizes.x) * 2.0 - 1.0, 1.0 - (float(full.y) + 0.5) / float(sizes.y) * 2.0);
    float4 q = float4(ndc, 1.0, 1.0);
    float4 h = float4(dot(p[0], q), dot(p[1], q), dot(p[2], q), dot(p[3], q));
    float3 eye = p[4].xyz;
    x = eye + normalize(h.xyz / h.w - eye) * (nd.w - 1.0);
    return lobe_of(nd, lobes_at(p, full, lobe), lobe, n, roughness);
}
