//! Projected decals (M21 21.18; Unreal's Decal component, Godot's `Decal` node): a box around the
//! entity projects a decal-domain material down the entity's -Y onto the surfaces it overlaps.
//! [`DecalProjector`] is the projection both renderers and the CPU oracle use; `decal.slang`
//! (`concordia-material`) mirrors it on the GPU.

use concordia_assets::AssetRef;
use concordia_core::math::{Mat4, Vec3};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// The longest side a decal box may have, in metres.
pub const MAX_DECAL_SIZE: f32 = 10_000.0;

/// `float4` rows per decal on the GPU ([`DecalProjector::rows`]).
pub const DECAL_ROWS: usize = 6;

/// A projected decal: a box of `size` metres centred on the entity, projecting `material` (a
/// decal-domain material) down the entity's -Y. U runs along +X and V along +Z.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Rendering", default, validate = Self::validate)]
#[serde(default, deny_unknown_fields)]
pub struct Decal {
    /// The decal material (`domain: Decal`).
    pub material: AssetRef,
    /// The box's size along the entity's X, Y (the projection depth) and Z, in metres.
    pub size: [f32; 3],
    /// Decals with a higher order draw over lower ones (ties: by entity).
    pub sort_order: i32,
    /// How much of the surface's base colour the decal replaces (0: only its other channels).
    #[reflect(range(min = 0.0, max = 1.0))]
    pub albedo_mix: f32,
    /// Linear tint of the base colour and emission, and opacity (alpha).
    #[reflect(widget = "color")]
    pub modulate: [f32; 4],
    /// Multiplies the material's emission.
    #[reflect(range(min = 0.0, max = 1000000.0))]
    pub emission_energy: f32,
    /// Fades surfaces facing away from the projection: none at 0, only nearly facing ones near 1.
    #[reflect(range(min = 0.0, max = 0.999))]
    pub normal_fade: f32,
    /// The top share of the box over which the decal fades in (0: no fade).
    #[reflect(range(min = 0.0, max = 1.0))]
    pub upper_fade: f32,
    /// The bottom share of the box over which the decal fades out (0: no fade).
    #[reflect(range(min = 0.0, max = 1.0))]
    pub lower_fade: f32,
    /// Fading out with the camera's distance (`None`: drawn at any distance).
    pub distance_fade: Option<DecalDistanceFade>,
    /// Reads its textures against a transparent border, so linearly filtered ones fade over half
    /// a texel at the box's sides (Godot's decals; off: hard sides, as Unreal's).
    pub filtered_edges: bool,
}

/// Fading a decal out with the camera's distance from its centre.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(default)]
#[serde(default, deny_unknown_fields)]
pub struct DecalDistanceFade {
    /// Where the fade starts, in metres.
    #[reflect(range(min = 0.0, max = 1000000.0))]
    pub begin: f32,
    /// Over how many metres it fades to nothing.
    #[reflect(range(min = 0.001, max = 1000000.0))]
    pub length: f32,
}

impl Default for DecalDistanceFade {
    fn default() -> Self {
        Self {
            begin: 40.0,
            length: 10.0,
        }
    }
}

impl Default for Decal {
    fn default() -> Self {
        Self {
            material: AssetRef::Builtin {
                kind: "material".into(),
                name: "decal".into(),
            },
            size: [2.0; 3],
            sort_order: 0,
            albedo_mix: 1.0,
            modulate: [1.0; 4],
            emission_energy: 1.0,
            normal_fade: 0.0,
            upper_fade: 0.3,
            lower_fade: 0.3,
            distance_fade: None,
            filtered_edges: false,
        }
    }
}

/// Opts a mesh out of every decal (Unreal's "Receives Decals" off).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Rendering", default)]
#[serde(deny_unknown_fields)]
pub struct NoDecals {}

impl Decal {
    /// Refuses values out of range, naming the field.
    pub fn validate(&self) -> Result<(), String> {
        let within = |v: f32, lo: f32, hi: f32| v.is_finite() && (lo..=hi).contains(&v);
        if !self.size.iter().all(|&s| s > 0.0 && s <= MAX_DECAL_SIZE) {
            return Err(format!(
                "decal size {:?} must be in (0, {MAX_DECAL_SIZE}] on every axis",
                self.size
            ));
        }
        let unit = [
            ("albedo_mix", self.albedo_mix, 1.0),
            ("normal_fade", self.normal_fade, 0.999),
            ("upper_fade", self.upper_fade, 1.0),
            ("lower_fade", self.lower_fade, 1.0),
        ];
        if let Some((name, v, hi)) = unit.into_iter().find(|&(_, v, hi)| !within(v, 0.0, hi)) {
            return Err(format!("decal {name} {v} must be in 0..={hi}"));
        }
        if !self.modulate.iter().all(|&m| within(m, 0.0, f32::MAX)) {
            return Err(format!("decal modulate {:?} must be ≥ 0", self.modulate));
        }
        if !within(self.emission_energy, 0.0, f32::MAX) {
            return Err(format!(
                "decal emission_energy {} must be ≥ 0",
                self.emission_energy
            ));
        }
        match self.distance_fade {
            Some(f)
                if !within(f.begin, 0.0, f32::MAX) || !(f.length > 0.0 && f.length.is_finite()) =>
            {
                Err(format!(
                    "decal distance_fade begin {} must be ≥ 0 and length {} > 0",
                    f.begin, f.length
                ))
            }
            _ => Ok(()),
        }
    }
}

