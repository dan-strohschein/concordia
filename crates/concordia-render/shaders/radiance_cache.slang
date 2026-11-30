// Photon's world-space radiance cache (M9 9.6c; `src/gi/photon/radiance_cache.rs`): cascades of
// M4's probe volumes, finest first, around the camera. A gather ray that would reach a point the
// cache covers stops there, and the light arriving along it is the probes' irradiance facing the
// ray / π. Table rows: (cascades, reach, 0, 0), then each cascade's parameter block index.
module radiance_cache;
import bindless;
import gi;

public static const uint CACHE_MAX_CASCADES = 4;

public uint cache_cascades(uint table) { return min(((uint4*)g_buffers.ptr[table])[0].x, CACHE_MAX_CASCADES); }

// How far a gather ray goes before it ends in the cache.
public float cache_reach(uint table) { return asfloat(((uint4*)g_buffers.ptr[table])[0].y); }

GiVolume cascade(uint table, uint k) { return gi_volume(((uint4*)g_buffers.ptr[table])[1 + k].x); }

// Cascade `v`'s weight at `p`: 1 from one and a half cells inside its faces, 0 within half a
// cell of them (probes there have no neighbours outside to interpolate with).
float cascade_weight(GiVolume v, float3 p) {
    float3 rel = (p - v.origin) / v.spacing;
    float3 edge = min(rel, float3(v.counts) - 1.0 - rel);
    return saturate(min(edge.x, min(edge.y, edge.z)) - 0.5);
}

// Whether the cache holds light at `p`.
public bool cache_covers(uint table, float3 p) {
    for (uint k = 0; k < cache_cascades(table); k++) {
        if (cascade_weight(cascade(table, k), p) > 0.0) { return true; }
    }
    return false;
}

// The irradiance (physical) at `p` facing `n`, `to_eye` toward the viewer: finer cascades first,
// each blended into the next coarser one across its outer cell. `share[k]` is how much of it
// cascade `k` gives (all 0 where the cache doesn't cover `p`; the `radiance_cache` view, M9 9.9c).
public float3 cache_irradiance(uint table, float3 p, float3 n, float3 to_eye, out float4 share) {
    float3 sum = float3(0.0);
    float left = 1.0;
    share = float4(0.0);
    for (uint k = 0; k < cache_cascades(table) && left > 0.0; k++) {
        GiVolume v = cascade(table, k);
        float w = cascade_weight(v, p) * left;
        if (w <= 0.0) { continue; }
        sum += w * gi_irradiance(v, p, n, to_eye);
        share[k] = w;
        left -= w;
    }
    if (left >= 1.0) { return float3(0.0); }
    share /= 1.0 - left;
    return sum / (1.0 - left);
}

// The radiance arriving at `p` from direction `d` (physical): the irradiance facing the ray / π.
public float3 cache_radiance(uint table, float3 p, float3 d) {
    float4 share;
    return cache_irradiance(table, p, d, -d, share) / 3.14159265;
}
