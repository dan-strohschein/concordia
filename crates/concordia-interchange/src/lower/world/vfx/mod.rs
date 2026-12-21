//! Particles → Sparx: each emitter (or each emitter of a particle system) becomes an emitter of
//! a generated `.vfx.ron` built from Sparx's built-in modules, played by a `VfxEffect`. Colour
//! ramps and scale curves past a start and an end become `Curve` arguments sampled over each
//! particle's age.

mod draw;
mod stacks;

use std::collections::BTreeMap;

use concordia_assets::AssetRef;
use concordia_sparx::engine::VfxEffect;
use concordia_sparx::format::{
    Bounds, Emitter, ParamValue, SimSpace, SourceEvent, SpawnRule, Value,
};
use concordia_sparx::{Effect, write_effect};

use concordia_core::id::AssetId;

use super::super::ctx::{Ctx, entry, source};
use super::super::entity::{Lowered, Refs, named, not_mapped};
use super::super::names::unique_slugs;
use super::super::{PlannedAsset, PlannedContent, PlannedFile};
use crate::model::{IxEffect, IxParticles, IxSpawn, IxSpawnEvent};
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

/// A `VfxEffect` playing one generated effect holding every emitter of `emitters`, or the
/// effect saved as its own resource when it is that one (reported there, M21 21.76).
pub(crate) fn system(
    emitters: &[IxParticles],
    playing: bool,
    name: &str,
    refs: &Refs<'_, '_>,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> Lowered {
    let shared = refs
        .effects
        .iter()
        .find(|e| e.system.emitters == emitters)
        .and_then(|e| ctx.id::<AssetId>("asset", e.id.as_str()).ok());
    let id = match shared {
        Some(id) => Some(id),
        None => match generated(emitters, name, refs, at, ctx) {
            Ok(id) => id,
            Err(invalid) => return invalid,
        },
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
        prewarm: true,
    })])
}

