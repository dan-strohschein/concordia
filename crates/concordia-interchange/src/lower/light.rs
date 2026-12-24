//! Lights and cameras: intensity converted to engine units in one place, reported when it
//! approximates.

use concordia_render_types::{
    CascadeDistribution, CascadeSettings, DirectionalLight, INVERSE_SQUARE, LightScales,
    LocalShadowSettings, PointLight, Projection, SpotLight, ev100_displaying_one, lumens,
};

use super::ctx::Ctx;
use crate::model::{IxCamera, IxLight, IxLightKind, IxLightUnit, IxProjection, IxSunShadow};
use crate::report::{ReportCategory, ReportEntry, Severity, SourceRef};

/// Lux per unit of unitless intensity on a surface facing the light (a unitless 1.0 is full
/// sun; a local light's at 1 m on its axis, as Godot measures; M21 21.101).
pub const UNITLESS_LUX: f64 = 100_000.0;
/// Candela per unit of a unitless point or spot intensity: [`UNITLESS_LUX`] at 1 m.
pub const UNITLESS_CANDELA: f64 = UNITLESS_LUX;
/// Lumens per unit of a unitless point or spot intensity: [`UNITLESS_CANDELA`] by the engine's
/// candela convention (`lumens`: 4π, a spot's cone doesn't concentrate it).
pub const UNITLESS_LUMENS: f64 = 4.0 * std::f64::consts::PI * UNITLESS_CANDELA;
/// Luminance of a white Lambert surface under a unit sun (also a unit sky's radiance).
pub const UNITLESS_NITS: f64 = UNITLESS_LUX / std::f64::consts::PI;
/// The most lumens a lowered point or spot light takes.
const MAX_LUMENS: f64 = 1.0e8;

/// The unit exposure: the EV100 at which a white surface under a unit sun displays 1.0, as Godot
/// shows it with no camera attributes (log2(UNITLESS_NITS / 1.2) ≈ 14.695; M21 21.101).
pub fn unitless_ev100() -> f64 {
    f64::from(ev100_displaying_one(UNITLESS_NITS as f32))
}

/// A lowered light: one engine component.
pub(crate) enum EngineLight {
    /// A sun.
    Directional(DirectionalLight),
    /// A point light.
    Point(PointLight),
    /// A spot light.
    Spot(SpotLight),
}

/// Lowers a light; entries about it name `at`.
pub(crate) fn light(l: &IxLight, at: &SourceRef, ctx: &mut Ctx<'_>) -> EngineLight {
    let color = l
        .color
        .map(|c| if c.is_finite() { c.max(0.0) } else { 1.0 });
    match &l.kind {
        IxLightKind::Directional => {
            let lux = intensity(l, Want::Lux, at, ctx);
            let scales = scales(l, at, ctx);
            EngineLight::Directional(DirectionalLight {
                color,
                illuminance_lux: ctx.clamp(
                    ReportCategory::Light,
                    at,
                    "illuminance_lux",
                    lux,
                    (0.0, 200_000.0),
                ),
                shadows: l.shadows.then(|| cascades(l.shadow.as_ref(), at, ctx)),
                angular_radius: ctx.clamp(
                    ReportCategory::Light,
                    at,
                    "angular_radius",
                    l.angular_radius,
                    (0.0, 0.2),
                ),
                scales,
            })
        }
        IxLightKind::Point { range } => {
            let lm = intensity(l, Want::Lumens, at, ctx);
            EngineLight::Point(PointLight {
                color,
                intensity_lumens: ctx.clamp(
                    ReportCategory::Light,
                    at,
                    "intensity_lumens",
                    lm,
                    (0.0, MAX_LUMENS),
                ),
                range: ctx.clamp(ReportCategory::Light, at, "range", *range, (0.01, 1000.0)),
                shadows: l.shadows.then(LocalShadowSettings::default),
                falloff_exponent: falloff(l, at, ctx),
                scales: scales(l, at, ctx),
                ..PointLight::default()
            })
        }
        IxLightKind::Spot {
            range,
            inner_angle,
            outer_angle,
        } => {
            let lm = intensity(l, Want::Lumens, at, ctx);
            let outer = ctx.clamp(
                ReportCategory::Light,
                at,
                "outer_angle",
                *outer_angle,
                (0.0, 1.57),
            );
            EngineLight::Spot(SpotLight {
                color,
                intensity_lumens: ctx.clamp(
                    ReportCategory::Light,
                    at,
                    "intensity_lumens",
                    lm,
                    (0.0, MAX_LUMENS),
                ),
                range: ctx.clamp(ReportCategory::Light, at, "range", *range, (0.01, 1000.0)),
                inner_angle: ctx.clamp(
                    ReportCategory::Light,
                    at,
                    "inner_angle",
                    *inner_angle,
                    (0.0, f64::from(outer)),
                ),
                outer_angle: outer,
                angle_attenuation: l.angle_attenuation.map(|e| {
                    ctx.clamp(
                        ReportCategory::Light,
                        at,
                        "angle_attenuation",
                        e,
                        (0.01, 16.0),
                    )
                }),
                shadows: l.shadows.then(LocalShadowSettings::default),
                falloff_exponent: falloff(l, at, ctx),
                scales: scales(l, at, ctx),
                ..SpotLight::default()
            })
        }
    }
}

