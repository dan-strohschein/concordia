//! A world's environment (D6) → `Fog` and `Environment` (sky light).

use std::collections::BTreeMap;

use concordia_assets::AssetRef;
use concordia_render_types::{Environment, Fog};

use super::super::assets::Assets;
use super::super::ctx::{Ctx, entry};
use super::super::entity::{Lowered, Named, named};
use super::super::light::UNITLESS_LUX;
use crate::model::{IxEnvironment, IxFog, IxSky};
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
    if let Some(s) = &e.sky {
        out.push(named(sky(s, (assets, materials), at, ctx)));
    }
    Lowered::Mapped(out)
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
            let builtin = AssetRef::Builtin {
                kind: "texture".into(),
                name: "white".into(),
            };
            (builtin, luminance(s.color))
        }
    };
    ctx.report(entry(
        Severity::Approximated,
        C,
        at.clone(),
        "sky_energy",
        format!(
            "unitless sky energy {} is {NITS_PER_ENERGY:.0} nits per unit in the engine",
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
    }
}

/// Relative luminance of linear RGB (Rec. 709).
fn luminance(c: [f64; 3]) -> f64 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}