/// A decal placed in the world: where its box is and how it fades, as every renderer projects it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DecalProjector {
    /// World → box space, where the box is [-0.5, 0.5]³.
    pub to_local: Mat4,
    /// The box's world centre.
    pub centre: Vec3,
    /// Unit world axes of the box: U (+X), the projection's up (+Y) and V (+Z).
    pub axes: [Vec3; 3],
    /// The radius of the sphere around `centre` holding the box.
    pub radius: f32,
    /// The decal's fades: normal, upper, lower, and distance (begin, length; length 0: none).
    pub fades: [f32; 5],
}

impl DecalProjector {
    /// The projector of `decal` on an entity at `world`; `None` for an invalid decal or a
    /// degenerate placement.
    pub fn new(world: Mat4, decal: &Decal) -> Option<Self> {
        decal.validate().ok()?;
        let placed = world * Mat4::from_scale(Vec3::from_array(decal.size));
        if !placed.is_finite() || placed.determinant().abs() <= f32::MIN_POSITIVE {
            return None;
        }
        let centre = placed.transform_point3(Vec3::ZERO);
        let radius = corners()
            .map(|c| placed.transform_point3(c).distance(centre))
            .into_iter()
            .fold(0.0, f32::max);
        let axis = |v: Vec3| world.transform_vector3(v).normalize_or_zero();
        let (begin, length) = decal
            .distance_fade
            .map_or((0.0, 0.0), |f| (f.begin, f.length));
        Some(Self {
            to_local: placed.inverse(),
            centre,
            axes: [axis(Vec3::X), axis(Vec3::Y), axis(Vec3::Z)],
            radius,
            fades: [
                decal.normal_fade,
                decal.upper_fade,
                decal.lower_fade,
                begin,
                length,
            ],
        })
    }

    /// `world` in box space, if inside the box.
    pub fn local(&self, world: Vec3) -> Option<Vec3> {
        let p = self.to_local.transform_point3(world);
        (p.abs().max_element() <= 0.5).then_some(p)
    }

    /// The decal's UV at box point `local`: U along +X, V along +Z, both 0..1.
    pub fn uv(local: Vec3) -> [f32; 2] {
        [local.x + 0.5, local.z + 0.5]
    }

    /// How much of the decal shows at box point `local` on a surface of unit normal `n`, seen by a
    /// camera at `eye`: the angle, height and distance fades multiplied.
    pub fn fade(&self, local: Vec3, n: Vec3, eye: Vec3) -> f32 {
        self.surface_fade(local, n) * self.distance_fade(eye)
    }

