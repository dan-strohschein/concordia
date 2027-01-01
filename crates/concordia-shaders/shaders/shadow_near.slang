// What a local light's shadows skip beside it (M7), shared by GI's shadow rays and the path tracer:
// `concordia_render_types::near_reach` in Rust.
module shadow_near;

// How far along the unit direction `l` from a light (either way along it) its shadows skip casters,
// as the shadow maps' near planes do: up to a plane |near| across a spot's `axis` when `near` is
// negative, else within a cube reaching `near` to each side.
public float near_reach(float near, float3 l, float3 axis) {
    float3 a = abs(l);
    float depth = near < 0.0 ? abs(dot(l, axis)) : max(a.x, max(a.y, a.z));
    return abs(near) / max(depth, 1e-4);
}
