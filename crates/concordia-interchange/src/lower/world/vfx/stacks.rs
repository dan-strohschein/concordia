//! An emitter's module stacks: what runs once per new particle and what runs every tick.

use std::collections::BTreeMap;

use concordia_sparx::format::{AttrType, ModuleUse, PARAM_ATTR, ParamValue, SimSpace, Value};

use super::super::super::ctx::{Ctx, entry};
use super::C;
use crate::model::{
    IxEmission, IxFollow, IxFrames, IxMaterialParams, IxOrbit, IxParticleForce, IxParticles,
    IxVelocityScale,
};
use crate::report::{Severity, SourceRef};

/// The attributes the stacks write beyond Sparx's built-ins.
pub(super) fn attributes(p: &IxParticles) -> BTreeMap<String, AttrType> {
    let mut out = BTreeMap::new();
    if p.color_alt.is_some() {
        out.insert("base_color".to_owned(), AttrType::Float4);
    }
    if scale_axes(p).is_some() {
        out.insert("base_size".to_owned(), AttrType::Float2);
    }
    if p.flipbook.is_some() {
        out.insert("frame".to_owned(), AttrType::U32);
    }
    if p.velocity_scale.is_some() {
        out.insert("base_velocity".to_owned(), AttrType::Float3);
    }
    if p.material_params.is_some() {
        out.insert(PARAM_ATTR.to_owned(), AttrType::Float4);
    }
    out
}

