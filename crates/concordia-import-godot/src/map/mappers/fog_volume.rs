//! `FogVolume` → an interchange `FogVolume` (M21 21.17): its box or ellipsoid and its material, a
//! `FogMaterial` (whose density and edge fade the volume takes) or a fog `ShaderMaterial`.

use concordia_interchange::{IxComponent, IxFogShape, IxFogVolume, ReportCategory, Severity};

use super::{int, material};
use crate::map::registry::NodeMapper;
use crate::map::view::{MappedNode, NodeView};
use crate::map::world::res::Res;

/// Godot's `RenderingServer.FogVolumeShape`.
const ELLIPSOID: i64 = 0;
const CONE: i64 = 1;
const CYLINDER: i64 = 2;
const BOX: i64 = 3;
const WORLD: i64 = 4;

/// Maps `FogVolume`.
pub(crate) struct FogVolume;

impl NodeMapper for FogVolume {
    fn name(&self) -> &'static str {
        "fog_volume"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let c = ReportCategory::Component;
        let shape = match int(node, out, c, "shape", BOX) {
            ELLIPSOID => IxFogShape::Ellipsoid,
            BOX => IxFogShape::Box,
            s @ (CONE | CYLINDER) => {
                let what = if s == CONE { "cone" } else { "cylinder" };
                out.note(
                    Severity::Approximated,
                    c,
                    "shape",
                    "shape",
                    format!("a {what} fog volume fills the ellipsoid in its box"),
                );
                IxFogShape::Ellipsoid
            }
            WORLD => {
                out.reject(
                    c,
                    "shape",
                    "a world-wide fog volume: give the world's Fog the material's look instead",
                );
                return;
            }
            other => {
                out.reject(c, "shape", format!("unknown fog volume shape {other}"));
                return;
            }
        };
        let (density, edge_fade) = Res::of_node(node, "material")
            .filter(|m| m.type_name == "FogMaterial")
            .map_or((1.0, 0.0), |m| fog_material(&m, out));
        let volume = IxFogVolume {
            shape,
            size: super::decal::size(node, out),
            material: material(node, out, "material"),
            density,
            edge_fade,
        };
        out.components.push(IxComponent::FogVolume(volume));
    }
}

/// A `FogMaterial`'s density and edge fade (the volume's in the engine), with what is left out.
fn fog_material(m: &Res<'_>, out: &mut MappedNode) -> (f64, f64) {
    let c = ReportCategory::Material;
    let density = m.float("density", 1.0);
    if density < 0.0 {
        out.note(
            Severity::Approximated,
            c,
            "material",
            "material/density",
            "a negative density (fog removed) is clamped to 0",
        );
    }
    if m.float("height_falloff", 0.0) != 0.0 {
        out.note(
            Severity::NeedsAgent,
            c,
            "material",
            "material/height_falloff",
            "the fog material's height falloff isn't kept; write it as a fog shader over \
             WORLD_POSITION",
        );
    }
    if m.get("density_texture").is_some() {
        out.note(
            Severity::NeedsAgent,
            c,
            "material",
            "material/density_texture",
            "the density texture isn't kept; write it as a fog shader sampling it at UVW",
        );
    }
    (density.max(0.0), m.float("edge_fade", 0.1).clamp(0.0, 1.0))
}
