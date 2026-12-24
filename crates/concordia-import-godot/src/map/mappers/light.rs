//! `DirectionalLight3D`, `OmniLight3D` and `SpotLight3D` → a unitless (`godot-energy`) light; a
//! directional light's angular size and shadow splits, blending and blur (M21 21.44).

use concordia_interchange::{
    IxComponent, IxLight, IxLightIntensity, IxLightKind, IxLightUnit, IxSunShadow, ReportCategory,
    Severity,
};

use super::{boolean, float, int};
use crate::map::registry::NodeMapper;
use crate::map::value::srgb_to_linear;
use crate::map::view::{MappedNode, NodeView};
use crate::text::GodotVariant;

/// The unitless scale light energy is reported in.
pub(crate) const GODOT_ENERGY: &str = "godot-energy";

/// Maps Godot's three light types.
pub(crate) struct Light;

impl NodeMapper for Light {
    fn name(&self) -> &'static str {
        "light"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let Some(kind) = kind(node, out) else {
            return;
        };
        let light = IxLight {
            kind,
            color: color(node, out),
            intensity: IxLightIntensity {
                value: float(node, out, ReportCategory::Light, "light_energy", 1.0),
                unit: IxLightUnit::Unitless {
                    source_pipeline: GODOT_ENERGY.to_owned(),
                },
            },
            shadows: boolean(node, out, ReportCategory::Light, "shadow_enabled", false),
            angular_radius: 0.0,
            shadow: None,
            falloff_exponent: falloff(node, out),
            angle_attenuation: (node.type_name == "SpotLight3D").then(|| {
                float(
                    node,
                    out,
                    ReportCategory::Light,
                    "spot_angle_attenuation",
                    1.0,
                )
            }),
            indirect_scale: float(
                node,
                out,
                ReportCategory::Light,
                "light_indirect_energy",
                1.0,
            ),
            // Godot's default 0.5 is the unscaled highlight.
            specular_scale: float(node, out, ReportCategory::Light, "light_specular", 0.5)
                / GODOT_SPECULAR,
            volumetric_scale: float(
                node,
                out,
                ReportCategory::Light,
                "light_volumetric_fog_energy",
                1.0,
            ),
        };
        let light = match light.kind {
            IxLightKind::Directional => IxLight {
                angular_radius: angular_radius(node, out),
                shadow: SHADOW_KEYS
                    .iter()
                    .any(|k| node.get(k).is_some())
                    .then(|| sun_shadow(node, out)),
                ..light
            },
            _ => light,
        };
        out.components.push(IxComponent::Light(light));
    }
}

/// The `light_specular` that gives a physical highlight (its default).
const GODOT_SPECULAR: f64 = 0.5;

/// `omni_attenuation` or `spot_attenuation` as the distance falloff power (M21 21.78), Godot's
/// default 1 (d^-1) when unwritten (M21 21.107).
fn falloff(node: &NodeView<'_>, out: &mut MappedNode) -> Option<f64> {
    let key = match node.type_name {
        "OmniLight3D" => "omni_attenuation",
        "SpotLight3D" => "spot_attenuation",
        _ => return None,
    };
    Some(float(
        node,
        out,
        ReportCategory::Light,
        key,
        GODOT_ATTENUATION,
    ))
}

/// Godot's `omni_attenuation` and `spot_attenuation` default.
const GODOT_ATTENUATION: f64 = 1.0;

/// Half of `light_angular_distance` (Godot's angular diameter in degrees), in radians.
fn angular_radius(node: &NodeView<'_>, out: &mut MappedNode) -> f64 {
    let degrees = float(
        node,
        out,
        ReportCategory::Light,
        "light_angular_distance",
        0.0,
    );
    (degrees.max(0.0) / 2.0).to_radians()
}