/// A local light's falloff exponent (since 1.54; none: inverse square), clamped to 0..=16.
fn falloff(l: &IxLight, at: &SourceRef, ctx: &mut Ctx<'_>) -> f32 {
    l.falloff_exponent.map_or(INVERSE_SQUARE, |e| {
        ctx.clamp(
            ReportCategory::Light,
            at,
            "falloff_exponent",
            e,
            (0.0, 16.0),
        )
    })
}

/// The light's indirect, specular and volumetric shares (since 1.54), clamped to 0..=16.
fn scales(l: &IxLight, at: &SourceRef, ctx: &mut Ctx<'_>) -> LightScales {
    let mut share =
        |field: &str, v: f64| ctx.clamp(ReportCategory::Light, at, field, v, (0.0, 16.0));
    LightScales {
        indirect: share("indirect_scale", l.indirect_scale),
        specular: share("specular_scale", l.specular_scale),
        volumetric: share("volumetric_scale", l.volumetric_scale),
    }
}

/// A sun's cascades (since 1.34): the engine's defaults with the source's placement and
/// softness; a distribution the engine refuses keeps the default splits, reported.
fn cascades(shadow: Option<&IxSunShadow>, at: &SourceRef, ctx: &mut Ctx<'_>) -> CascadeSettings {
    let base = CascadeSettings::default();
    let Some(s) = shadow else {
        return base;
    };
    let c = ReportCategory::Light;
    let distribution = match (&s.split_fractions, s.distribution_exponent) {
        (Some(f), _) => Some(CascadeDistribution::Fractions(
            f.iter().map(|v| *v as f32).collect(),
        )),
        (None, Some(e)) => Some(CascadeDistribution::Exponent(e as f32)),
        (None, None) => None,
    };
    let out = CascadeSettings {
        cascades: s.cascades.map_or(base.cascades, |n| n.clamp(1, 4)),
        max_distance: s.max_distance.map_or(base.max_distance, |d| {
            ctx.clamp(c, at, "shadow.max_distance", d, (0.1, 10_000.0))
        }),
        transition: ctx.clamp(c, at, "shadow.transition", s.transition, (0.0, 0.5)),
        softness: ctx.clamp(c, at, "shadow.softness", s.softness, (0.0, 8.0)),
        depth_bias: s.depth_bias_scale.map_or(base.depth_bias, |k| {
            let bias = f64::from(base.depth_bias) * k;
            ctx.clamp(c, at, "shadow.depth_bias_scale", bias, (0.0, 1.0))
        }),
        normal_bias: s.normal_bias_scale.map_or(base.normal_bias, |k| {
            let bias = f64::from(base.normal_bias) * k;
            ctx.clamp(c, at, "shadow.normal_bias_scale", bias, (0.0, 10.0))
        }),
        distribution,
        ..base
    };
    match out.validate() {
        Ok(()) => out,
        Err(why) => {
            ctx.report(ReportEntry::new(
                Severity::Approximated,
                c,
                at.clone(),
                "shadow_splits",
                format!("{why}; the engine's default splits are used"),
            ));
            CascadeSettings {
                distribution: None,
                ..out
            }
        }
    }
}

