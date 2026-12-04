//! `DirectionalLight3D`, `OmniLight3D` and `SpotLight3D` → a unitless (`godot-energy`) light.

use concordia_interchange::{
    IxComponent, IxLight, IxLightIntensity, IxLightKind, IxLightUnit, ReportCategory, Severity,
};

use super::{boolean, float};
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
        };
        out.components.push(IxComponent::Light(light));
    }
}

fn kind(node: &NodeView<'_>, out: &mut MappedNode) -> Option<IxLightKind> {
    let c = ReportCategory::Light;
    match node.type_name {
        "DirectionalLight3D" => Some(IxLightKind::Directional),
        "OmniLight3D" => Some(IxLightKind::Point {
            range: float(node, out, c, "omni_range", 5.0),
        }),
        "SpotLight3D" => {
            let angle = float(node, out, c, "spot_angle", 45.0);
            out.note(
                Severity::Approximated,
                c,
                "spot_angle",
                "spot_cone",
                "Godot's spot has no inner cone (its spot_angle_attenuation curve fades it); \
                 the inner angle is 0",
            );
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
