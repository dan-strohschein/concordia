//! Debug layers: world-space lines and triangles a module draws for a named layer (e.g. the
//! navmesh), which the renderer projects over a view like the other overlays.

use concordia_core::math::Vec3;

/// A layer's geometry for one world.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DebugGeometry {
    /// Line segments.
    pub lines: Vec<DebugLine>,
    /// Filled triangles.
    pub triangles: Vec<DebugTriangle>,
}

/// A segment in world space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DebugLine {
    /// One end.
    pub from: Vec3,
    /// The other end.
    pub to: Vec3,
    /// Linear RGBA.
    pub color: [f32; 4],
}

/// A filled triangle in world space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DebugTriangle {
    /// Its corners.
    pub points: [Vec3; 3],
    /// Linear RGBA.
    pub color: [f32; 4],
}

impl DebugGeometry {
    /// Adds a segment from `from` to `to`.
    pub fn line(&mut self, from: Vec3, to: Vec3, color: [f32; 4]) {
        self.lines.push(DebugLine { from, to, color });
    }

    /// Adds a circle of `radius` around `centre` in the plane of the unit axes `u` and `v`, as
    /// `segments` joined segments (none for 0).
    pub fn circle(
        &mut self,
        centre: Vec3,
        u: Vec3,
        v: Vec3,
        radius: f32,
        segments: usize,
        color: [f32; 4],
    ) {
        let point = |k: usize| {
            let angle = std::f32::consts::TAU * k as f32 / segments as f32;
            centre + (u * angle.cos() + v * angle.sin()) * radius
        };
        for k in 0..segments {
            self.line(point(k), point(k + 1), color);
        }
    }
}