/// The unit an engine light's intensity is in.
#[derive(Clone, Copy)]
pub(crate) enum Want {
    /// Directional lights.
    Lux,
    /// Point and spot lights.
    Lumens,
}

impl Want {
    fn name(self) -> &'static str {
        match self {
            Self::Lux => "lux",
            Self::Lumens => "lumens",
        }
    }
}

/// Engine units per unit of `unit`, for a light wanting `want` (`None`: no conversion; a
/// pipeline's unitless scale converts at [`UNITLESS_LUX`] or [`UNITLESS_LUMENS`]).
pub(crate) fn unit_scale(unit: &IxLightUnit, want: Want) -> Option<f64> {
    match (unit, want) {
        (IxLightUnit::Lux, Want::Lux) | (IxLightUnit::Lumen, Want::Lumens) => Some(1.0),
        (IxLightUnit::Candela, Want::Lumens) => Some(f64::from(lumens(1.0))),
        (IxLightUnit::Unitless { .. }, Want::Lux) => Some(UNITLESS_LUX),
        (IxLightUnit::Unitless { .. }, Want::Lumens) => Some(UNITLESS_LUMENS),
        _ => None,
    }
}

/// The intensity in the unit the engine light wants.
fn intensity(l: &IxLight, want: Want, at: &SourceRef, ctx: &mut Ctx<'_>) -> f64 {
    let v = l.intensity.value;
    let entry = |severity, message: String| {
        ReportEntry::new(
            severity,
            ReportCategory::Light,
            at.clone(),
            "intensity_unit",
            message,
        )
    };
    match (&l.intensity.unit, unit_scale(&l.intensity.unit, want)) {
        (IxLightUnit::Unitless { source_pipeline }, Some(scale)) => {
            let unit = want.name();
            ctx.report(entry(
                Severity::Info,
                format!(
                    "unitless intensity {v} from {source_pipeline} is {:.0} {unit} ({scale:.0} \
                     per unit): a unit light lights a surface facing it 1 m away as a unit sun \
                     does ({UNITLESS_LUX:.0} lux), as in the source",
                    v * scale
                ),
            ));
            v * scale
        }
        (IxLightUnit::Candela, Some(_)) => f64::from(lumens(v as f32)),
        (_, Some(scale)) => v * scale,
        (unit, None) => {
            let (default, name) = match want {
                Want::Lux => (DirectionalLight::default().illuminance_lux, "lux"),
                Want::Lumens => (PointLight::default().intensity_lumens, "lumens"),
            };
            ctx.report(
                entry(
                    Severity::Approximated,
                    format!(
                        "intensity {v} in {unit:?} can't be converted to {name} for this light"
                    ),
                )
                .with_fallback(format!("the engine default, {default} {name}")),
            );
            f64::from(default)
        }
    }
}

/// Lowers a camera's projection (lengths are already in metres).
pub(crate) fn camera(
    c: &IxCamera,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> concordia_render_types::Camera {
    let projection = match c.projection {
        IxProjection::Perspective { fov_y, near, far } => {
            let near = ctx.clamp(ReportCategory::Camera, at, "near", near, (1e-4, 1e6));
            Projection::Perspective {
                fov_y: ctx.clamp(ReportCategory::Camera, at, "fov_y", fov_y, (1e-3, 3.1)),
                near,
                far: ctx.clamp(
                    ReportCategory::Camera,
                    at,
                    "far",
                    far,
                    (f64::from(near) * 1.001, 1e7),
                ),
            }
        }
        IxProjection::Orthographic { height, near, far } => {
            let near = ctx.clamp(ReportCategory::Camera, at, "near", near, (0.0, 1e6));
            Projection::Orthographic {
                height: ctx.clamp(ReportCategory::Camera, at, "height", height, (1e-4, 1e7)),
                near,
                far: ctx.clamp(
                    ReportCategory::Camera,
                    at,
                    "far",
                    far,
                    (f64::from(near) + 1e-3, 1e7),
                ),
            }
        }
    };
    concordia_render_types::Camera {
        projection,
        priority: c.priority,
        ..concordia_render_types::Camera::default()
    }
}
