//! Particles → Sparx: each emitter becomes a generated `.vfx.ron` built from Sparx's built-in
//! modules, played by a `VfxEffect`.

use std::collections::BTreeMap;

use concordia_assets::AssetRef;
use concordia_sparx::engine::VfxEffect;
use concordia_sparx::format::{
    Blend, Bounds, Emitter, Facing, Lighting, ModuleUse, ParamValue, RendererDesc, SimSpace,
    SortMode, SpawnRule, Value,
};
use concordia_sparx::{Effect, write_effect};

use super::super::ctx::{Ctx, entry};
use super::super::entity::{Lowered, named, not_mapped};
use crate::model::{IxEmission, IxParticles};
use crate::report::{ReportCategory, Severity, SourceRef};

const C: ReportCategory = ReportCategory::Effects;

/// The sprite material when the particles name none the document lowers.
const DEFAULT_MATERIAL: &str = "builtin:material/default";

/// A `VfxEffect` playing the generated effect; `materials` are the lowered materials by id.
pub(crate) fn particles(
    p: &IxParticles,
    name: &str,
    materials: &BTreeMap<String, AssetRef>,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> Lowered {
    let material = sprite_material(p, materials, at, ctx);
    let effect = Effect {
        version: 1,
        params: BTreeMap::new(),
        emitters: BTreeMap::from([("main".to_owned(), emitter(p, material, at, ctx))]),
    };
    let id = match write_effect(&effect) {
        Ok(text) => ctx.generate("vfx", name, "vfx.ron", text),
        Err(e) => {
            return not_mapped(entry(
                Severity::Blocked,
                C,
                at.clone(),
                "effect",
                format!("the generated effect is invalid ({e})"),
            ));
        }
    };
    let Some(id) = id else {
        return not_mapped(entry(
            Severity::Blocked,
            C,
            at.clone(),
            "effect",
            "no effect id",
        ));
    };
    Lowered::Mapped(vec![named(VfxEffect {
        effect: AssetRef::Asset { id, sub: None },
        playing: p.emitting,
        params: BTreeMap::new(),
        seed: None,
        cull: Default::default(),
    })])
}

/// The lowered material sprites draw with (`asset:<id>`), else the default, reported.
fn sprite_material(
    p: &IxParticles,
    materials: &BTreeMap<String, AssetRef>,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> String {
    let found = p.material.as_ref().map(|m| (m, materials.get(m.as_str())));
    if let Some((_, Some(AssetRef::Asset { id, sub: None }))) = found {
        return format!("{}{id}", concordia_sparx::validate::ASSET_PREFIX);
    }
    let why = match found {
        Some((m, Some(_))) => format!("material {m} is a model's own material"),
        Some((m, None)) => format!("material {m} is not in the document"),
        None => "the particles name no material".to_owned(),
    };
    ctx.report(
        entry(
            Severity::Approximated,
            ReportCategory::Material,
            at.clone(),
            "sprite_material",
            format!("{why}; sprites use the default material"),
        )
        .with_fallback(DEFAULT_MATERIAL),
    );
    DEFAULT_MATERIAL.to_owned()
}

fn emitter(p: &IxParticles, material: String, at: &SourceRef, ctx: &mut Ctx<'_>) -> Emitter {
    report_curves(p, at, ctx);
    let lifetime = ctx.clamp(C, at, "lifetime", p.lifetime, (1e-3, 3600.0));
    let (spawn, duration) = spawn(p, lifetime, at, ctx);
    Emitter {
        capacity: p.amount.clamp(1, 4_194_304),
        sim_space: match p.local_coords {
            true => SimSpace::Local,
            false => SimSpace::World,
        },
        bounds: bounds(p),
        spawn,
        attributes: BTreeMap::new(),
        spawn_stack: spawn_stack(p, lifetime),
        update_stack: update_stack(p),
        renderers: vec![RendererDesc::Sprite {
            material,
            blend: Blend::PremultipliedAlpha,
            lighting: Lighting::Unlit,
            facing: Facing::Camera,
            sort: SortMode::None,
            size_attr: "size".to_owned(),
            color_attr: "color".to_owned(),
            flipbook: None,
            soft_fade: None,
            cast_shadows: false,
        }],
        duration,
        cull: None,
    }
}

/// A one-shot, fully explosive emitter is one burst; anything else spawns at a rate
/// (amount per lifetime), stopping after one lifetime when one-shot.
fn spawn(
    p: &IxParticles,
    lifetime: f32,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> (Vec<SpawnRule>, Option<f32>) {
    if p.one_shot && p.explosiveness >= 1.0 {
        return (
            vec![SpawnRule::Burst {
                at: 0.0,
                count: p.amount,
            }],
            None,
        );
    }
    if p.explosiveness > 0.0 {
        ctx.report(entry(
            Severity::Approximated,
            C,
            at.clone(),
            "explosiveness",
            format!(
                "explosiveness {} has no Sparx rule; particles spawn at a steady rate",
                p.explosiveness
            ),
        ));
    }
    let rate = SpawnRule::Rate {
        per_second: lit(Value::F32(p.amount as f32 / lifetime)),
    };
    (vec![rate], p.one_shot.then_some(lifetime))
}

/// Curves the built-in start-to-end modules can't follow.
fn report_curves(p: &IxParticles, at: &SourceRef, ctx: &mut Ctx<'_>) {
    let mut approx = |feature: &str, why: String| {
        ctx.report(entry(Severity::Approximated, C, at.clone(), feature, why));
    };
    if p.color_ramp.len() > 2 {
        approx(
            "color_ramp",
            format!(
                "the colour ramp's {} stops become its first and last",
                p.color_ramp.len()
            ),
        );
    }
    if !p.scale_curve.is_empty() {
        approx(
            "scale_curve",
            "the scale curve is not followed; particles keep their mean scale".to_owned(),
        );
    }
}

fn bounds(p: &IxParticles) -> Bounds {
    let b = p.bounds.unwrap_or([-4.0, -4.0, -4.0, 4.0, 4.0, 4.0]);
    let f = |i: usize| b[i] as f32;
    Bounds {
        min: [f(0), f(1), f(2)],
        max: [f(3), f(4), f(5)],
    }
}

fn lit(v: Value) -> ParamValue {
    ParamValue::Lit(v)
}

fn module(name: &str, args: &[(&str, Value)]) -> ModuleUse {
    ModuleUse {
        module: format!("builtin:vfx-module/{name}"),
        args: args
            .iter()
            .map(|(k, v)| ((*k).to_owned(), lit(*v)))
            .collect(),
    }
}

fn f3(v: [f64; 3]) -> Value {
    Value::Float3(v.map(|x| x as f32))
}

fn spawn_stack(p: &IxParticles, lifetime: f32) -> Vec<ModuleUse> {
    let position = match &p.emission {
        IxEmission::Point { offset } => module("spawn_point", &[("location", f3(*offset))]),
        IxEmission::Sphere { offset, radius } => module(
            "spawn_sphere",
            &[
                ("center", f3(*offset)),
                ("radius", Value::F32(radius.clamp(0.0, 1000.0) as f32)),
            ],
        ),
        IxEmission::Box {
            offset,
            half_extents,
        } => module(
            "spawn_box",
            &[
                ("center", f3(*offset)),
                ("extent", f3(half_extents.map(|e| e.clamp(0.0, 1000.0)))),
            ],
        ),
    };
    let shortest = lifetime * (1.0 - p.lifetime_randomness.clamp(0.0, 1.0) as f32);
    let speed = |v: f64| Value::F32(v.clamp(0.0, 1000.0) as f32);
    vec![
        position,
        module(
            "init_lifetime",
            &[
                ("shortest", Value::F32(shortest)),
                ("longest", Value::F32(lifetime)),
            ],
        ),
        module(
            "init_velocity_cone",
            &[
                ("direction", f3(p.direction)),
                (
                    "angle",
                    Value::F32((p.spread_deg.clamp(0.0, 180.0) as f32).to_radians()),
                ),
                ("slowest", speed(p.speed[0])),
                ("fastest", speed(p.speed[1])),
            ],
        ),
    ]
}

fn update_stack(p: &IxParticles) -> Vec<ModuleUse> {
    let mut out = vec![module("gravity", &[("acceleration", f3(p.gravity))])];
    let damping = (p.damping[0] + p.damping[1]) / 2.0;
    if damping > 0.0 {
        out.push(module(
            "drag",
            &[("coefficient", Value::F32(damping.clamp(0.0, 1000.0) as f32))],
        ));
    }
    let (start, end) = colors(p);
    out.push(module(
        "color_over_life",
        &[("start", Value::Float4(start)), ("end", Value::Float4(end))],
    ));
    let scale = (p.scale[0] + p.scale[1]) / 2.0;
    let size = p.size.map(|s| (s * scale).clamp(0.0, 1000.0) as f32);
    out.push(module(
        "size_over_life",
        &[("start", Value::Float2(size)), ("end", Value::Float2(size))],
    ));
    out.push(module("kill_by_age", &[]));
    out
}

/// The colour at spawn and at death: the base colour times the ramp's ends.
fn colors(p: &IxParticles) -> ([f32; 4], [f32; 4]) {
    let tint = |stop: Option<&crate::model::IxGradientStop>| {
        let c = stop.map_or([1.0; 4], |s| s.color);
        std::array::from_fn(|i| (p.color[i] * c[i]).clamp(0.0, 1000.0) as f32)
    };
    (tint(p.color_ramp.first()), tint(p.color_ramp.last()))
}
