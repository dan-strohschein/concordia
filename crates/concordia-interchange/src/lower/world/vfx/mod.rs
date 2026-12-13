//! Particles → Sparx: each emitter (or each emitter of a particle system) becomes an emitter of
//! a generated `.vfx.ron` built from Sparx's built-in modules, played by a `VfxEffect`. Colour
//! ramps and scale curves past a start and an end become `Curve` arguments sampled over each
//! particle's age.

mod draw;
mod stacks;

use std::collections::BTreeMap;

use concordia_assets::AssetRef;
use concordia_sparx::engine::VfxEffect;
use concordia_sparx::format::{Bounds, Emitter, ParamValue, SimSpace, SpawnRule, Value};
use concordia_sparx::{Effect, write_effect};

use super::super::ctx::{Ctx, entry};
use super::super::entity::{Lowered, Refs, named, not_mapped};
use crate::model::{IxParticles, IxSpawn};
use crate::report::{ReportCategory, Severity, SourceRef};

const C: ReportCategory = ReportCategory::Effects;

/// A `VfxEffect` playing the generated one-emitter effect.
pub(crate) fn particles(
    p: &IxParticles,
    name: &str,
    refs: &Refs<'_, '_>,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> Lowered {
    system(std::slice::from_ref(p), p.emitting, name, refs, at, ctx)
}

/// A `VfxEffect` playing one generated effect holding every emitter of `emitters`.
pub(crate) fn system(
    emitters: &[IxParticles],
    playing: bool,
    name: &str,
    refs: &Refs<'_, '_>,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> Lowered {
    let mut lowered = BTreeMap::new();
    for (index, p) in emitters.iter().enumerate() {
        let key = emitter_key(p, index, &lowered);
        lowered.insert(key, emitter(p, refs, at, ctx));
    }
    let effect = Effect {
        version: 1,
        params: BTreeMap::new(),
        emitters: lowered,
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
        playing,
        params: BTreeMap::new(),
        seed: None,
        cull: Default::default(),
        finish: Default::default(),
    })])
}

/// The emitter's Sparx name: its own made valid (`[A-Za-z0-9_-]`), else `main` for the first
/// and `emitter_<n>` after; a taken name gets a `_<n>` suffix.
fn emitter_key(p: &IxParticles, index: usize, taken: &BTreeMap<String, Emitter>) -> String {
    let own: String = p
        .name
        .chars()
        .map(
            |c| match c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                true => c,
                false => '_',
            },
        )
        .collect();
    let base = match (own.is_empty(), index) {
        (false, _) => own,
        (true, 0) => "main".to_owned(),
        (true, n) => format!("emitter_{n}"),
    };
    let mut key = base.clone();
    let mut n = 2;
    while taken.contains_key(&key) {
        key = format!("{base}_{n}");
        n += 1;
    }
    key
}

fn emitter(p: &IxParticles, refs: &Refs<'_, '_>, at: &SourceRef, ctx: &mut Ctx<'_>) -> Emitter {
    let lifetime = ctx.clamp(C, at, "lifetime", p.lifetime, (1e-3, 3600.0));
    let (spawn, duration) = match &p.spawn {
        Some(rule) => spawn_rule(rule, at, ctx),
        None => spawn(p, lifetime, at, ctx),
    };
    let sim_space = sim_space(p, at, ctx);
    Emitter {
        capacity: p.amount.clamp(1, 4_194_304),
        sim_space,
        bounds: bounds(p),
        spawn,
        attributes: stacks::attributes(p),
        spawn_stack: stacks::spawn_stack(p, lifetime),
        update_stack: stacks::update_stack(p, sim_space, at, ctx),
        renderers: vec![draw::renderer(p, refs, at, ctx)],
        duration,
        delay: (p.delay > 0.0).then(|| ctx.clamp(C, at, "delay", p.delay, (0.0, 3600.0))),
        cull: None,
    }
}

/// Local when the particles move with the node; world particles under forces placed relative
/// to the node simulate locally too (Sparx places them in the simulation space), reported.
fn sim_space(p: &IxParticles, at: &SourceRef, ctx: &mut Ctx<'_>) -> SimSpace {
    if p.local_coords {
        return SimSpace::Local;
    }
    if !p.forces.is_empty() {
        ctx.report(entry(
            Severity::Approximated,
            C,
            at.clone(),
            "local_coords",
            "world-space particles under forces placed relative to the emitter simulate in its \
             space, so they move with it",
        ));
        return SimSpace::Local;
    }
    SimSpace::World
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
        return (vec![burst(p.amount)], None);
    }
    if p.one_shot && p.explosiveness > 0.0 {
        // One cycle's particles spawn evenly over its first (1 - explosiveness).
        let window = lifetime * (1.0 - p.explosiveness as f32);
        return (vec![rate(p.amount as f32 / window)], Some(window));
    }
    if p.explosiveness > 0.0 {
        ctx.report(entry(
            Severity::Approximated,
            C,
            at.clone(),
            "explosiveness",
            format!(
                "a looping emitter's explosiveness {} has no Sparx rule; particles spawn at a steady rate",
                p.explosiveness
            ),
        ));
    }
    (
        vec![rate(p.amount as f32 / lifetime)],
        p.one_shot.then_some(lifetime),
    )
}

/// An explicit spawn rule: a repeating burst is one burst then a steady rate of the same count
/// per period (exact for one particle a burst; larger bursts spread out, reported).
fn spawn_rule(rule: &IxSpawn, at: &SourceRef, ctx: &mut Ctx<'_>) -> (Vec<SpawnRule>, Option<f32>) {
    match rule {
        IxSpawn::Burst { count, every: None } => (vec![burst(*count)], None),
        IxSpawn::Burst {
            count,
            every: Some(every),
        } => {
            let period = ctx.clamp(C, at, "spawn_every", *every, (1e-3, 3600.0));
            if *count > 1 {
                ctx.report(entry(
                    Severity::Approximated,
                    C,
                    at.clone(),
                    "spawn_every",
                    format!(
                        "Sparx has no repeating burst: after the first, each {period} s burst's \
                         {count} particles spawn evenly over the period"
                    ),
                ));
            }
            (vec![burst(*count), rate(*count as f32 / period)], None)
        }
        IxSpawn::Rate {
            per_second,
            duration,
        } => {
            let per_second = ctx.clamp(C, at, "spawn_rate", *per_second, (0.0, 1e6));
            let duration = duration.map(|d| ctx.clamp(C, at, "spawn_duration", d, (1e-3, 3600.0)));
            (vec![rate(per_second)], duration)
        }
    }
}

fn burst(count: u32) -> SpawnRule {
    SpawnRule::Burst { at: 0.0, count }
}

fn rate(per_second: f32) -> SpawnRule {
    SpawnRule::Rate {
        per_second: ParamValue::Lit(Value::F32(per_second)),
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
