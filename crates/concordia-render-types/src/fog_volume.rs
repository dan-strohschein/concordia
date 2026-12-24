//! Fog volumes (M21 21.17; Godot's `FogVolume`, Unreal's local fog with a Volume-domain material):
//! a box or ellipsoid around the entity whose fog-domain material gives the medium at each point
//! inside. Their media join the world's `Fog` in the one froxel volume. [`FogVolumePlacement`] is
//! the placement both the renderer and its CPU checks use; `fog_volumes.slang` mirrors it.

use concordia_assets::AssetRef;
use concordia_core::math::{Mat4, Vec3};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// The longest side a fog volume may have, in metres.
pub const MAX_FOG_VOLUME_SIZE: f32 = 100_000.0;

/// `float4` rows per volume on the GPU ([`FogVolumePlacement::rows`]).
pub const FOG_VOLUME_ROWS: usize = 9;

/// The volume's shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum FogShape {
    /// A box of `size`.
    #[default]
    Box,
    /// An ellipsoid touching the box's faces (a sphere for equal sides).
    Ellipsoid,
}

/// A volume of fog: a `shape` of `size` metres centred on the entity (scaled by it) filled with
/// `material`'s medium (a fog-domain material), its density times `density`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Lighting", default, validate = Self::validate)]
#[serde(default, deny_unknown_fields)]
pub struct FogVolume {
    /// The fog material (`domain: Fog`).
    pub material: AssetRef,
    /// The shape.
    pub shape: FogShape,
    /// The size along the entity's X, Y and Z, in metres.
    pub size: [f32; 3],
    /// Multiplies the material's density (extinction per metre). Negative removes fog: it is
    /// subtracted from the world's fog and the other volumes, the sum clamped at zero (M21 21.86;
    /// Godot's `FogMaterial.density`).
    #[reflect(range(min = -1000.0, max = 1000.0))]
    pub density: f32,
    /// The share of the volume's smallest half-size over which density fades in from its
    /// surface (0: a hard edge).
    #[reflect(range(min = 0.0, max = 1.0))]
    pub edge_fade: f32,
}

impl Default for FogVolume {
    fn default() -> Self {
        Self {
            material: AssetRef::Builtin {
                kind: "material".into(),
                name: "fog".into(),
            },
            shape: FogShape::Box,
            size: [2.0; 3],
            density: 1.0,
            edge_fade: 0.1,
        }
    }
}

impl FogVolume {
    /// Refuses values out of range, naming the field.
    pub fn validate(&self) -> Result<(), String> {
        let within = |v: f32, lo: f32, hi: f32| v.is_finite() && (lo..=hi).contains(&v);
        if !self
            .size
            .iter()
            .all(|&s| s > 0.0 && s <= MAX_FOG_VOLUME_SIZE)
        {
            return Err(format!(
                "fog volume size {:?} must be in (0, {MAX_FOG_VOLUME_SIZE}] on every axis",
                self.size
            ));
        }
        if !within(self.density, -1000.0, 1000.0) {
            return Err(format!(
                "fog volume density {} must be in -1000..=1000",
                self.density
            ));
        }
        if !within(self.edge_fade, 0.0, 1.0) {
            return Err(format!(
                "fog volume edge_fade {} must be in 0..=1",
                self.edge_fade
            ));
        }
        Ok(())
    }
}

/// Where a point lies in a placed volume: what its material reads and how much of it shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FogVolumePoint {
    /// The point in the volume's own space, metres from its centre.
    pub object: Vec3,
    /// The point in the volume's box, 0..1 on each axis.
    pub uvw: Vec3,
    /// Signed distance to the volume's surface in metres (negative inside).
    pub sdf: f32,
    /// The edge fade's factor, 0..1.
    pub fade: f32,
}

/// A fog volume placed in the world, as every renderer evaluates it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FogVolumePlacement {
    /// The volume's world matrix without its scale (object space is metres).
    pub model: Mat4,
    /// World → object space.
    pub to_local: Mat4,
    /// The scaled size in metres.
    pub size: Vec3,
    /// The shape.
    pub shape: FogShape,
    /// The density multiplier.
    pub density: f32,
    /// The edge fade's share.
    pub edge_fade: f32,
}

