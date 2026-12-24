//! `WorldEnvironment` (D6): volumetric fog → interchange fog, fog → height fog (M21 21.44), the
//! background and sky → the sky's light and background, ambient light → ambient light (M21
//! 21.44); glow, tonemapping, adjustments and camera attributes → post-processing (M16 16.7c,
//! `post`).

use std::collections::BTreeSet;

use concordia_interchange::{
    IxAmbient, IxAmbientSource, IxAssetKind, IxComponent, IxEnvironment, IxFog, IxHeightFog, IxId,
    IxSky, ReportCategory, Severity,
};

use super::post;
use super::res::Res;
use super::style::linear;
use crate::map::registry::NodeMapper;
use crate::map::value::{file_asset, file_id};
use crate::map::view::{MappedNode, NodeView};

const C: ReportCategory = ReportCategory::Environment;

/// `Environment` properties the mapper reads.
const READ: [&str; 30] = [
    "background_mode",
    "background_energy_multiplier",
    "background_color",
    "sky",
    "ambient_light_source",
    "ambient_light_color",
    "ambient_light_energy",
    "ambient_light_sky_contribution",
    "fog_enabled",
    "fog_mode",
    "fog_density",
    "fog_light_color",
    "fog_light_energy",
    "fog_sun_scatter",
    "fog_sky_affect",
    "fog_height",
    "fog_height_density",
    "fog_depth_begin",
    "fog_depth_end",
    "fog_depth_curve",
    "volumetric_fog_enabled",
    "volumetric_fog_density",
    "volumetric_fog_albedo",
    "volumetric_fog_anisotropy",
    "reflected_light_source",
    "fog_aerial_perspective",
    "volumetric_fog_length",
    "volumetric_fog_emission",
    "volumetric_fog_sky_affect",
    "volumetric_fog_ambient_inject",
];

/// Of [`READ`], those mapped only approximately or not at all, with why.
const APPROXIMATED: [(&str, &str); 2] = [
    (
        "reflected_light_source",
        "reflections always come from the sky; the ambient light's tint and intensity scale them",
    ),
    (
        "volumetric_fog_emission",
        "the global volumetric fog has no emission; a fog volume's material can emit",
    ),
];

/// Maps `WorldEnvironment`.
pub(crate) struct WorldEnvironment;

impl NodeMapper for WorldEnvironment {
    fn name(&self) -> &'static str {
        "world_environment"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let Some(env) = Res::of_node(node, "environment") else {
            out.reject(C, "environment", "the node has no Environment resource");
            return;
        };
        let mut settings = post::environment(&env, out);
        let mut read: BTreeSet<&str> = READ.into_iter().collect();
        read.extend(settings.read.iter().copied());
        env.keep_unread(&read, "environment", C, &judge, out);
        if let Some(attr) = Res::of_node(node, "camera_attributes") {
            post::attributes(&attr, &mut settings.post, out);
        }
        approximations(&env, out);
        let mapped = IxEnvironment {
            fog: volumetric(&env),
            sky: sky(&env, out),
            post: Some(settings.post),
            post_priority: 0.0,
            ambient: ambient(&env),
            height_fog: height_fog(&env),
        };
        out.components.push(IxComponent::Environment(mapped));
    }
}

/// The severity of an `Environment` property no field takes.
fn judge(key: &str) -> (Severity, String) {
    post::judge(key).unwrap_or_else(|| {
        (
            Severity::Dropped,
            "the engine's environment has no equivalent setting".to_owned(),
        )
    })
}

/// The properties mapped approximately, noted where set.
fn approximations(env: &Res<'_>, out: &mut MappedNode) {
    for (key, why) in APPROXIMATED {
        if env.get(key).is_some() {
            out.note(
                Severity::Approximated,
                C,
                "environment",
                &format!("environment/{key}"),
                why,
            );
        }
    }
}

/// Volumetric fog when enabled: the froxel medium.
fn volumetric(env: &Res<'_>) -> Option<IxFog> {
    env.boolean("volumetric_fog_enabled", false).then(|| IxFog {
        density: env.float("volumetric_fog_density", 0.05).max(0.0),
        albedo: rgb(env.color("volumetric_fog_albedo", [1.0; 4])),
        anisotropy: env.float("volumetric_fog_anisotropy", 0.2).clamp(-0.9, 0.9),
        height_falloff: 0.0,
        base_height: 0.0,
        // Godot's default 0: ambient light doesn't reach the fog (M21 21.111).
        ambient_scale: Some(env.float("volumetric_fog_ambient_inject", 0.0).max(0.0)),
    })
}

