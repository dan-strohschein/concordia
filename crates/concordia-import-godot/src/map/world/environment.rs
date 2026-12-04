//! `WorldEnvironment` (D6): fog → interchange fog, sky and ambient light → the sky's light;
//! glow, tonemapping, exposure, adjustments and screen-space effects wait for M16.

use std::collections::BTreeSet;

use concordia_interchange::{
    IxAsset, IxAssetKind, IxComponent, IxEnvironment, IxFog, IxId, IxSky, ReportCategory, Severity,
};

use super::res::Res;
use super::style::linear;
use crate::map::registry::NodeMapper;
use crate::map::value::file_id;
use crate::map::view::{MappedNode, NodeView};

const C: ReportCategory = ReportCategory::Environment;

/// `Environment` properties the mapper reads.
const READ: [&str; 16] = [
    "background_mode",
    "background_energy_multiplier",
    "sky",
    "ambient_light_source",
    "ambient_light_color",
    "ambient_light_energy",
    "fog_enabled",
    "fog_density",
    "fog_light_color",
    "fog_height",
    "fog_height_density",
    "volumetric_fog_enabled",
    "volumetric_fog_density",
    "volumetric_fog_albedo",
    "volumetric_fog_anisotropy",
    "background_color",
];

/// Post-processing the engine adds in M16 (by property prefix).
const POST: [&str; 8] = [
    "glow_",
    "tonemap_",
    "adjustment_",
    "ssao_",
    "ssil_",
    "ssr_",
    "sdfgi_",
    "exposure",
];

/// Maps `WorldEnvironment`.
pub(crate) struct WorldEnvironment;

impl NodeMapper for WorldEnvironment {
    fn name(&self) -> &'static str {
        "world_environment"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        if node.get("camera_attributes").is_some() {
            out.rejected.push("camera_attributes".to_owned());
            out.note(
                Severity::NeedsAgent,
                C,
                "camera_attributes",
                "camera_attributes",
                M16,
            );
        }
        let Some(env) = Res::of_node(node, "environment") else {
            out.reject(C, "environment", "the node has no Environment resource");
            return;
        };
        let read: BTreeSet<&str> = READ.into_iter().collect();
        env.keep_unread(&read, "environment", C, &judge, out);
        let mapped = IxEnvironment {
            fog: fog(&env, out),
            sky: sky(&env, out),
        };
        out.components.push(IxComponent::Environment(mapped));
    }
}

const M16: &str = "post-processing (glow, tonemapping, exposure, colour adjustments and \
                   screen-space effects) arrives with M16's post stack; the values are kept in \
                   provenance for it";

/// The severity of an `Environment` property no field takes.
fn judge(key: &str) -> (Severity, String) {
    match POST.iter().any(|p| key.starts_with(p)) {
        true => (Severity::NeedsAgent, M16.to_owned()),
        false => (
            Severity::Dropped,
            "the engine's environment has no equivalent setting".to_owned(),
        ),
    }
}

/// Volumetric fog when enabled, else Godot's depth fog as the nearest volumetric look.
fn fog(env: &Res<'_>, out: &mut MappedNode) -> Option<IxFog> {
    if env.boolean("volumetric_fog_enabled", false) {
        return Some(IxFog {
            density: env.float("volumetric_fog_density", 0.05).max(0.0),
            albedo: rgb(env.color("volumetric_fog_albedo", [1.0; 4])),
            anisotropy: env.float("volumetric_fog_anisotropy", 0.2).clamp(-0.9, 0.9),
            height_falloff: 0.0,
            base_height: 0.0,
        });
    }
    if !env.boolean("fog_enabled", false) {
        return None;
    }
    let falloff = env.float("fog_height_density", 0.0);
    if falloff != 0.0 {
        out.note(
            Severity::Approximated,
            C,
            "environment",
            "environment/fog_height_density",
            "Godot thickens fog below fog_height; the engine's fog thins exponentially above \
             base_height at this rate",
        );
    }
    Some(IxFog {
        density: env.float("fog_density", 0.01).max(0.0),
        albedo: rgb(env.color("fog_light_color", [0.518, 0.553, 0.608, 1.0])),
        anisotropy: 0.0,
        height_falloff: falloff.abs(),
        base_height: env.float("fog_height", 0.0),
    })
}

fn rgb(c: [f64; 4]) -> [f64; 3] {
    let l = linear(c);
    [l[0], l[1], l[2]]
}

/// The sky's light: a panorama when the background is a panorama sky, else the ambient colour.
fn sky(env: &Res<'_>, out: &mut MappedNode) -> Option<IxSky> {
    let background = env.int("background_mode", 0) == 2;
    if env.get("background_color").is_some() {
        out.note(
            Severity::Approximated,
            C,
            "environment",
            "environment/background_color",
            "the engine draws no flat background colour; the sky's light stands in",
        );
    }
    let panorama = env
        .sub("sky")
        .and_then(|s| s.sub("sky_material"))
        .and_then(|m| panorama(&m, out));
    match (panorama, env.int("ambient_light_source", 0)) {
        (Some((id, energy)), _) => Some(IxSky {
            panorama: Some(id),
            color: [1.0; 3],
            energy,
            background,
        }),
        (None, 1) => None,
        (None, _) => Some(IxSky {
            panorama: None,
            color: rgb(env.color("ambient_light_color", [0.0, 0.0, 0.0, 1.0])),
            energy: env.float("ambient_light_energy", 1.0).max(0.0),
            background,
        }),
    }
}

/// A `PanoramaSkyMaterial`'s image (registered as an asset) and energy.
fn panorama(material: &Res<'_>, out: &mut MappedNode) -> Option<(IxId, f64)> {
    if material.type_name != "PanoramaSkyMaterial" {
        out.note(
            Severity::Approximated,
            C,
            "environment",
            "environment/sky",
            format!(
                "{} has no engine sky; the ambient colour lights the scene",
                material.type_name
            ),
        );
        return None;
    }
    let path = material.external_path(material.get("panorama")?)?;
    let id = file_id(&path);
    out.assets.push(IxAsset {
        id: id.clone(),
        path: path.relative().to_owned(),
        kind: IxAssetKind::Image,
    });
    Some((id, material.float("energy_multiplier", 1.0).max(0.0)))
}