/// The sun's cascades: `directional_shadow_mode` (orthogonal, 2 or 4 splits), the split
/// fractions, `directional_shadow_blend_splits`, `directional_shadow_max_distance` and
/// `shadow_blur`.
fn sun_shadow(node: &NodeView<'_>, out: &mut MappedNode) -> IxSunShadow {
    let c = ReportCategory::Light;
    let cascades: u8 = match int(node, out, c, "directional_shadow_mode", 2) {
        0 => 1,
        1 => 2,
        _ => 4,
    };
    let splits = [
        ("directional_shadow_split_1", 0.1),
        ("directional_shadow_split_2", 0.2),
        ("directional_shadow_split_3", 0.5),
    ]
    .map(|(key, default)| float(node, out, c, key, default));
    let blend = boolean(node, out, c, "directional_shadow_blend_splits", false);
    IxSunShadow {
        cascades: Some(cascades),
        max_distance: Some(float(
            node,
            out,
            c,
            "directional_shadow_max_distance",
            100.0,
        )),
        split_fractions: Some(splits[..usize::from(cascades) - 1].to_vec()),
        distribution_exponent: None,
        transition: if blend { BLEND_FRACTION } else { 0.0 },
        softness: float(node, out, c, "shadow_blur", 1.0).max(0.0),
        depth_bias_scale: bias_scale(node, out, "shadow_bias", GODOT_SHADOW_BIAS),
        normal_bias_scale: bias_scale(node, out, "shadow_normal_bias", GODOT_NORMAL_BIAS),
    }
}

/// Light3D's `shadow_bias` and `shadow_normal_bias` defaults (Godot's class reference).
const GODOT_SHADOW_BIAS: f64 = 0.1;
const GODOT_NORMAL_BIAS: f64 = 2.0;

/// A written shadow bias as a multiplier on the engine's default (M21 21.111): each engine's
/// default is tuned free of acne for its own maps, so the source's ratio to its default carries.
fn bias_scale(node: &NodeView<'_>, out: &mut MappedNode, key: &str, default: f64) -> Option<f64> {
    node.get(key)?;
    let scale = (float(node, out, ReportCategory::Light, key, default) / default).max(0.0);
    out.note(
        Severity::Info,
        ReportCategory::Light,
        key,
        key,
        format!("{key} is {scale} × the engine's default bias, as it is × Godot's default"),
    );
    Some(scale)
}

/// The shadow properties of a `DirectionalLight3D`; with none set the engine's cascades apply.
const SHADOW_KEYS: [&str; 9] = [
    "directional_shadow_mode",
    "directional_shadow_split_1",
    "directional_shadow_split_2",
    "directional_shadow_split_3",
    "directional_shadow_blend_splits",
    "directional_shadow_max_distance",
    "shadow_blur",
    "shadow_bias",
    "shadow_normal_bias",
];

/// The fraction of each cascade blended into the next when Godot blends its splits.
const BLEND_FRACTION: f64 = 0.1;

fn kind(node: &NodeView<'_>, out: &mut MappedNode) -> Option<IxLightKind> {
    let c = ReportCategory::Light;
    match node.type_name {
        "DirectionalLight3D" => Some(IxLightKind::Directional),
        "OmniLight3D" => Some(IxLightKind::Point {
            range: float(node, out, c, "omni_range", 5.0),
        }),
        "SpotLight3D" => {
            // No inner cone: `spot_angle_attenuation` eases the whole cone (M21 21.99).
            let angle = float(node, out, c, "spot_angle", 45.0);
            Some(IxLightKind::Spot {
                range: float(node, out, c, "spot_range", 5.0),
                inner_angle: 0.0,
                outer_angle: angle.to_radians(),
            })
        }
        other => {
            out.note(
                Severity::Dropped,
                c,
                "",
                "light_type",
                format!("{other} is not a light type the light mapper knows"),
            );
            None
        }
    }
}

/// `light_color` (nonlinear sRGB) as linear.
fn color(node: &NodeView<'_>, out: &mut MappedNode) -> [f32; 3] {
    match node.get("light_color") {
        None => [1.0; 3],
        Some(GodotVariant::Color([r, g, b, _])) if [r, g, b].iter().all(|c| c.is_finite()) => {
            [*r, *g, *b].map(|c| srgb_to_linear(c) as f32)
        }
        Some(_) => {
            out.reject(
                ReportCategory::Light,
                "light_color",
                "light_color should be a finite Color; white is used",
            );
            [1.0; 3]
        }
    }
}