impl FogVolumePlacement {
    /// The placement of `volume` on an entity at `world`; `None` for an invalid volume or a
    /// degenerate placement.
    pub fn new(world: Mat4, volume: &FogVolume) -> Option<Self> {
        volume.validate().ok()?;
        let (scale, rotation, translation) = world.to_scale_rotation_translation();
        let model = Mat4::from_rotation_translation(rotation, translation);
        let size = Vec3::from_array(volume.size) * scale.abs();
        let valid = model.is_finite() && size.is_finite() && size.min_element() > 0.0;
        valid.then(|| Self {
            model,
            to_local: model.inverse(),
            size,
            shape: volume.shape,
            density: volume.density,
            edge_fade: volume.edge_fade,
        })
    }

    /// The point `world` in the volume, if inside it.
    pub fn at(&self, world: Vec3) -> Option<FogVolumePoint> {
        let object = self.to_local.transform_point3(world);
        let sdf = self.sdf(object);
        (sdf <= 0.0).then(|| FogVolumePoint {
            object,
            uvw: object / self.size + Vec3::splat(0.5),
            sdf,
            fade: self.fade(sdf),
        })
    }

    /// What the volume's material reads at `world` (inside), seen from `camera` at `time`, and
    /// the edge fade there (`fog_volume_media`'s inputs).
    pub fn shader_in(
        &self,
        world: Vec3,
        camera: Vec3,
        time: f32,
    ) -> Option<(concordia_material_graph::FogIn, f32)> {
        let at = self.at(world)?;
        let input = concordia_material_graph::FogIn {
            world: world.to_array(),
            object: at.object.to_array(),
            model: self.model.to_cols_array_2d(),
            uvw: at.uvw.to_array(),
            size: self.size.to_array(),
            sdf: at.sdf,
            camera: camera.to_array(),
            time,
        };
        Some((input, at.fade))
    }

    /// Signed distance from object-space point `p` to the surface (`fog_volume_sdf`).
    pub fn sdf(&self, p: Vec3) -> f32 {
        let half = self.size * 0.5;
        match self.shape {
            FogShape::Box => {
                let q = p.abs() - half;
                q.max(Vec3::ZERO).length() + q.max_element().min(0.0)
            }
            FogShape::Ellipsoid => {
                let k0 = (p / half).length();
                let k1 = (p / (half * half)).length();
                match k1 > 0.0 {
                    true => k0 * (k0 - 1.0) / k1,
                    false => -half.min_element(),
                }
            }
        }
    }

    /// The edge fade at signed distance `sdf` (inside).
    pub fn fade(&self, sdf: f32) -> f32 {
        let width = self.edge_fade * self.size.min_element() * 0.5;
        match width > 0.0 {
            true => (-sdf / width).clamp(0.0, 1.0),
            false => 1.0,
        }
    }

    /// The world-space bounds of the volume's box (min, max).
    pub fn bounds(&self) -> (Vec3, Vec3) {
        let half = self.size * 0.5;
        let corners = (0..8).map(|i| {
            let s = Vec3::new(
                if i & 1 == 0 { -1.0 } else { 1.0 },
                if i & 2 == 0 { -1.0 } else { 1.0 },
                if i & 4 == 0 { -1.0 } else { 1.0 },
            );
            self.model.transform_point3(s * half)
        });
        corners.fold(
            (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
            |(lo, hi), c| (lo.min(c), hi.max(c)),
        )
    }

    /// The [`FOG_VOLUME_ROWS`] rows `fog_volumes.slang` reads: world → object (3 rows), (size,
    /// shape), (density, edge fade, 0, 0), then the model's four columns.
    pub fn rows(&self) -> [[f32; 4]; FOG_VOLUME_ROWS] {
        let m = self.to_local.transpose();
        let shape = match self.shape {
            FogShape::Box => 0.0,
            FogShape::Ellipsoid => 1.0,
        };
        let c = self.model.to_cols_array_2d();
        [
            m.x_axis.to_array(),
            m.y_axis.to_array(),
            m.z_axis.to_array(),
            self.size.extend(shape).to_array(),
            [self.density, self.edge_fade, 0.0, 0.0],
            c[0],
            c[1],
            c[2],
            c[3],
        ]
    }
}