    /// The angle and height fades at box point `local` on unit normal `n`.
    pub fn surface_fade(&self, local: Vec3, n: Vec3) -> f32 {
        let [normal, upper, lower, ..] = self.fades;
        let angle = match normal > 0.0 {
            true => ((n.dot(self.axes[1]) - normal) / (1.0 - normal)).clamp(0.0, 1.0),
            false => 1.0,
        };
        let h = local.y + 0.5;
        let top = if upper > 0.0 {
            ((1.0 - h) / upper).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let bottom = if lower > 0.0 {
            (h / lower).clamp(0.0, 1.0)
        } else {
            1.0
        };
        angle * top * bottom
    }

    /// The distance fade for a camera at `eye` (1 without one).
    pub fn distance_fade(&self, eye: Vec3) -> f32 {
        let [.., begin, length] = self.fades;
        match length > 0.0 {
            true => 1.0 - ((eye.distance(self.centre) - begin) / length).clamp(0.0, 1.0),
            false => 1.0,
        }
    }

    /// The [`DECAL_ROWS`] rows `decal.slang` reads for `decal` seen from `eye`, whose material's
    /// rows start at `material_row`: world → box (3), modulate, (normal, upper, lower fade, albedo
    /// mix), (distance fade, emission energy, `material_row` as bits, 1 for filtered edges).
    pub fn rows(&self, decal: &Decal, eye: Vec3, material_row: u32) -> [[f32; 4]; DECAL_ROWS] {
        let m = self.to_local.transpose();
        let [normal, upper, lower, ..] = self.fades;
        [
            m.x_axis.to_array(),
            m.y_axis.to_array(),
            m.z_axis.to_array(),
            decal.modulate,
            [normal, upper, lower, decal.albedo_mix],
            [
                self.distance_fade(eye),
                decal.emission_energy,
                f32::from_bits(material_row),
                f32::from(u8::from(decal.filtered_edges)),
            ],
        ]
    }

    /// How much of a linearly filtered texture of `size` texels survives at decal UV `uv` when it
    /// is read against a transparent border (`Decal::filtered_edges`): bilinear weights of the
    /// full-size texture, fading over the half texel inside each side.
    pub fn edge_weight(uv: [f32; 2], size: [u32; 2]) -> f32 {
        let axis = |u: f32, n: u32| {
            let t = u * n.max(1) as f32;
            (t + 0.5).clamp(0.0, 1.0) * (n.max(1) as f32 - t + 0.5).clamp(0.0, 1.0)
        };
        axis(uv[0], size[0]) * axis(uv[1], size[1])
    }

    /// Tangent-space normal `tn` (a decal's normal map) in world space: U, the -V direction (the
    /// texture's up, as the renderer's derivative frames take it) and the projection's up.
    pub fn normal(&self, tn: Vec3) -> Vec3 {
        let [u, up, v] = self.axes;
        (u * tn.x - v * tn.y + up * tn.z).normalize_or(up)
    }
}

/// The unit box's corners.
fn corners() -> [Vec3; 8] {
    std::array::from_fn(|i| {
        let s = |bit: usize| if i & bit == 0 { -0.5 } else { 0.5 };
        Vec3::new(s(1), s(2), s(4))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_in_the_box_projects_to_its_uv_and_fades_at_the_edges() {
        let decal = Decal {
            size: [2.0, 1.0, 4.0],
            upper_fade: 0.5,
            lower_fade: 0.0,
            ..Decal::default()
        };
        let p =
            DecalProjector::new(Mat4::from_translation(Vec3::new(1.0, 0.0, 0.0)), &decal).unwrap();
        let local = p.local(Vec3::new(1.5, 0.0, -1.0)).unwrap();
        assert_eq!(DecalProjector::uv(local), [0.75, 0.25]);
        assert!(p.local(Vec3::new(2.1, 0.0, 0.0)).is_none());
        assert_eq!(p.fade(local, Vec3::Y, Vec3::ZERO), 1.0);
        let top = p.local(Vec3::new(1.0, 0.375, 0.0)).unwrap();
        assert!((p.fade(top, Vec3::Y, Vec3::ZERO) - 0.25).abs() < 1e-5);
        assert!((p.radius - (1.0f32 + 0.25 + 4.0).sqrt()).abs() < 1e-5);
    }

    #[test]
    fn angle_and_distance_fades_follow_their_settings() {
        let decal = Decal {
            normal_fade: 0.5,
            distance_fade: Some(DecalDistanceFade {
                begin: 10.0,
                length: 10.0,
            }),
            upper_fade: 0.0,
            lower_fade: 0.0,
            ..Decal::default()
        };
        let p = DecalProjector::new(Mat4::IDENTITY, &decal).unwrap();
        let facing = p.fade(Vec3::ZERO, Vec3::Y, Vec3::ZERO);
        assert_eq!(facing, 1.0);
        let tilted = Vec3::new(0.0, 0.75, (1.0f32 - 0.5625).sqrt());
        assert!((p.fade(Vec3::ZERO, tilted, Vec3::ZERO) - 0.5).abs() < 1e-5);
        assert_eq!(p.fade(Vec3::ZERO, Vec3::X, Vec3::ZERO), 0.0);
        assert!((p.fade(Vec3::ZERO, Vec3::Y, Vec3::new(0.0, 15.0, 0.0)) - 0.5).abs() < 1e-5);
    }

    #[test]
    fn filtered_edges_fade_over_the_half_texel_inside_each_side() {
        let w = |u: f32, v: f32| DecalProjector::edge_weight([u, v], [2, 2]);
        assert_eq!(w(0.5, 0.5), 1.0);
        assert_eq!(w(0.25, 0.75), 1.0, "texel centres are whole");
        assert!((w(0.0, 0.5) - 0.5).abs() < 1e-6, "the side is half");
        assert!((w(0.1, 0.5) - 0.7).abs() < 1e-6);
        assert!((w(1.0, 0.0) - 0.25).abs() < 1e-6, "a corner is a quarter");
        assert_eq!(DecalProjector::edge_weight([0.5, 0.5], [1, 1]), 1.0);
    }

    #[test]
    fn invalid_decals_have_no_projector() {
        let flat = Decal {
            size: [1.0, 0.0, 1.0],
            ..Decal::default()
        };
        assert!(flat.validate().is_err());
        assert!(DecalProjector::new(Mat4::IDENTITY, &flat).is_none());
        let fade = Decal {
            normal_fade: 1.0,
            ..Decal::default()
        };
        assert!(fade.validate().unwrap_err().contains("normal_fade"));
        assert!(DecalProjector::new(Mat4::ZERO, &Decal::default()).is_none());
    }
}
