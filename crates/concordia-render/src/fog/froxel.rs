//! The froxel grid's CPU model (M9 9.8a2): froxels split the view evenly across and down and by the
//! square of view depth in depth (fine near the camera), and the parameter block `fog.slang` and
//! `fog_volume.slang` read.

#[cfg(test)]
use concordia_core::math::Vec3;
use concordia_core::math::{Mat4, Vec4};
use concordia_render_types::Fog;

use super::FogSettings;

/// Rows of the parameter block.
pub(crate) const PARAM_ROWS: usize = 9;

/// The view depth (metres along the view axis) of depth coordinate `w` (0..=1).
pub fn depth_at(w: f32, max_distance: f32) -> f32 {
    max_distance * w * w
}

/// The depth coordinate (0..=1, clamped) of view depth `depth`.
pub fn depth_coord(depth: f32, max_distance: f32) -> f32 {
    (depth.max(0.0) / max_distance).sqrt().min(1.0)
}

/// How the volume's camera maps a froxel to the world.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct FroxelCamera {
    /// Camera → world (scale removed).
    pub(crate) world: Mat4,
    /// View-space x and y per unit NDC (per unit depth under perspective).
    pub(crate) scale: [f32; 2],
    /// Orthographic: rays are parallel along the view axis.
    pub(crate) ortho: bool,
}

impl FroxelCamera {
    /// The camera at `view` (world → view) with projection `proj`.
    pub(crate) fn new(view: &Mat4, proj: &Mat4, ortho: bool) -> Self {
        Self {
            world: view.inverse(),
            scale: [1.0 / proj.x_axis.x, 1.0 / proj.y_axis.y],
            ortho,
        }
    }

    /// The world point at NDC (x, y) and view depth `depth` (`fog_point` in `fog_volume.slang`).
    #[cfg(test)]
    pub(crate) fn point(&self, ndc: [f32; 2], depth: f32) -> Vec3 {
        let k = if self.ortho { 1.0 } else { depth };
        let view = Vec3::new(
            ndc[0] * self.scale[0] * k,
            ndc[1] * self.scale[1] * k,
            -depth,
        );
        self.world.transform_point3(view)
    }
}

/// The parameter block: grid and reach; camera rows; projection; medium; albedo; the volume's
/// scattering and integrated textures' bindless (3D) indices; then the lighting volume's (M9
/// 9.8b1: its three textures and the radiance cache table + 1, zeros without it).
pub(crate) fn param_rows(
    settings: &FogSettings,
    camera: &FroxelCamera,
    fog: &Fog,
    (textures, light): ([u32; 2], [u32; 4]),
) -> [[u32; 4]; PARAM_ROWS] {
    let f = |v: Vec4| v.to_array().map(f32::to_bits);
    let m = camera.world;
    let row = |r: usize| {
        f(Vec4::new(
            m.x_axis[r],
            m.y_axis[r],
            m.z_axis[r],
            m.w_axis[r],
        ))
    };
    let [x, y, z] = settings.grid;
    let [ar, ag, ab] = fog.albedo;
    [
        [x, y, z, settings.max_distance.to_bits()],
        row(0),
        row(1),
        row(2),
        f(Vec4::new(
            camera.scale[0],
            camera.scale[1],
            if camera.ortho { 1.0 } else { 0.0 },
            0.0,
        )),
        f(Vec4::new(
            fog.density,
            fog.height_falloff,
            fog.base_height,
            fog.anisotropy,
        )),
        f(Vec4::new(ar, ag, ab, 0.0)),
        [textures[0], textures[1], 0, 0],
        light,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn depth_coordinates_round_trip_and_are_fine_near_the_camera() {
        for d in [0.0, 0.01, 1.0, 37.5, 100.0] {
            let w = depth_coord(d, 100.0);
            assert!((depth_at(w, 100.0) - d).abs() < 1e-3 * d.max(1.0), "{d}");
        }
        assert_eq!(depth_coord(250.0, 100.0), 1.0, "clamped past the reach");
        let first = depth_at(1.0 / 64.0, 100.0);
        let last = depth_at(1.0, 100.0) - depth_at(63.0 / 64.0, 100.0);
        assert!(first < 0.03 && last > 3.0, "{first} {last}");
    }

    #[test]
    fn froxel_points_lie_on_the_pixels_view_rays() {
        let eye = Vec3::new(1.0, 2.0, 3.0);
        let view =
            Mat4::from_rotation_x(0.2) * Mat4::from_rotation_y(0.4) * Mat4::from_translation(-eye);
        let proj = concordia_render_types::Projection::Perspective {
            fov_y: 1.0,
            near: 0.1,
            far: 100.0,
        }
        .matrix(1.5)
        .unwrap();
        let cam = FroxelCamera::new(&view, &proj, false);
        let p = cam.point([0.3, -0.2], 5.0);
        let clip = proj * view * p.extend(1.0);
        assert!((clip.x / clip.w - 0.3).abs() < 1e-4 && (clip.y / clip.w + 0.2).abs() < 1e-4);
        assert!(
            ((view.transform_point3(p)).z + 5.0).abs() < 1e-4,
            "view depth 5"
        );
        assert!(
            (cam.point([0.3, -0.2], 0.0) - eye).length() < 1e-4,
            "rays start at the eye"
        );
    }
}
