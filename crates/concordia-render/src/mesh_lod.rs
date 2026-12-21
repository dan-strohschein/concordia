//! Which level of detail a mesh draws in a view (M21 21.89, ADR-0525).

use concordia_core::math::Mat4;
use concordia_render_types::LodView;

use crate::gpu::GpuMesh;

/// The level `mesh`, placed by `world`, draws in `view` with `bias` (0: in full).
pub(crate) fn pick(view: &LodView, mesh: &GpuMesh, world: Mat4, bias: f32) -> usize {
    let levels = mesh.lod_errors();
    if levels.is_empty() {
        return 0;
    }
    let bounds = crate::shadow_pass::world_bounds(std::iter::once((mesh.aabb, world)));
    view.pick(
        levels.iter().map(|l| l.error),
        bounds,
        max_scale(world),
        bias,
    )
}

/// The largest axis scale of `world` (object-space error to world units).
fn max_scale(world: Mat4) -> f32 {
    [world.x_axis, world.y_axis, world.z_axis]
        .iter()
        .map(|c| c.truncate().length())
        .fold(0.0, f32::max)
}
