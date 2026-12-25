//! `Decal` → an interchange `Decal` and a decal material made of its four textures (M21 21.18),
//! with filtered edges (M21 21.123: Godot filters decal textures against a transparent border).

use concordia_interchange::{IxComponent, IxDecal, IxId, ReportCategory};

use super::{boolean, float, int};
use crate::map::registry::NodeMapper;
use crate::map::value::srgb_to_linear;
use crate::map::view::{MappedNode, NodeView, Resolved};
use crate::res_path::ResPath;
use crate::text::GodotVariant;

/// Godot's default `cull_mask`: all 20 render layers.
const ALL_LAYERS: i64 = (1 << 20) - 1;

/// The texture properties, in `DecalTextures` order.
const TEXTURES: [&str; 4] = [
    "texture_albedo",
    "texture_normal",
    "texture_orm",
    "texture_emission",
];

/// A decal's textures (albedo, normal, ORM, emission), read into its material once every scene
/// is mapped.
#[derive(Debug, Clone, PartialEq)]
pub struct DecalTextures {
    /// The material's id (equal textures share one).
    pub id: IxId,
    /// Image files by slot.
    pub slots: [Option<ResPath>; 4],
}

impl DecalTextures {
    /// The interchange id of the material made of `slots`.
    fn id_of(slots: &[Option<ResPath>; 4]) -> IxId {
        let names: Vec<String> = slots
            .iter()
            .map(|s| s.as_ref().map(ToString::to_string).unwrap_or_default())
            .collect();
        IxId::new(format!("godot-decal:{}", names.join("|")))
    }
}

/// Maps `Decal`.
pub(crate) struct Decal;

impl NodeMapper for Decal {
    fn name(&self) -> &'static str {
        "decal"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let c = ReportCategory::Component;
        let slots = TEXTURES.map(|key| texture(node, out, key));
        let id = DecalTextures::id_of(&slots);
        let distance = boolean(node, out, c, "distance_fade_enabled", false).then(|| {
            [
                float(node, out, c, "distance_fade_begin", 40.0),
                float(node, out, c, "distance_fade_length", 10.0),
            ]
        });
        let mask = int(node, out, c, "cull_mask", ALL_LAYERS);
        let decal = IxDecal {
            size: size(node, out),
            material: Some(id.clone()),
            sort_order: 0,
            albedo_mix: float(node, out, c, "albedo_mix", 1.0) as f32,
            modulate: modulate(node, out),
            emission_energy: float(node, out, c, "emission_energy", 1.0) as f32,
            normal_fade: float(node, out, c, "normal_fade", 0.0) as f32,
            upper_fade: float(node, out, c, "upper_fade", 0.3) as f32,
            lower_fade: float(node, out, c, "lower_fade", 0.3) as f32,
            distance_fade: distance,
            cull_mask: (mask & ALL_LAYERS != ALL_LAYERS).then_some(mask as u32),
            // Godot reads decal textures against a transparent border (M21 21.123).
            filtered_edges: true,
        };
        out.components.push(IxComponent::Decal(decal));
        out.decals.push(DecalTextures { id, slots });
    }
}

/// The image file texture property `key` names (none when unset; anything else is rejected).
fn texture(node: &NodeView<'_>, out: &mut MappedNode, key: &str) -> Option<ResPath> {
    match node.resource(key) {
        Some(Resolved::External { path, .. }) => Some(path),
        Some(Resolved::Internal { resource, .. }) => {
            let why = format!(
                "{key} is an embedded {}, not an image file",
                resource.type_name
            );
            out.reject(ReportCategory::Material, key, why);
            None
        }
        None => None,
    }
}

/// `size` (default 2 × 2 × 2; fog volumes share it).
pub(super) fn size(node: &NodeView<'_>, out: &mut MappedNode) -> [f64; 3] {
    match node.get("size") {
        None => [2.0; 3],
        Some(GodotVariant::Vector3(s)) if s.iter().all(|v| v.is_finite()) => *s,
        Some(_) => {
            out.reject(
                ReportCategory::Component,
                "size",
                "size should be a finite Vector3; 2 × 2 × 2 is used",
            );
            [2.0; 3]
        }
    }
}

/// `modulate` (sRGB colour, linear alpha) as linear RGBA.
fn modulate(node: &NodeView<'_>, out: &mut MappedNode) -> [f32; 4] {
    match node.get("modulate") {
        None => [1.0; 4],
        Some(GodotVariant::Color([r, g, b, a])) if [r, g, b, a].iter().all(|c| c.is_finite()) => {
            let [r, g, b] = [r, g, b].map(|c| srgb_to_linear(*c) as f32);
            [r, g, b, *a as f32]
        }
        Some(_) => {
            out.reject(
                ReportCategory::Component,
                "modulate",
                "modulate should be a finite Color; white is used",
            );
            [1.0; 4]
        }
    }
}