/// The id of a generated effect holding every emitter of `emitters` (`None`: no id); the
/// node's lowering when it is invalid.
fn generated(
    emitters: &[IxParticles],
    name: &str,
    refs: &Refs<'_, '_>,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> Result<Option<AssetId>, Lowered> {
    let effect = effect_of(emitters, refs, at, ctx);
    match write_effect(&effect) {
        Ok(text) => Ok(ctx.generate("vfx", name, "vfx.ron", text)),
        Err(e) => Err(not_mapped(entry(
            Severity::Blocked,
            C,
            at.clone(),
            "effect",
            format!("the generated effect is invalid ({e})"),
        ))),
    }
}

/// The Sparx effect holding every emitter of `emitters`; it warms up for the longest warmup
/// any emitter asks for (Niagara's warmup is the system's).
fn effect_of(
    emitters: &[IxParticles],
    refs: &Refs<'_, '_>,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> Effect {
    let mut keys: Vec<String> = Vec::new();
    for (index, p) in emitters.iter().enumerate() {
        let taken: BTreeMap<String, ()> = keys.iter().map(|k| (k.clone(), ())).collect();
        keys.push(emitter_key(p, index, &taken));
    }
    // A source by its emitter name: its Sparx key and position in `emitters`.
    let sources: BTreeMap<&str, usize> = emitters
        .iter()
        .enumerate()
        .rev()
        .map(|(i, p)| (p.name.as_str(), i))
        .collect();
    let source_of = |p: &IxParticles| match &p.spawn {
        Some(IxSpawn::FromEmitter { emitter, .. }) => sources.get(emitter.as_str()).copied(),
        _ => None,
    };
    let spaces: Vec<SimSpace> = emitters.iter().map(sim_space).collect();
    let mut lowered = BTreeMap::new();
    for (index, p) in emitters.iter().enumerate() {
        // Spawning at another emitter's particles: in that emitter's space.
        let source = source_of(p).filter(|s| *s != index);
        let space = source.map_or(spaces[index], |s| spaces[s]);
        let source = source.map(|s| keys[s].as_str());
        lowered.insert(
            keys[index].clone(),
            emitter(p, space, source, refs, at, ctx),
        );
    }
    let warmup = emitters.iter().map(|p| p.warmup).fold(0.0, f64::max);
    if emitters.iter().any(|p| (p.warmup - warmup).abs() > 1e-6) {
        ctx.report(entry(
            Severity::Approximated,
            C,
            at.clone(),
            "warmup",
            format!(
                "the effect warms up for its longest emitter warmup, {warmup} s, as one system"
            ),
        ));
    }
    Effect {
        version: 1,
        params: BTreeMap::new(),
        emitters: lowered,
        warmup: (warmup > 0.0).then(|| ctx.clamp(C, at, "warmup", warmup, (1e-3, 60.0))),
    }
}

/// Each particle system saved as its own resource → `<dest>/effects/<name>.vfx.ron`, an
/// imported effect registered under the resource's path, so scripts play it by that path
/// (Niagara's `SpawnSystemAtLocation` of a system asset).
pub(crate) fn effect_files(
    effects: &[IxEffect],
    refs: &Refs<'_, '_>,
    ctx: &mut Ctx<'_>,
) -> Vec<PlannedFile> {
    let names = unique_slugs(effects.iter().map(|e| e.name.as_str()));
    let mut out = Vec::new();
    for (e, name) in effects.iter().zip(names) {
        let at = source("", e.id.as_str(), "");
        let effect = effect_of(&e.system.emitters, refs, &at, ctx);
        let written = write_effect(&effect).map_err(|err| err.to_string());
        let id = ctx
            .id::<AssetId>("asset", e.id.as_str())
            .map_err(|err| err.to_string());
        match (written, id) {
            (Ok(text), Ok(id)) => out.push(PlannedFile {
                path: format!("{}/effects/{name}.vfx.ron", ctx.opts.dest),
                content: PlannedContent::Text(text),
                asset: Some(PlannedAsset { id, settings: None }),
                origin: Some(e.id.as_str().to_owned()),
            }),
            (Err(why), _) | (_, Err(why)) => {
                ctx.report(entry(
                    Severity::Blocked,
                    C,
                    at,
                    "effect",
                    format!("the effect is not written ({why})"),
                ));
            }
        }
    }
    out
}

/// The emitter's Sparx name: its own made valid (`[A-Za-z0-9_-]`), else `main` for the first
/// and `emitter_<n>` after; a taken name gets a `_<n>` suffix.
fn emitter_key<V>(p: &IxParticles, index: usize, taken: &BTreeMap<String, V>) -> String {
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

/// The emitter `p` in `sim_space`; `source` is the Sparx key of the emitter it spawns at
/// (`IxSpawn::FromEmitter`, found in the system).
fn emitter(
    p: &IxParticles,
    sim_space: SimSpace,
    source: Option<&str>,
    refs: &Refs<'_, '_>,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> Emitter {
    let lifetime = ctx.clamp(C, at, "lifetime", p.lifetime, (1e-3, 3600.0));
    let (spawn, duration) = match &p.spawn {
        Some(rule) => spawn_rule(rule, source, at, ctx),
        None => spawn(p, lifetime, at, ctx),
    };
    Emitter {
        capacity: p.amount.clamp(1, 4_194_304),
        sim_space,
        bounds: bounds(p),
        spawn,
        attributes: stacks::attributes(p),
        spawn_stack: stacks::spawn_stack(p, lifetime, sim_space),
        update_stack: stacks::update_stack(p, sim_space),
        renderers: vec![draw::renderer(p, refs, at, ctx)],
        duration,
        delay: (p.delay > 0.0).then(|| ctx.clamp(C, at, "delay", p.delay, (0.0, 3600.0))),
        cull: None,
        time_scale: p
            .time_scale
            .filter(|s| (s - 1.0).abs() > 1e-9)
            .map(|s| ctx.clamp(C, at, "time_scale", s, (1e-3, 1000.0))),
    }
}

/// Local when the particles move with the node, else the world (Niagara's Local Space off):
/// forces placed relative to the node then follow its transform (M21 21.94).
fn sim_space(p: &IxParticles) -> SimSpace {
    match p.local_coords {
        true => SimSpace::Local,
        false => SimSpace::World,
    }
}

/// The most bursts a looping explosive emitter's cycle becomes.
const CYCLE_BURSTS: u32 = 256;

/// Bursts a second, at most, in a looping explosive emitter's spawning window: closer ones fall
/// in the same 60 Hz frame anyway.
const BURSTS_PER_SECOND: f32 = 60.0;

/// A one-shot, fully explosive emitter is one burst; a looping explosive one repeats its cycle's
/// bursts; anything else spawns at a rate (amount per lifetime), stopping after one lifetime
/// when one-shot.
fn spawn(
    p: &IxParticles,
    lifetime: f32,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> (Vec<SpawnRule>, Option<f32>) {
    if p.one_shot && p.explosiveness >= 1.0 {
        return (vec![burst(p.amount)], None);
    }
    let jitter = p.randomness.clamp(0.0, 1.0) as f32;
    if p.one_shot && p.explosiveness > 0.0 {
        // One cycle's particles spawn evenly over its first (1 - explosiveness).
        let window = lifetime * (1.0 - p.explosiveness as f32);
        return (
            vec![jittered(p.amount as f32 / window, jitter)],
            Some(window),
        );
    }
    if p.explosiveness > 0.0 {
        if jitter > 0.0 {
            burst_slip(p, lifetime, jitter, at, ctx);
        }
        return (cycle_bursts(p, lifetime, at, ctx), None);
    }
    (
        vec![jittered(p.amount as f32 / lifetime, jitter)],
        p.one_shot.then_some(lifetime),
    )
}

/// A looping explosive emitter's emission randomness, which its bursts don't apply: each
/// particle's slip is at most `jitter` of its slot (the spawning window over `amount`). Info when
/// that is within the 60 Hz frame the bursts already group particles by, else Approximated; both
/// give the bound.
fn burst_slip(p: &IxParticles, lifetime: f32, jitter: f32, at: &SourceRef, ctx: &mut Ctx<'_>) {
    let window = lifetime * (1.0 - p.explosiveness.clamp(0.0, 1.0) as f32);
    let slip = jitter * window / p.amount.max(1) as f32;
    let within = slip <= 1.0 / BURSTS_PER_SECOND;
    let (severity, why) = match within {
        true => (Severity::Info, "within the 60 Hz frame its burst spawns in"),
        false => (
            Severity::Approximated,
            "past the frame; the bursts spawn on time",
        ),
    };
    ctx.report(entry(
        severity,
        C,
        at.clone(),
        "randomness",
        format!(
            "a looping explosive emitter's emission randomness slips each particle by at most \
             {:.2} ms, {why}",
            slip * 1000.0
        ),
    ));
}

/// A looping explosive emitter's cycle (one lifetime): its `amount` particles spawn evenly over
/// the cycle's first (1 − explosiveness), as bursts repeating every cycle (Niagara's Spawn Burst
/// Instantaneous in a looping emitter; M21 21.75). Particles closer than a 60 Hz frame share a
/// burst; past `CYCLE_BURSTS` bursts a cycle they spawn in that many even groups, reported.
fn cycle_bursts(
    p: &IxParticles,
    lifetime: f32,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> Vec<SpawnRule> {
    let window = lifetime * (1.0 - p.explosiveness.clamp(0.0, 1.0) as f32);
    let frames = (window * BURSTS_PER_SECOND)
        .ceil()
        .clamp(1.0, CYCLE_BURSTS as f32) as u32;
    let groups = p.amount.clamp(1, frames);
    if groups == CYCLE_BURSTS && groups < p.amount {
        ctx.report(entry(
            Severity::Approximated,
            C,
            at.clone(),
            "explosiveness",
            format!(
                "a looping emitter's {} particles a cycle spawn in {groups} even bursts, not one \
                 at a time",
                p.amount
            ),
        ));
    }
    let amount = u64::from(p.amount);
    let share = |j: u32| amount * u64::from(j) / u64::from(groups);
    (0..groups)
        .map(|j| SpawnRule::Burst {
            at: window * j as f32 / groups as f32,
            count: (share(j + 1) - share(j)) as u32,
            every: Some(lifetime),
            most: None,
        })
        .collect()
}

/// An explicit spawn rule; a repeating burst repeats in Sparx too (Niagara's looping burst), a
/// random count draws per firing, and spawning at another emitter's particles needs `source`,
/// its Sparx key (none: it spawns nothing, reported).
fn spawn_rule(
    rule: &IxSpawn,
    source: Option<&str>,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> (Vec<SpawnRule>, Option<f32>) {
    match rule {
        IxSpawn::Burst { count, every, most } => {
            let every = every.map(|e| ctx.clamp(C, at, "spawn_every", e, (1e-3, 3600.0)));
            let rule = SpawnRule::Burst {
                at: 0.0,
                count: *count,
                every,
                most: most.filter(|m| m > count),
            };
            (vec![rule], None)
        }
        IxSpawn::FromEmitter { emitter, count, on } => match source {
            Some(source) => {
                let rule = SpawnRule::FromParticles {
                    emitter: source.to_owned(),
                    count: (*count).clamp(1, 64),
                    on: source_event(*on),
                };
                (vec![rule], None)
            }
            None => {
                ctx.report(entry(
                    Severity::Dropped,
                    C,
                    at.clone(),
                    "spawn_source",
                    format!(
                        "the system has no emitter `{emitter}` to spawn from; it spawns nothing"
                    ),
                ));
                (Vec::new(), None)
            }
        },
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
    SpawnRule::Burst {
        at: 0.0,
        count,
        every: None,
        most: None,
    }
}

fn rate(per_second: f32) -> SpawnRule {
    jittered(per_second, 0.0)
}

/// A rate whose particles' spawn times slip later by up to `jitter` of the interval.
fn jittered(per_second: f32, jitter: f32) -> SpawnRule {
    SpawnRule::Rate {
        per_second: ParamValue::Lit(Value::F32(per_second)),
        jitter,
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

/// The Sparx source event of an interchange spawn event (M21 21.56).
fn source_event(on: IxSpawnEvent) -> SourceEvent {
    match on {
        IxSpawnEvent::Location => SourceEvent::Location,
        IxSpawnEvent::Death => SourceEvent::Death,
        IxSpawnEvent::Collision => SourceEvent::Collision,
    }
}