pub(super) fn spawn_stack(p: &IxParticles, lifetime: f32, space: SimSpace) -> Vec<ModuleUse> {
    let shortest = lifetime * (1.0 - p.lifetime_randomness.clamp(0.0, 1.0) as f32);
    let speed = |v: f64| Value::F32(v.clamp(0.0, 1000.0) as f32);
    let mut stack = vec![
        position(&p.emission),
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
    if let Some([low, high]) = p.velocity_box {
        stack.push(module(
            "init_velocity_box",
            &[("low", signed3(low)), ("high", signed3(high))],
        ));
    }
    if let Some(v) = &p.velocity_from {
        stack.push(module(
            "init_velocity_from_point",
            &[
                ("origin", f3(v.origin)),
                ("slowest", signed(v.speed[0])),
                ("fastest", signed(v.speed[1])),
            ],
        ));
    }
    // `rotate` spins from the drawn angle, so a spin needs one even when it is always 0.
    if p.angle_deg != [0.0; 2] || p.spin_deg != [0.0; 2] {
        let angle = |d: f64| Value::F32((d.clamp(-57_000.0, 57_000.0) as f32).to_radians());
        stack.push(module(
            "init_rotation",
            &[
                ("smallest", angle(p.angle_deg[0].min(p.angle_deg[1]))),
                ("largest", angle(p.angle_deg[0].max(p.angle_deg[1]))),
            ],
        ));
    }
    if let Some(alt) = p.color_alt {
        stack.push(module(
            "init_color",
            &[("low", rgba(p.color)), ("high", rgba(alt))],
        ));
    }
    if let Some(axes) = scale_axes(p) {
        stack.push(init_size(p, axes));
    }
    if let Some(f) = p.flipbook.as_ref().filter(|f| f.frames == IxFrames::Random) {
        stack.push(module(
            "init_frame",
            &[("frames", frames(f.columns, f.rows))],
        ));
    }
    // Last, so it keeps the velocity every module above added up to.
    if p.velocity_scale.is_some() {
        let world = Value::U32(u32::from(space == SimSpace::World));
        stack.push(module("keep_velocity", &[("world", world)]));
    }
    stack
}

fn position(emission: &IxEmission) -> ModuleUse {
    match emission {
        IxEmission::Point { offset } => module("spawn_point", &[("location", f3(*offset))]),
        IxEmission::Sphere {
            offset,
            radius,
            surface,
            coverage,
        } => module(
            "spawn_sphere",
            &[
                ("center", f3(*offset)),
                ("radius", Value::F32(radius.clamp(0.0, 1000.0) as f32)),
                ("surface", Value::U32(u32::from(*surface))),
                (
                    "coverage",
                    Value::Float2(
                        coverage
                            .unwrap_or([1.0; 2])
                            .map(|c| c.clamp(0.0, 1.0) as f32),
                    ),
                ),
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
            arc,
        } => module(
            "spawn_ring",
            &[
                ("center", f3(*offset)),
                ("axis", f3(*axis)),
                ("radius", length(*radius)),
                ("inner_radius", length(*inner_radius)),
                ("height", length(*height)),
                (
                    "arc",
                    Value::Float2(arc.unwrap_or([0.0, 1.0]).map(|c| c.clamp(0.0, 1.0) as f32)),
                ),
            ],
        ),
    }
}

/// The per-axis scale factors: the particles' own, else 1 when only the scale curve is per axis
/// (M21 21.75).
fn scale_axes(p: &IxParticles) -> Option<[[f64; 3]; 2]> {
    p.scale_axes
        .or_else(|| (!p.scale_curve_axes.is_empty()).then_some([[1.0; 3]; 2]))
}

/// `init_size` between the quad size at the lowest and highest scale, times the per-axis
/// factors: one draw when the axes are fixed, else one per axis (both ranges at once widen
/// into per-axis draws over their products).
fn init_size(p: &IxParticles, [low, high]: [[f64; 3]; 2]) -> ModuleUse {
    let at = |scale: f64, axes: [f64; 3]| {
        Value::Float2([0, 1].map(|i| (p.size[i] * scale * axes[i]).clamp(0.0, 1000.0) as f32))
    };
    let fixed_axes = low[..2] == high[..2];
    module(
        "init_size",
        &[
            ("smallest", at(p.scale[0], low)),
            ("largest", at(p.scale[1], high)),
            ("per_axis", Value::U32(u32::from(!fixed_axes))),
        ],
    )
}

pub(super) fn update_stack(
    p: &IxParticles,
    space: SimSpace,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> Vec<ModuleUse> {
    let mut out = Vec::new();
    // First: it sets the velocity from the spawn velocity, which this tick's forces then add to.
    if let Some(v) = &p.velocity_scale {
        out.push(scale_velocity(v));
    }
    out.push(module("gravity", &[("acceleration", f3(p.gravity))]));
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
    out.extend(p.forces.iter().map(force));
    let damping = (p.damping[0] + p.damping[1]) / 2.0;
    if damping > 0.0 {
        out.push(module(
            "drag",
            &[("coefficient", Value::F32(damping.clamp(0.0, 1000.0) as f32))],
        ));
    }
    if !p.speed_limit.is_empty() {
        out.push(limit_speed(&p.speed_limit));
    }
    if p.radial_speed != [0.0; 2] {
        out.push(radial_velocity(p, space));
    }
    if p.spin_deg != [0.0; 2] {
        out.push(spin(p.spin_deg));
    }
    if let Some(o) = &p.orbit {
        out.push(orbit(o, space));
    }
    // After every force: it overrides their pull by its strength.
    if let Some(f) = &p.follow {
        out.push(follow_emitter(f, space));
    }
    out.extend(color(p));
    out.extend(size(p));
    out.extend(flipbook_frame(p, at, ctx));
    if let Some(m) = &p.material_params {
        out.push(material_params(m));
    }
    out.push(module("kill_by_age", &[]));
    out
}

/// `scale_velocity` by the per-axis factor times the curve.
fn scale_velocity(v: &IxVelocityScale) -> ModuleUse {
    let at = |f: f64| Value::Float3(v.scale.map(|s| (s * f).clamp(-1000.0, 1000.0) as f32));
    let keys: Vec<(f64, Value)> = match v.curve.is_empty() {
        true => vec![(0.0, at(1.0))],
        false => v.curve.iter().map(|[t, f]| (*t, at(*f))).collect(),
    };
    keyed_module("scale_velocity", vec![("factor", keyed(&keys))])
}

/// `follow_emitter` towards the offset, through the emitter's transform when particles are in
/// the world (M21 21.56).
fn follow_emitter(f: &IxFollow, space: SimSpace) -> ModuleUse {
    module(
        "follow_emitter",
        &[
            ("strength", Value::F32(f.strength.clamp(0.0, 1.0) as f32)),
            ("offset", f3(f.offset)),
            ("follow", Value::U32(u32::from(space == SimSpace::World))),
        ],
    )
}

/// `orbit` round the circle, which moves with the emitter when particles are in the world.
fn orbit(o: &IxOrbit, space: SimSpace) -> ModuleUse {
    module(
        "orbit",
        &[
            ("center", f3(o.center)),
            ("radius", length(o.radius)),
            ("rate", signed(o.rate)),
            ("phase", signed(o.phase)),
            ("x_axis", f3(o.x_axis)),
            ("y_axis", f3(o.y_axis)),
            ("follow", Value::U32(u32::from(space == SimSpace::World))),
        ],
    )
}

/// `dynamic_parameter` following the four channels' keys (a curve at their union of times).
fn material_params(m: &IxMaterialParams) -> ModuleUse {
    let mut times: Vec<f64> = m.channels.iter().flatten().map(|[t, _]| *t).collect();
    times.sort_by(f64::total_cmp);
    times.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
    let value = |t: f64| {
        Value::Float4(std::array::from_fn(|i| {
            sample(&m.channels[i], t).clamp(-100_000.0, 100_000.0) as f32
        }))
    };
    let keys: Vec<(f64, Value)> = match times.as_slice() {
        [] => vec![(0.0, value(0.0))],
        _ => times.iter().map(|t| (*t, value(*t))).collect(),
    };
    keyed_module(
        "dynamic_parameter",
        vec![
            ("value", keyed(&keys)),
            ("life_channels", lit(Value::U32(u32::from(m.life_channels)))),
        ],
    )
}

/// `(age, value)` keys at `t`: linear between keys, the end values beyond them (none: 0).
fn sample(keys: &[[f64; 2]], t: f64) -> f64 {
    let (Some(first), Some(last)) = (keys.first(), keys.last()) else {
        return 0.0;
    };
    if t <= first[0] {
        return first[1];
    }
    for pair in keys.windows(2) {
        let ([a, va], [b, vb]) = (pair[0], pair[1]);
        if t <= b {
            let f = if b > a { (t - a) / (b - a) } else { 1.0 };
            return va + (vb - va) * f;
        }
    }
    last[1]
}

fn force(f: &IxParticleForce) -> ModuleUse {
    match f {
        IxParticleForce::Vortex {
            center,
            axis,
            strength,
            pull,
        } => module(
            "vortex_force",
            &[
                ("center", f3(*center)),
                ("axis", f3(*axis)),
                ("strength", signed(*strength)),
                ("pull", signed(*pull)),
            ],
        ),
        IxParticleForce::Attractor {
            target,
            strength,
            radius,
        } => module(
            "point_attractor",
            &[
                ("target", f3(*target)),
                ("strength", signed(*strength)),
                ("radius", length(*radius)),
            ],
        ),
        IxParticleForce::Plane {
            origin,
            normal,
            restitution,
            friction,
            size_reach,
            kill,
        } => {
            let mut args = vec![
                ("origin", f3(*origin)),
                ("normal", f3(*normal)),
                ("restitution", unit(*restitution)),
                ("friction", unit(*friction)),
                (
                    "size_reach",
                    Value::F32(size_reach.clamp(0.0, 100.0) as f32),
                ),
            ];
            args.extend(kill_on_contact(*kill));
            module("collide_plane", &args)
        }
        IxParticleForce::SceneDepth {
            restitution,
            friction,
            thickness,
            kill,
        } => {
            let mut args = vec![
                ("restitution", unit(*restitution)),
                ("friction", unit(*friction)),
            ];
            if *thickness > 0.0 {
                args.push(("thickness", length(*thickness)));
            }
            args.extend(kill_on_contact(*kill));
            module("collide_depth", &args)
        }
    }
}

/// `rotate` at a spin drawn per particle (radians per second).
fn spin([a, b]: [f64; 2]) -> ModuleUse {
    let rad = |d: f64| Value::F32((d.clamp(-57_000.0, 57_000.0) as f32).to_radians());
    let rate = match a == b {
        true => lit(rad(a)),
        false => ParamValue::Random {
            min: rad(a.min(b)),
            max: rad(a.max(b)),
        },
    };
    keyed_module("rotate", vec![("rate", rate)])
}

/// The colour over life: a drawn base colour scaled by the ramp, else the base colour times
/// each ramp stop.
fn color(p: &IxParticles) -> Option<ModuleUse> {
    if p.color_alt.is_none() {
        return Some(over_life("color_over_life", color_keys(p)));
    }
    let keys: Vec<(f64, Value)> = p
        .color_ramp
        .iter()
        .map(|s| (s.offset, rgba(s.color)))
        .collect();
    (!keys.is_empty()).then(|| keyed_module("scale_color", vec![("factor", keyed(&keys))]))
}

/// The size over life: a drawn base size scaled by the per-axis (or uniform) curve, else the
/// quad size at the mean scale times the curve.
fn size(p: &IxParticles) -> Option<ModuleUse> {
    if scale_axes(p).is_none() {
        return Some(over_life("size_over_life", size_keys(p)));
    }
    let factor = |x: f64, y: f64| Value::Float2([x, y].map(|f| f.clamp(0.0, 1000.0) as f32));
    let keys: Vec<(f64, Value)> = match p.scale_curve_axes.is_empty() {
        false => p
            .scale_curve_axes
            .iter()
            .map(|[t, x, y, _]| (*t, factor(*x, *y)))
            .collect(),
        true => p
            .scale_curve
            .iter()
            .map(|[t, f]| (*t, factor(*f, *f)))
            .collect(),
    };
    (!keys.is_empty()).then(|| keyed_module("scale_size", vec![("factor", keyed(&keys))]))
}

/// `flipbook_frame` for cells that advance: once over life, or looping at a rate (several
/// passes over life become a rate over the longest lifetime, reported).
fn flipbook_frame(p: &IxParticles, at: &SourceRef, ctx: &mut Ctx<'_>) -> Option<ModuleUse> {
    let f = p.flipbook.as_ref()?;
    let count = f.columns.max(1).saturating_mul(f.rows.max(1)).min(4096);
    let rate = match f.frames {
        IxFrames::Random | IxFrames::First => return None,
        IxFrames::OverLife(passes) if (passes - 1.0).abs() < 1e-6 => 0.0,
        IxFrames::OverLife(passes) => {
            ctx.report(entry(
                Severity::Approximated,
                C,
                at.clone(),
                "flipbook",
                format!(
                    "{passes} flipbook passes over each life play at a fixed rate over the \
                     longest lifetime"
                ),
            ));
            passes * f64::from(count) / p.lifetime.max(1e-3)
        }
        IxFrames::PerSecond(rate) => rate,
    };
    Some(module(
        "flipbook_frame",
        &[
            ("frames", Value::U32(count)),
            ("rate", Value::F32(rate.clamp(0.0, 1000.0) as f32)),
        ],
    ))
}

fn frames(columns: u32, rows: u32) -> Value {
    Value::U32(columns.max(1).saturating_mul(rows.max(1)).min(4096))
}

/// `limit_speed` following the limit's `(age, speed)` keys.
fn limit_speed(keys: &[[f64; 2]]) -> ModuleUse {
    let keys: Vec<(f64, Value)> = keys.iter().map(|[t, v]| (*t, length(*v))).collect();
    keyed_module("limit_speed", vec![("limit", keyed(&keys))])
}

/// `radial_velocity`: a speed drawn per particle, scaled by the curve, from a pivot that moves
/// with the emitter when particles are simulated in the world.
fn radial_velocity(p: &IxParticles, space: SimSpace) -> ModuleUse {
    let [a, b] = p.radial_speed;
    let speed = match a == b {
        true => lit(signed(a)),
        false => ParamValue::Random {
            min: signed(a.min(b)),
            max: signed(a.max(b)),
        },
    };
    let curve: Vec<(f64, Value)> = p
        .radial_curve
        .iter()
        .map(|[t, v]| (*t, signed(*v)))
        .collect();
    let factor = match curve.is_empty() {
        true => lit(Value::F32(1.0)),
        false => keyed(&curve),
    };
    keyed_module(
        "radial_velocity",
        vec![
            ("pivot", lit(f3(p.velocity_pivot))),
            (
                "follow",
                lit(Value::U32(u32::from(space == SimSpace::World))),
            ),
            ("speed", speed),
            ("scale", factor),
        ],
    )
}

fn lit(v: Value) -> ParamValue {
    ParamValue::Lit(v)
}

fn module(name: &str, args: &[(&str, Value)]) -> ModuleUse {
    keyed_module(name, args.iter().map(|(k, v)| (*k, lit(*v))).collect())
}

/// A built-in module use with arguments that need not be literals.
fn keyed_module(name: &str, args: Vec<(&str, ParamValue)>) -> ModuleUse {
    ModuleUse {
        module: format!("builtin:vfx-module/{name}"),
        args: args.into_iter().map(|(k, v)| (k.to_owned(), v)).collect(),
    }
}

/// A literal for one key, else a curve through the keys.
fn keyed(keys: &[(f64, Value)]) -> ParamValue {
    match keys {
        [(_, v)] => lit(*v),
        _ => ParamValue::Curve(curve_text(keys)),
    }
}

/// A collider's `kill` argument, when set (unset keeps the module's bounce default).
fn kill_on_contact(kill: bool) -> Option<(&'static str, Value)> {
    kill.then_some(("kill", Value::U32(1)))
}

fn f3(v: [f64; 3]) -> Value {
    Value::Float3(v.map(|x| x as f32))
}

fn signed3(v: [f64; 3]) -> Value {
    Value::Float3(v.map(|x| x.clamp(-1000.0, 1000.0) as f32))
}

fn length(v: f64) -> Value {
    Value::F32(v.clamp(0.0, 1000.0) as f32)
}

fn signed(v: f64) -> Value {
    Value::F32(v.clamp(-1000.0, 1000.0) as f32)
}

fn unit(v: f64) -> Value {
    Value::F32(v.clamp(0.0, 1.0) as f32)
}

fn rgba(c: [f64; 4]) -> Value {
    Value::Float4(c.map(|x| x.clamp(0.0, 1000.0) as f32))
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
    keyed_module(name, args)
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
            Value::Float3(c) => c.iter().map(|x| format!("{x:?}")).collect(),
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
