//! A world's environment (D6) → `Fog`, `Environment` (sky light, background and, since 1.34,
//! ambient light) and (since 1.34) `HeightFog`.

use std::collections::BTreeMap;

use concordia_assets::AssetRef;
use concordia_render_types::{
    AmbientLight, AmbientSource, Environment, Fog, FogFalloff, HeightFog,
};

use super::super::assets::Assets;
use super::super::ctx::{Ctx, entry};
use super::super::entity::{Lowered, Named, named};
use super::super::light::UNITLESS_LUX;
use crate::model::{IxAmbient, IxAmbientSource, IxEnvironment, IxFog, IxHeightFog, IxSky};
use crate::report::{ReportCategory, Severity, SourceRef};

const C: ReportCategory = ReportCategory::Environment;

/// Nits per unit of unitless sky energy: a uniform sky of radiance L lights the ground with πL,
/// and a unitless 1.0 is full sun.
const NITS_PER_ENERGY: f64 = UNITLESS_LUX / std::f64::consts::PI;

/// Fog and the sky light, whichever the environment has.
pub(crate) fn environment(
    e: &IxEnvironment,
    (assets, materials): (&Assets<'_>, &BTreeMap<String, AssetRef>),
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> Lowered {
    let mut out: Vec<Named> = Vec::new();
    if let Some(f) = &e.fog {
        out.push(named(fog(f, at, ctx)));
    }
    if let Some(h) = &e.height_fog {
        out.push(named(height_fog(h, at, ctx)));
    }
    match &e.sky {
        Some(s) => {
            let mut env = sky(s, (assets, materials), at, ctx);
            env.ambient = e
                .ambient
                .as_ref()
                .map_or_else(AmbientLight::default, |a| ambient(a, at, ctx));
            out.push(named(env));
        }
        // Ambient light without a sky (Godot's clear-colour background): an environment that
        // draws no sky and lights by its ambient light alone.
        None => {
            if let Some(a) = &e.ambient {
                out.push(named(Environment {
                    map: white(),
                    intensity: 0.0,
                    skybox: false,
                    material: None,
                    background: None,
                    ambient: ambient(a, at, ctx),
                }));
            }
        }
    }
    Lowered::Mapped(out)
}

/// Ambient light (since 1.34): unitless energy in nits like the sky's.
fn ambient(a: &IxAmbient, at: &SourceRef, ctx: &mut Ctx<'_>) -> AmbientLight {
    let rgb = |ctx: &mut Ctx<'_>, field: &str, c: [f64; 3]| {
        [0, 1, 2].map(|i| ctx.clamp(C, at, &format!("{field}[{i}]"), c[i], (0.0, 1e3)))
    };
    AmbientLight {
        source: match a.source {
            IxAmbientSource::Sky => AmbientSource::Sky,
            IxAmbientSource::Color => AmbientSource::Color,
            IxAmbientSource::Disabled => AmbientSource::Disabled,
        },
        intensity: Some(ctx.clamp(
            C,
            at,
            "ambient.intensity",
            a.energy * NITS_PER_ENERGY,
            (0.0, 1e6),
        )),
        tint: rgb(ctx, "ambient.tint", a.tint),
        color: rgb(ctx, "ambient.color", a.color),
        sky_contribution: ctx.clamp(
            C,
            at,
            "ambient.sky_contribution",
            a.sky_contribution,
            (0.0, 1.0),
        ),
        lower_hemisphere: a
            .lower_hemisphere
            .map(|c| rgb(ctx, "ambient.lower_hemisphere", c)),
    }
}

/// Height fog (since 1.34): unitless energy in nits like the sky's; sun scatter as that fraction
/// of a unitless full sun's luminance.
fn height_fog(h: &IxHeightFog, at: &SourceRef, ctx: &mut Ctx<'_>) -> HeightFog {
    let mut clamp = |field: &str, v: f64, range: (f64, f64)| ctx.clamp(C, at, field, v, range);
    let color = [0, 1, 2].map(|i| clamp(&format!("height_fog.color[{i}]"), h.color[i], (0.0, 1e3)));
    let sun = clamp(
        "height_fog.sun_scatter",
        h.sun_scatter * NITS_PER_ENERGY,
        (0.0, 1e6),
    );
    let falloff = match h.depth {
        None => FogFalloff::Exponential,
        Some([begin, end, curve]) => {
            let begin = clamp("height_fog.depth.begin", begin, (0.0, 1e6));
            FogFalloff::Depth {
                begin,
                end: clamp("height_fog.depth.end", end, (f64::from(begin) + 1e-3, 1e6)),
                curve: clamp("height_fog.depth.curve", curve, (0.01, 64.0)),
            }
        }
    };
    HeightFog {
        density: clamp("height_fog.density", h.density, (0.0, 10.0)),
        height_falloff: clamp("height_fog.height_falloff", h.height_falloff, (0.0, 10.0)),
        base_height: clamp("height_fog.base_height", h.base_height, (-1e6, 1e6)),
        inscattering_color: color,
        intensity: clamp("height_fog.energy", h.energy * NITS_PER_ENERGY, (0.0, 1e6)),
        directional_inscattering: [sun; 3],
        start_distance: clamp("height_fog.start_distance", h.start_distance, (0.0, 1e5)),
        max_opacity: clamp("height_fog.max_opacity", h.max_opacity, (0.0, 1.0)),
        sky_affect: clamp("height_fog.sky_affect", h.sky_affect, (0.0, 1.0)),
        falloff,
        volumetric: h.volumetric,
        ground_height: clamp("height_fog.ground_height", h.ground_height, (-1e6, 1e6)),
        ground_density: clamp("height_fog.ground_density", h.ground_density, (-10.0, 10.0)),
        sky_color_blend: clamp("height_fog.sky_color_blend", h.sky_color_blend, (0.0, 1.0)),
        volumetric_distance: h
            .volumetric_distance
            .map(|d| clamp("height_fog.volumetric_distance", d, (0.1, 1e5))),
        volumetric_sky_affect: clamp(
            "height_fog.volumetric_sky_affect",
            h.volumetric_sky_affect,
            (0.0, 1.0),
        ),
        ..HeightFog::default()
    }
}

fn fog(f: &IxFog, at: &SourceRef, ctx: &mut Ctx<'_>) -> Fog {
    let unit = |ctx: &mut Ctx<'_>, field: &str, v: f64| ctx.clamp(C, at, field, v, (0.0, 1.0));
    Fog {
        density: ctx.clamp(C, at, "density", f.density, (0.0, 10.0)),
        albedo: [
            unit(ctx, "albedo.r", f.albedo[0]),
            unit(ctx, "albedo.g", f.albedo[1]),
            unit(ctx, "albedo.b", f.albedo[2]),
        ],
        anisotropy: ctx.clamp(C, at, "anisotropy", f.anisotropy, (-0.95, 0.95)),
        height_falloff: ctx.clamp(C, at, "height_falloff", f.height_falloff, (0.0, 10.0)),
        base_height: ctx.clamp(C, at, "base_height", f.base_height, (-1e6, 1e6)),
    }
}

/// A panorama, a sky material (since 1.26), or a white sky as bright as the ambient colour.
fn sky(
    s: &IxSky,
    (assets, materials): (&Assets<'_>, &BTreeMap<String, AssetRef>),
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> Environment {
    let panorama = s
        .panorama
        .as_ref()
        .and_then(|p| assets.plain(ctx, p.as_str()));
    let material = super::super::domains::sky_material(s, materials, at, ctx);
    let (map, scale) = match (panorama, &material) {
        (Some(id), _) => (AssetRef::Asset { id, sub: None }, 1.0),
        // The sky material lights the scene: no stand-in map.
        (None, Some(m)) => (Environment::of_sky(m.clone(), 1.0, true).map, 1.0),
        // A solid background (since 1.34) lights as a white sky; its ambient light tints it.
        (None, None) if s.background_color.is_some() => (white(), 1.0),
        (None, None) => {
            ctx.report(entry(
                Severity::Approximated,
                C,
                at.clone(),
                "ambient_color",
                format!(
                    "the ambient colour {:?} lights the scene as a white sky of the same \
                     brightness; its tint is lost",
                    s.color
                ),
            ));
            (white(), luminance(s.color))
        }
    };
    // Checked against Godot (M21 21.99): a unit sky is as bright as a white surface under a unit
    // sun, as in Godot, where both read 1.0 at exposure 1.
    ctx.report(entry(
        Severity::Info,
        C,
        at.clone(),
        "sky_energy",
        format!(
            "unitless sky energy {} is {NITS_PER_ENERGY:.0} nits per unit in the engine: a unit \
             sky is as bright as a white surface under a unit sun ({UNITLESS_LUX:.0} lux), as in \
             the source",
            s.energy
        ),
    ));
    Environment {
        map,
        intensity: ctx.clamp(
            C,
            at,
            "intensity",
            s.energy * scale * NITS_PER_ENERGY,
            (0.0, 1e6),
        ),
        skybox: s.background,
        material,
        background: s
            .background_color
            .map(|c| [0, 1, 2].map(|i| ctx.clamp(C, at, "background_color", c[i], (0.0, 1e3)))),
        ambient: Default::default(),
    }
}

/// The built-in white texture: a uniform sky.
fn white() -> AssetRef {
    AssetRef::Builtin {
        kind: "texture".into(),
        name: "white".into(),
    }
}

/// Relative luminance of linear RGB (Rec. 709).
fn luminance(c: [f64; 3]) -> f64 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}
