//! Particles → Sparx: each emitter becomes a generated `.vfx.ron` built from Sparx's built-in
//! modules, played by a `VfxEffect`. Colour ramps and scale curves past a start and an end
//! become `Curve` arguments sampled over each particle's age.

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
            facing: match p.align_velocity {
                true => Facing::Velocity,
                false => Facing::Camera,
            },
            sort: SortMode::None,
            size_attr: "size".to_owned(),
            color_attr: "color".to_owned(),
            flipbook: None,
            soft_fade: None,
            cast_shadows: p.cast_shadows,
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
        IxEmission::Ring {
            offset,
            axis,
            radius,
            inner_radius,
            height,
        } => module(
            "spawn_ring",
            &[
                ("center", f3(*offset)),
                ("axis", f3(*axis)),
                ("radius", length(*radius)),
                ("inner_radius", length(*inner_radius)),
                ("height", length(*height)),
            ],
        ),
    };
    let shortest = lifetime * (1.0 - p.lifetime_randomness.clamp(0.0, 1.0) as f32);
    let speed = |v: f64| Value::F32(v.clamp(0.0, 1000.0) as f32);
    let mut stack = vec![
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
    ];
    if p.angle_deg != [0.0; 2] {
        let angle = |d: f64| Value::F32((d.clamp(-57_000.0, 57_000.0) as f32).to_radians());
        stack.push(module(
            "init_rotation",
            &[
                ("smallest", angle(p.angle_deg[0].min(p.angle_deg[1]))),
                ("largest", angle(p.angle_deg[0].max(p.angle_deg[1]))),
            ],
        ));
    }
    stack
}

fn update_stack(p: &IxParticles) -> Vec<ModuleUse> {
    let mut out = vec![module("gravity", &[("acceleration", f3(p.gravity))])];
    if let Some(t) = &p.turbulence {
        let frequency = 1.0 / t.scale.max(1e-3);
        out.push(module(
            "curl_noise_force",
            &[
                ("strength", length(t.strength)),
                ("frequency", Value::F32(frequency.clamp(0.0, 1000.0) as f32)),
                (
                    "scroll",
                    f3(t.speed.map(|v| (v * frequency).clamp(-1000.0, 1000.0))),
                ),
            ],
        ));
    }
    let damping = (p.damping[0] + p.damping[1]) / 2.0;
    if damping > 0.0 {
        out.push(module(
            "drag",
            &[("coefficient", Value::F32(damping.clamp(0.0, 1000.0) as f32))],
        ));
    }
    out.push(over_life("color_over_life", color_keys(p)));
    out.push(over_life("size_over_life", size_keys(p)));
    out.push(module("kill_by_age", &[]));
    out
}

fn length(v: f64) -> Value {
    Value::F32(v.clamp(0.0, 1000.0) as f32)
}

/// A start-to-end module following `keys` (age, value): literals when the keys are just the two
/// ends, else the same curve for both (the module's blend of a value with itself is the value).
fn over_life(name: &str, keys: Vec<(f64, Value)>) -> ModuleUse {
    let ends = match keys.as_slice() {
        [] => None,
        [(_, v)] => Some((*v, *v)),
        [(a, s), (b, e)] if *a <= 0.0 && *b >= 1.0 => Some((*s, *e)),
        _ => None,
    };
    let args = match ends {
        Some((start, end)) => vec![("start", lit(start)), ("end", lit(end))],
        None => {
            let curve = ParamValue::Curve(curve_text(&keys));
            vec![("start", curve.clone()), ("end", curve)]
        }
    };
    ModuleUse {
        module: format!("builtin:vfx-module/{name}"),
        args: args.into_iter().map(|(k, v)| (k.to_owned(), v)).collect(),
    }
}

/// Sparx curve text: `time: (components)` keys, times clamped to 0..1 and strictly increasing
/// (a key at an earlier or equal time is skipped).
fn curve_text(keys: &[(f64, Value)]) -> String {
    let mut last = f64::NEG_INFINITY;
    let mut parts = Vec::new();
    for (t, v) in keys {
        let t = t.clamp(0.0, 1.0);
        if t <= last {
            continue;
        }
        last = t;
        let c: Vec<String> = match v {
            Value::Float2(c) => c.iter().map(|x| format!("{x:?}")).collect(),
            Value::Float4(c) => c.iter().map(|x| format!("{x:?}")).collect(),
            Value::F32(x) => vec![format!("{x:?}")],
            _ => Vec::new(),
        };
        parts.push(format!("{t:?}: ({})", c.join(", ")));
    }
    parts.join(", ")
}

/// The colour over life: the base colour times each ramp stop (one key when there is no ramp).
fn color_keys(p: &IxParticles) -> Vec<(f64, Value)> {
    let tint = |c: [f64; 4]| -> Value {
        Value::Float4(std::array::from_fn(|i| {
            (p.color[i] * c[i]).clamp(0.0, 1000.0) as f32
        }))
    };
    match p.color_ramp.is_empty() {
        true => vec![(0.0, tint([1.0; 4]))],
        false => p
            .color_ramp
            .iter()
            .map(|s| (s.offset, tint(s.color)))
            .collect(),
    }
}

/// The size over life: the quad size at the mean scale, times the scale curve's keys.
fn size_keys(p: &IxParticles) -> Vec<(f64, Value)> {
    let scale = (p.scale[0] + p.scale[1]) / 2.0;
    let size = |f: f64| Value::Float2(p.size.map(|s| (s * scale * f).clamp(0.0, 1000.0) as f32));
    match p.scale_curve.is_empty() {
        true => vec![(0.0, size(1.0))],
        false => p.scale_curve.iter().map(|[t, f]| (*t, size(*f))).collect(),
    }
}
