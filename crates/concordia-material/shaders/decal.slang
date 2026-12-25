// Projected decals (M21 21.18, ADR-0441 7): the GPU mirror of `concordia_render_types::
// DecalProjector` and `concordia_material::decal`, shared by the renderer's forward pass and the
// GPU path tracer. A decal is DECAL_ROWS float4 rows (`DecalProjector::rows`): world → box rows
// (3), modulate, (normal, upper, lower fade, albedo mix), (distance fade, emission energy, the
// material's first row as bits, 1 for filtered edges).
import material;

static const uint DECAL_ROWS = 6;
static const uint DECAL_NO_TEXTURE = 0xffffffff;
// Which channels a decal material writes besides base colour and emission (its textures).
static const uint DECAL_NORMAL = 1;
static const uint DECAL_ORM = 2;
static const uint DECAL_OCCLUSION = 4;
// A texture index read nearest (`rows::TEXTURE_NEAREST`).
static const uint DECAL_TEXTURE_NEAREST = 0x80000000u;

// A decal's texture reads, and each texture's size in texels (M21 21.123: filtered edges).
interface IDecalTexels : ITexels { float2 texels_of(uint tex); };

// What a decal puts on a surface at one point: its slab with its textures applied and tinted, its
// normal in world space and the channels it writes.
struct DecalLayer { float3 base; float alpha; float3 emissive; float roughness; float metallic; float occlusion; float3 normal; uint channels; };

// `world` in decal `d`'s box space; false outside the box.
bool decal_local(float4* d, float3 world, out float3 local) {
    float4 p = float4(world, 1.0);
    local = float3(dot(d[0], p), dot(d[1], p), dot(d[2], p));
    return all(abs(local) <= 0.5);
}

// `DecalProjector::uv`: U along +X, V along +Z.
float2 decal_uv(float3 local) { return local.xz + 0.5; }

// The box's unit axes (U, up, V): its world → box rows, normalized.
float3 decal_axis(float4* d, uint k) { return normalize(d[k].xyz); }

// `DecalProjector::fade` at box point `local` on unit normal `n`, with the distance fade the CPU
// computed for this frame's camera.
float decal_fade(float4* d, float3 local, float3 n) {
    float4 f = d[4];
    float angle = f.x > 0.0 ? saturate((dot(n, decal_axis(d, 1)) - f.x) / (1.0 - f.x)) : 1.0;
    float h = local.y + 0.5;
    float top = f.y > 0.0 ? saturate((1.0 - h) / f.y) : 1.0;
    float bottom = f.z > 0.0 ? saturate(h / f.z) : 1.0;
    return angle * top * bottom * d[5].x;
}

// Texture `tex` (or `fallback` without one) of the decal material at `rows`, read at `p`.
float4 decal_tex<T : ITexels>(T texels, uint4* rows, uint tex, uint entry, Projection pr, UvPoint p, float4 fallback) {
    if (tex == DECAL_NO_TEXTURE) { return fallback; }
    return read_slot(texels, tex, slot_uv(rows, entry), pr, p);
}

// `DecalProjector::edge_weight`: how much of a linearly filtered texture of `size` texels survives
// at decal UV `uv` read against a transparent border.
float decal_edge_weight(float2 uv, float2 size) {
    float2 n = max(size, float2(1.0));
    float2 t = uv * n;
    float2 w = saturate(t + 0.5) * saturate(n - t + 0.5);
    return w.x * w.y;
}

// The edge weight of slot texture `tex` at `uv` when decal `d` filters its edges (1 otherwise,
// without a texture, or read nearest: a nearest read never reaches the border).
float decal_edge<T : IDecalTexels>(T texels, float4* d, uint tex, float2 uv) {
    if (d[5].w == 0.0 || tex == DECAL_NO_TEXTURE || (tex & DECAL_TEXTURE_NEAREST) != 0) { return 1.0; }
    return decal_edge_weight(uv, texels.texels_of(tex));
}

// Decal `d`'s layer at box point `local` (`DecalLayer::of`): its material's first slab at the
// decal's UV, base colour and emission tinted by the decal, its normal map in the box's frame.
DecalLayer decal_layer<T : IDecalTexels>(T texels, uint4* rows, float4* d, float3 local, float3 world, float3 n) {
    uint4* r = rows + 1 + rows[0].y;
    Closure c = closure_factors(r, 0);
    Projection pr = projection_of(r);
    float2 uv = decal_uv(local);
    UvPoint p = flat_point(uv, world, n);
    float4 one = float4(1.0);
    apply_texels(c, decal_tex(texels, rows, r[7].x, r[8].x, pr, p, one), decal_tex(texels, rows, r[6].w, r[9].x, pr, p, one), decal_tex(texels, rows, r[7].y, r[8].y, pr, p, one));
    float4 tint = d[3];
    // Filtered edges: the border's transparent black darkens and thins the base colour and
    // emission (normals, ORM and occlusion blend by the thinned coverage).
    float edge = decal_edge(texels, d, r[7].x, uv);
    DecalLayer l;
    l.base = c.base * tint.rgb * edge;
    l.alpha = c.alpha * tint.a * edge;
    l.emissive = c.emissive * tint.rgb * d[5].y * decal_edge(texels, d, r[6].w, uv);
    l.roughness = c.roughness;
    l.metallic = c.metallic;
    l.occlusion = lerp(1.0, decal_tex(texels, rows, r[7].w, r[8].w, pr, p, one).r, asfloat(r[3].z));
    l.channels = (r[7].z != DECAL_NO_TEXTURE ? DECAL_NORMAL : 0) | (r[7].y != DECAL_NO_TEXTURE ? DECAL_ORM : 0)
               | (r[7].w != DECAL_NO_TEXTURE ? DECAL_OCCLUSION : 0);
    float3 tn = decal_tex(texels, rows, r[7].z, r[8].z, pr, p, float4(0.5, 0.5, 1.0, 1.0)).xyz * 2.0 - 1.0;
    tn.xy *= asfloat(r[3].y);
    float3 up = decal_axis(d, 1);
    float3 m = decal_axis(d, 0) * tn.x - decal_axis(d, 2) * tn.y + up * tn.z;
    l.normal = dot(m, m) > 1e-12 ? normalize(m) : up;
    return l;
}

// Layer `l` over closure `c` (factors, before `finish_closure`) and its normal `n` at `weight`
// (`MaterialProgram::decaled`, `decal_normal`): base colour by the albedo mix, the written channels
// blended, occlusion multiplied, emission added.
void decal_apply(inout Closure c, inout float3 n, DecalLayer l, float weight, float albedo_mix) {
    float w = saturate(weight * l.alpha);
    c.base = lerp(c.base, l.base, w * albedo_mix);
    if ((l.channels & DECAL_ORM) != 0) {
        c.roughness = lerp(c.roughness, l.roughness, w);
        c.metallic = lerp(c.metallic, l.metallic, w);
    }
    if ((l.channels & DECAL_OCCLUSION) != 0) { c.occlusion *= lerp(1.0, l.occlusion, w); }
    if ((l.channels & DECAL_NORMAL) != 0) {
        float3 m = lerp(n, l.normal, w);
        n = dot(m, m) > 1e-12 ? normalize(m) : n;
    }
    c.emissive += l.emissive * w;
}