/// Godot's fog (exponential or depth) as height fog (M21 21.44), which also carries whether the
/// volumetric fog is drawn; none when neither is on. Its height fog is the ground layer (M21
/// 21.99): uniform distance fog plus `fog_height_density` below `fog_height`.
fn height_fog(env: &Res<'_>) -> Option<IxHeightFog> {
    let fog = env.boolean("fog_enabled", false);
    let volumetric = env.boolean("volumetric_fog_enabled", false);
    if !fog && !volumetric {
        return None;
    }
    let density = env.float("fog_density", 0.01).max(0.0);
    let depth = env.int("fog_mode", 0) == 1;
    Some(IxHeightFog {
        density: if fog && !depth { density } else { 0.0 },
        height_falloff: 0.0,
        base_height: 0.0,
        color: rgb(env.color("fog_light_color", [0.518, 0.553, 0.608, 1.0])),
        energy: env.float("fog_light_energy", 1.0).max(0.0),
        sun_scatter: env.float("fog_sun_scatter", 0.0).max(0.0),
        start_distance: 0.0,
        // Godot's depth mode: `fog_density` is the most the fog hides.
        max_opacity: match (fog, depth) {
            (true, true) => density.min(1.0),
            (true, false) => 1.0,
            (false, _) => 0.0,
        },
        sky_affect: env.float("fog_sky_affect", 1.0).clamp(0.0, 1.0),
        depth: depth.then(|| {
            [
                env.float("fog_depth_begin", 10.0).max(0.0),
                env.float("fog_depth_end", 100.0).max(0.0),
                env.float("fog_depth_curve", 1.0).max(0.01),
            ]
        }),
        volumetric,
        ground_height: env.float("fog_height", 0.0),
        ground_density: match fog {
            true => env.float("fog_height_density", 0.0).clamp(-10.0, 10.0),
            false => 0.0,
        },
        // Godot blends only over a sky background (`background_mode` Sky).
        sky_color_blend: match fog && env.int("background_mode", 0) == 2 {
            true => env.float("fog_aerial_perspective", 0.0).clamp(0.0, 1.0),
            false => 0.0,
        },
        volumetric_distance: volumetric.then(|| env.float("volumetric_fog_length", 64.0).max(0.1)),
        volumetric_sky_affect: env.float("volumetric_fog_sky_affect", 1.0).clamp(0.0, 1.0),
    })
}

/// Ambient light (M21 21.44) from `ambient_light_source` (Background, Disabled, Color, Sky):
/// a custom-colour background lights as that colour; none when the sky's light is untouched.
/// Over a custom-colour background (a white sky) reflections are tinted that colour, as Godot
/// reflects the background.
fn ambient(env: &Res<'_>) -> Option<IxAmbient> {
    let color = |key: &str, default: [f64; 4]| rgb(env.color(key, default));
    let mode = env.int("background_mode", 0);
    let background = color("background_color", [0.0, 0.0, 0.0, 1.0]);
    let tint = if mode == 1 { background } else { [1.0; 3] };
    let flat = |source, c: [f64; 3], energy: f64| IxAmbient {
        source,
        color: c,
        energy: energy.max(0.0),
        sky_contribution: 0.0,
        tint,
        lower_hemisphere: None,
    };
    let energy = env.float("ambient_light_energy", 1.0);
    let ambient_color = color("ambient_light_color", [0.0, 0.0, 0.0, 1.0]);
    match (env.int("ambient_light_source", 0), mode) {
        (1, _) => Some(flat(IxAmbientSource::Disabled, [0.0; 3], 0.0)),
        (2, _) => Some(flat(IxAmbientSource::Color, ambient_color, energy)),
        (0, 1) => Some(flat(
            IxAmbientSource::Color,
            background,
            env.float("background_energy_multiplier", 1.0),
        )),
        _ => {
            let set = ["ambient_light_energy", "ambient_light_sky_contribution"]
                .iter()
                .any(|k| env.get(k).is_some());
            set.then(|| IxAmbient {
                sky_contribution: env
                    .float("ambient_light_sky_contribution", 1.0)
                    .clamp(0.0, 1.0),
                ..flat(IxAmbientSource::Sky, ambient_color, energy)
            })
        }
    }
}

fn rgb(c: [f64; 4]) -> [f64; 3] {
    let l = linear(c);
    [l[0], l[1], l[2]]
}

/// The sky's light and background: a sky shader's material (M21 21.17), a panorama when the
/// background is a panorama sky, a custom background colour (M21 21.44), else the ambient
/// colour.
fn sky(env: &Res<'_>, out: &mut MappedNode) -> Option<IxSky> {
    let mode = env.int("background_mode", 0);
    let background = mode == 1 || mode == 2;
    let energy = env.float("background_energy_multiplier", 1.0).max(0.0);
    let solid = (mode == 1).then(|| rgb(env.color("background_color", [0.0, 0.0, 0.0, 1.0])));
    if mode == 0 && env.get("background_color").is_some() {
        out.note(
            Severity::Approximated,
            C,
            "environment",
            "environment/background_color",
            "the Clear Color background shows the camera's clear colour; background_color is \
             drawn only in Custom Color mode",
        );
    }
    let sky_material = env.sub("sky").and_then(|s| s.sub("sky_material"));
    if let Some(m) = sky_material
        .as_ref()
        .filter(|m| m.type_name == "ShaderMaterial")
    {
        return Some(IxSky {
            panorama: None,
            color: [1.0; 3],
            energy,
            background,
            material: Some(m.id()),
            background_color: solid,
        });
    }
    let panorama = sky_material.and_then(|m| panorama(&m, out));
    match (panorama, solid, env.int("ambient_light_source", 0)) {
        (Some((id, energy)), _, _) => Some(IxSky {
            panorama: Some(id),
            color: [1.0; 3],
            energy,
            background,
            material: None,
            background_color: solid,
        }),
        (None, Some(c), _) => Some(IxSky {
            panorama: None,
            color: c,
            energy,
            background,
            material: None,
            background_color: Some(c),
        }),
        (None, None, 1) => None,
        (None, None, _) => Some(IxSky {
            panorama: None,
            color: rgb(env.color("ambient_light_color", [0.0, 0.0, 0.0, 1.0])),
            energy: env.float("ambient_light_energy", 1.0).max(0.0),
            background,
            material: None,
            background_color: None,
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
    out.assets.push(file_asset(&path, IxAssetKind::Image));
    Some((id, material.float("energy_multiplier", 1.0).max(0.0)))
}
