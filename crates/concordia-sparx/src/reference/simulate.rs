//! `simulate`: the CPU reference simulator, a test oracle for 11.6's GPU passes (never a runtime
//! path). It runs the built-in modules' Rust mirrors in `f32` with the same RNG, steps particles
//! as the generated glue does, and keeps the same alive and dead lists as the GPU passes, so a
//! GPU run can be compared particle by particle (by `Id`), list order included.
//!
//! Per step, per emitter (ADR-0241 item 2): the rules' spawn count ([`crate::sim::spawn_count`])
//! plus any bursts, clamped to free slots (the excess counted in `dropped`); each new particle
//! takes the dead list's top slot (the dead list is a stack, slots `0, 1, 2, …` first), gets
//! `Id` = the spawn counter (wrapping) and runs the Spawn stack with every attribute at zero;
//! then every listed particle (survivors in order, then the new ones) runs the Update step: age
//! by `dt`, the Update stack, move by `velocity * dt`. Survivors keep their order; kills are
//! pushed on the dead list in list order.
//!
//! Data interfaces (11.10b): modules and arguments see the registry's CPU mirrors over
//! `ReferenceRun::instance` and `::frame`; `PerDistance` spawns over the distance between the
//! instance's transform last tick and this tick, every step.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::codegen::{EmitterSource, KernelInputs, layout_for};
use crate::contract::{ALIVE, COLLIDED};
use crate::engine::fixed_seed;
use crate::format::{
    AttrType, Effect, Emitter, ModuleUse, ParamValue, SimSpace, SourceEvent, Value,
};
use crate::interface::{
    CurveInterface, CurveMirror, EmitterResources, FrameData, FrameInputs, InstanceInputs,
    InterfaceRegistry, MirrorSet, TextureInterface, TransformInterface, TransformMirror,
};
use crate::layout::{AttributeLayout, Builtin};
use crate::module::{BUILTIN_PREFIX, ModuleDescriptor, builtin_module, read_module};
use crate::reference::modules::{
    MirrorCtx, ModuleMirror, ReferenceError, module_mirror, run_module,
};
use crate::reference::random::{
    RandomKey, sparx_argument_between, sparx_argument_between_i32, sparx_argument_random,
};
use crate::sim::{SpawnInputs, StepWindow, instance_params, spawn_count, spawn_placement};

/// How the reference runs an effect.
#[derive(Debug, Clone, PartialEq)]
pub struct ReferenceRun {
    /// Particle steps to simulate.
    pub ticks: u32,
    /// Seconds per step.
    pub dt: f32,
    /// The tick number of the first step (`ctx.tick`); later steps count up from it.
    pub first_tick: u32,
    /// The effect's fixed seed (`VfxEffect::seed`): emitter `e`'s instance seed is
    /// `engine::fixed_seed(seed, e)`.
    pub seed: u64,
    /// Parameter overrides (`VfxEffect::params`).
    pub params: BTreeMap<String, ParamValue>,
    /// Every emitter's spawn counter before the first step (the first particle's `Id`).
    pub first_id: u32,
    /// The instance's data interface inputs for every step (its transform this tick and last
    /// tick: `PerDistance` spawns over the distance between them each step).
    pub instance: InstanceInputs,
    /// The frame's data interface inputs (depth, clipmap, CPU textures, curve assets).
    pub frame: FrameData,
}

impl ReferenceRun {
    /// `ticks` steps of 1/60 s from tick 1, seed 0, no overrides, ids from 0.
    pub fn new(ticks: u32) -> Self {
        Self {
            ticks,
            dt: 1.0 / 60.0,
            first_tick: 1,
            seed: 0,
            params: BTreeMap::new(),
            first_id: 0,
            instance: InstanceInputs::default(),
            frame: FrameData::default(),
        }
    }
}

/// The five per-instance counters the GPU keeps (ADR-0241 item 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counters {
    /// Particles alive.
    pub alive: u32,
    /// Free slots.
    pub dead: u32,
    /// The spawn counter: the next particle's `Id` (wrapping).
    pub spawned: u32,
    /// Particles killed so far.
    pub killed: u32,
    /// Spawns refused for want of a free slot so far.
    pub dropped: u32,
}

/// One live particle: its pool slot and every attribute of the emitter's layout.
#[derive(Debug, Clone, PartialEq)]
pub struct Particle {
    /// Its slot in the instance's pool.
    pub slot: u32,
    /// Attribute values by name.
    pub attributes: BTreeMap<String, Value>,
}

impl Particle {
    /// Its `Id`.
    pub fn id(&self) -> u32 {
        match self.attributes.get(Builtin::Id.name()) {
            Some(Value::U32(id)) => *id,
            _ => 0,
        }
    }
}

/// One emitter's state: its live particles in alive-list order, its dead list and counters.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EmitterParticles {
    /// Live particles, in alive-list order.
    pub particles: Vec<Particle>,
    /// Free slots, bottom of the stack first (the next spawn takes the last).
    pub dead: Vec<u32>,
    /// The counters.
    pub counters: Counters,
}

/// Every emitter's particles after a run.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ParticleSet {
    /// By emitter name.
    pub emitters: BTreeMap<String, EmitterParticles>,
}

/// Runs `effect` for `run.ticks` steps from empty pools.
pub fn simulate(effect: &Effect, run: &ReferenceRun) -> Result<ParticleSet, ReferenceError> {
    let mut sim = ReferenceSim::new(effect, run)?;
    for _ in 0..run.ticks {
        sim.step(&BTreeMap::new())?;
    }
    Ok(sim.particles())
}

/// A module of a stack, resolved: its descriptor, mirror and arguments.
#[derive(Debug, Clone)]
struct Resolved {
    descriptor: ModuleDescriptor,
    mirror: &'static ModuleMirror,
    args: BTreeMap<String, ParamValue>,
}

/// One emitter's reference state.
#[derive(Debug, Clone)]
struct EmitterSim {
    emitter: Emitter,
    seed: u64,
    layout: AttributeLayout,
    spawn: Vec<Resolved>,
    update: Vec<Resolved>,
    /// The data interfaces' mirrors its modules and arguments use.
    mirrors: Arc<MirrorSet>,
    /// Slots of its `Curve` and `Texture` arguments.
    resources: EmitterResources,
    /// Metres the instance moves each step.
    stride: f64,
    /// Metres travelled so far.
    travelled: f64,
    slots: Vec<BTreeMap<String, Value>>,
    alive: Vec<u32>,
    dead: Vec<u32>,
    /// Slots killed in the last step, in list order (M21 21.52: death events).
    died: Vec<u32>,
    /// Slots that touched a collider in the last step, in list order (M21 21.56: collision events).
    collided: Vec<u32>,
    counters: Counters,
}

/// The reference simulator stepped one particle step at a time.
#[derive(Debug, Clone)]
pub struct ReferenceSim {
    effect: Effect,
    run: ReferenceRun,
    params: BTreeMap<String, Value>,
    emitters: BTreeMap<String, EmitterSim>,
    dt: f32,
    tick: u32,
    time: f64,
}

impl ReferenceSim {
    /// Empty pools for every emitter of `effect`; only built-in modules can be mirrored.
    pub fn new(effect: &Effect, run: &ReferenceRun) -> Result<Self, ReferenceError> {
        if !(run.dt.is_finite() && run.dt > 0.0) {
            return Err(ReferenceError::Unsupported {
                what: format!("a step of {} s", run.dt),
            });
        }
        let params =
            instance_params(effect, &run.params).map_err(|e| unsupported(e.to_string()))?;
        let inputs = KernelInputs::builtins();
        let mut emitters = BTreeMap::new();
        for (name, emitter) in &effect.emitters {
            let source = EmitterSource {
                effect_path: "reference",
                effect,
                emitter: name,
            };
            let layout = layout_for(&source, &inputs).map_err(|d| unsupported(describe(&d)))?;
            let capacity = emitter.capacity;
            let blank = blank(&layout);
            let spawn = resolve_stack(&emitter.spawn_stack)?;
            let update = resolve_stack(&emitter.update_stack)?;
            let stride = transform_of(run).travelled();
            let mut sim = EmitterSim {
                seed: fixed_seed(run.seed, name),
                spawn,
                update,
                mirrors: Arc::new(MirrorSet::default()),
                resources: EmitterResources::of(emitter),
                stride: f64::from(stride),
                travelled: 0.0,
                slots: vec![blank; capacity as usize],
                alive: Vec::new(),
                dead: (0..capacity).rev().collect(),
                died: Vec::new(),
                collided: Vec::new(),
                counters: Counters {
                    dead: capacity,
                    spawned: run.first_id,
                    ..Counters::default()
                },
                emitter: emitter.clone(),
                layout,
            };
            sim.mirrors = Arc::new(mirrors(effect, name, &sim, run)?);
            emitters.insert(name.clone(), sim);
        }
        Ok(Self {
            effect: effect.clone(),
            run: run.clone(),
            params,
            emitters,
            dt: run.dt,
            tick: run.first_tick,
            time: 0.0,
        })
    }

    /// Moves the instance: later steps see `instance` (its transform this tick and last tick,
    /// as the GPU sees each frame's inputs), for spawning, `PerDistance` and every mirror.
    pub fn set_instance(&mut self, instance: InstanceInputs) -> Result<(), ReferenceError> {
        self.run.instance = instance;
        for (name, sim) in &mut self.emitters {
            sim.mirrors = Arc::new(mirrors(&self.effect, name, sim, &self.run)?);
            sim.stride = f64::from(transform_of(&self.run).travelled());
        }
        Ok(())
    }

    /// One particle step, with `bursts` extra particles per emitter (`VfxBurst`s due now).
    pub fn step(&mut self, bursts: &BTreeMap<String, u32>) -> Result<(), ReferenceError> {
        let window = StepWindow {
            start: self.time,
            end: self.time + f64::from(self.dt),
        };
        let step = Step {
            dt: self.dt,
            tick: self.tick,
            window,
            params: &self.params,
        };
        step_all(&mut self.emitters, &step, bursts, true)?;
        self.time = window.end;
        self.tick = self.tick.wrapping_add(1);
        Ok(())
    }

    /// The effect's warmup (`Effect::warmup`), as the GPU runs it before an instance's first
    /// step: `format::warmup_steps` still steps whose ticks count back from the next step's.
    pub fn warm_up(&mut self) -> Result<(), ReferenceError> {
        let Some((n, dt)) = crate::format::warmup_steps(self.effect.warmup) else {
            return Ok(());
        };
        for k in 0..n {
            let window = StepWindow {
                start: self.time,
                end: self.time + f64::from(dt),
            };
            let step = Step {
                dt,
                tick: self.tick.wrapping_sub(n - k),
                window,
                params: &self.params,
            };
            step_all(&mut self.emitters, &step, &BTreeMap::new(), false)?;
            self.time = window.end;
        }
        Ok(())
    }

    /// The emitter time simulated so far, in seconds.
    pub fn time(&self) -> f64 {
        self.time
    }

    /// A snapshot of every emitter.
    pub fn particles(&self) -> ParticleSet {
        ParticleSet {
            emitters: self
                .emitters
                .iter()
                .map(|(name, sim)| (name.clone(), sim.snapshot()))
                .collect(),
        }
    }
}

/// What every emitter shares in one step.
struct Step<'a> {
    dt: f32,
    tick: u32,
    window: StepWindow,
    params: &'a BTreeMap<String, Value>,
}

impl Step<'_> {
    /// The step in the time of an emitter running `scale` times as fast (`Emitter::time_scale`).
    fn scaled(&self, scale: f32) -> Self {
        let s = f64::from(scale);
        Step {
            dt: self.dt * scale,
            window: StepWindow {
                start: self.window.start * s,
                end: self.window.end * s,
            },
            ..*self
        }
    }
}

/// A source particle a sourced emitter spawns at: its position and `Id`.
type SourceParticle = ([f32; 3], u32);

/// Steps every emitter: sources (and every emitter spawning from none) first, then those
/// spawning from their particles (`SpawnRule::FromParticles`), which read the source's alive
/// list after its step, as the GPU runs their definitions.
fn step_all(
    emitters: &mut BTreeMap<String, EmitterSim>,
    step: &Step,
    bursts: &BTreeMap<String, u32>,
    moving: bool,
) -> Result<(), ReferenceError> {
    for sourced in [false, true] {
        let names: Vec<String> = emitters
            .iter()
            .filter(|(_, e)| e.emitter.source().is_some() == sourced)
            .map(|(n, _)| n.clone())
            .collect();
        for name in names {
            let own = &emitters[&name].emitter;
            let event = own.source_event();
            let source: Option<Vec<SourceParticle>> = own
                .source()
                .and_then(|s| emitters.get(s))
                .map(|s| s.source_particles(event));
            let sim = emitters.get_mut(&name).expect("listed above");
            let extra = bursts.get(&name).copied().unwrap_or(0);
            let own = step.scaled(sim.emitter.time_scale());
            sim.step(&own, extra, moving, source.as_deref())?;
        }
    }
    Ok(())
}

impl EmitterSim {
    /// Its live particles' (or for death and collision events, its last step's kills or contacts')
    /// positions and ids, in list order.
    fn source_particles(&self, event: SourceEvent) -> Vec<SourceParticle> {
        let listed = match event {
            SourceEvent::Location => &self.alive,
            SourceEvent::Death => &self.died,
            SourceEvent::Collision => &self.collided,
        };
        listed
            .iter()
            .map(|&slot| {
                let p = &self.slots[slot as usize];
                let id = match p.get(Builtin::Id.name()) {
                    Some(Value::U32(id)) => *id,
                    _ => 0,
                };
                (f3_of(p, Builtin::Position.name()), id)
            })
            .collect()
    }

    /// One step; the instance moves its stride when `moving` (a warmup step stands still).
    /// `source` holds the source emitter's particles of a sourced emitter: `per_source` spawn at
    /// each, before the rules' and bursts' spawns.
    fn step(
        &mut self,
        step: &Step,
        bursts: u32,
        moving: bool,
        source: Option<&[SourceParticle]>,
    ) -> Result<(), ReferenceError> {
        let stride = if moving { self.stride } else { 0.0 };
        let inputs = SpawnInputs {
            params: Some(step.params),
            instance_seed: self.seed,
            window: step.window,
            travelled: StepWindow {
                start: self.travelled,
                end: self.travelled + stride,
            },
        };
        self.travelled += stride;
        let per = self.emitter.per_source();
        let source = source.unwrap_or_default();
        let sourced = per.saturating_mul(source.len() as u32);
        let requested = spawn_count(&self.emitter, &inputs)
            .map_err(|e| unsupported(e.to_string()))?
            .saturating_add(bursts)
            .saturating_add(sourced);
        // Each step is a frame of one step: its odometer window is the frame's movement.
        let place = spawn_placement(&self.emitter, &inputs, inputs.travelled)
            .map_err(|e| unsupported(e.to_string()))?;
        let free = self.dead.len() as u32;
        let spawned = requested.min(free);
        self.counters.dropped = self.counters.dropped.wrapping_add(requested - spawned);
        for j in 0..spawned {
            let slot = self.dead[(free - 1 - j) as usize];
            let id = self.counters.spawned.wrapping_add(j);
            let from = (j < sourced).then(|| source[(j / per) as usize]);
            self.spawn_particle(slot, id, step, place.fraction(j), from)?;
            self.alive.push(slot);
        }
        self.dead.truncate((free - spawned) as usize);
        self.counters.spawned = self.counters.spawned.wrapping_add(spawned);
        let listed = std::mem::take(&mut self.alive);
        let mut killed = Vec::new();
        let mut collided = Vec::new();
        for slot in listed {
            let (alive, touched) = self.update_particle(slot, step)?;
            match alive {
                true => self.alive.push(slot),
                false => killed.push(slot),
            }
            if touched {
                collided.push(slot);
            }
        }
        self.collided = collided;
        self.counters.killed = self.counters.killed.wrapping_add(killed.len() as u32);
        self.dead.extend_from_slice(&killed);
        self.died = killed;
        self.counters.alive = self.alive.len() as u32;
        self.counters.dead = self.dead.len() as u32;
        Ok(())
    }

    /// The Spawn glue: every attribute at zero, `id` set (and `ribbon_id` to a source
    /// particle's `Id`), the Spawn stack, then placed in the world or at the source particle.
    fn spawn_particle(
        &mut self,
        slot: u32,
        id: u32,
        step: &Step,
        place: f32,
        from: Option<SourceParticle>,
    ) -> Result<(), ReferenceError> {
        let mut particle = blank(&self.layout);
        particle.insert(Builtin::Id.name().to_owned(), Value::U32(id));
        if particle.contains_key(Builtin::SpawnIndex.name()) {
            particle.insert(Builtin::SpawnIndex.name().to_owned(), Value::U32(id));
        }
        if let (Some((_, source_id)), true) =
            (from, particle.contains_key(Builtin::RibbonId.name()))
        {
            particle.insert(Builtin::RibbonId.name().to_owned(), Value::U32(source_id));
        }
        let ctx = self.ctx(step, id, step.window.start);
        run_stack(
            &self.spawn,
            0,
            &mut particle,
            &ctx,
            step.params,
            &self.resources,
        )?;
        particle.remove(ALIVE);
        particle.remove(COLLIDED);
        match from {
            Some((at, _)) => self.place_at(&mut particle, at)?,
            None if self.emitter.sim_space == SimSpace::World => {
                self.place(&mut particle, place)?;
            }
            None => {}
        }
        self.slots[slot as usize] = particle;
        Ok(())
    }

    /// The Update glue: age by `dt`, the Update stack, move by `velocity * dt`; the alive and
    /// collision flags.
    fn update_particle(&mut self, slot: u32, step: &Step) -> Result<(bool, bool), ReferenceError> {
        let mut particle = std::mem::take(&mut self.slots[slot as usize]);
        let id = match particle.get(Builtin::Id.name()) {
            Some(Value::U32(id)) => *id,
            _ => 0,
        };
        let ctx = self.ctx(step, id, step.window.end);
        let age = f32_of(&particle, Builtin::Age.name()) + step.dt;
        particle.insert(Builtin::Age.name().to_owned(), Value::F32(age));
        let base = self.spawn.len() as u32;
        run_stack(
            &self.update,
            base,
            &mut particle,
            &ctx,
            step.params,
            &self.resources,
        )?;
        let alive = !matches!(particle.remove(ALIVE), Some(Value::U32(0)));
        let collided = matches!(particle.remove(COLLIDED), Some(Value::U32(c)) if c != 0);
        let p = f3_of(&particle, Builtin::Position.name());
        let v = f3_of(&particle, Builtin::Velocity.name());
        let moved = std::array::from_fn(|i| p[i] + v[i] * step.dt);
        particle.insert(Builtin::Position.name().to_owned(), Value::Float3(moved));
        self.slots[slot as usize] = particle;
        Ok((alive, collided))
    }

    /// The Spawn glue of a `World` emitter: the stack's emitter-relative position and velocity
    /// placed by the instance's transform, `place` of the way from last tick's to this tick's.
    fn place(
        &self,
        particle: &mut BTreeMap<String, Value>,
        place: f32,
    ) -> Result<(), ReferenceError> {
        let t = self
            .mirrors
            .get::<TransformMirror>(TransformInterface::NAME)
            .ok_or_else(|| ReferenceError::NoInterface {
                name: TransformInterface::NAME.to_owned(),
            })?;
        let (p, v) = (
            f3_of(particle, Builtin::Position.name()),
            f3_of(particle, Builtin::Velocity.name()),
        );
        particle.insert(
            Builtin::Position.name().to_owned(),
            Value::Float3(lerp3(t.previous_point(p), t.point(p), place)),
        );
        particle.insert(
            Builtin::Velocity.name().to_owned(),
            Value::Float3(t.vector(v)),
        );
        Ok(())
    }

    /// The Spawn glue of a sourced emitter: the stack's position offset from the source
    /// particle's (turned by the instance's transform in `World`, whose velocity it turns too).
    fn place_at(
        &self,
        particle: &mut BTreeMap<String, Value>,
        at: [f32; 3],
    ) -> Result<(), ReferenceError> {
        let (mut p, mut v) = (
            f3_of(particle, Builtin::Position.name()),
            f3_of(particle, Builtin::Velocity.name()),
        );
        if self.emitter.sim_space == SimSpace::World {
            let t = self
                .mirrors
                .get::<TransformMirror>(TransformInterface::NAME)
                .ok_or_else(|| ReferenceError::NoInterface {
                    name: TransformInterface::NAME.to_owned(),
                })?;
            (p, v) = (t.vector(p), t.vector(v));
        }
        let placed = std::array::from_fn(|i| at[i] + p[i]);
        particle.insert(Builtin::Position.name().to_owned(), Value::Float3(placed));
        particle.insert(Builtin::Velocity.name().to_owned(), Value::Float3(v));
        Ok(())
    }

    fn ctx(&self, step: &Step, id: u32, emitter_age: f64) -> MirrorCtx<'_> {
        MirrorCtx {
            dt: step.dt,
            emitter_age: emitter_age as f32,
            random: RandomKey {
                instance_seed: self.seed,
                id,
                module: 0,
                tick: step.tick,
            },
            interfaces: Some(&self.mirrors),
        }
    }

    fn snapshot(&self) -> EmitterParticles {
        EmitterParticles {
            particles: self
                .alive
                .iter()
                .map(|&slot| Particle {
                    slot,
                    attributes: self.slots[slot as usize].clone(),
                })
                .collect(),
            dead: self.dead.clone(),
            counters: self.counters,
        }
    }
}

/// Runs `stack` (module `i` at index `base + i`) on `particle`.
fn run_stack(
    stack: &[Resolved],
    base: u32,
    particle: &mut BTreeMap<String, Value>,
    ctx: &MirrorCtx,
    params: &BTreeMap<String, Value>,
    resources: &EmitterResources,
) -> Result<(), ReferenceError> {
    for (i, module) in stack.iter().enumerate() {
        let ctx = MirrorCtx {
            random: RandomKey {
                module: base + i as u32,
                ..ctx.random
            },
            ..*ctx
        };
        let life = [Builtin::Age, Builtin::Lifetime].map(|b| f32_of(particle, b.name()));
        let args = arguments(module, &ctx, params, resources, life)?;
        run_module(&module.descriptor, module.mirror, particle, &args, &ctx)?;
    }
    Ok(())
}

/// Every parameter's value for this particle, as the template fills `p` (11.4): the default,
/// a literal, an effect parameter times its scale, a `Random` draw on stream `4k + c`, a `Curve`
/// sampled over the particle's normalized age (`life`: age and lifetime) through the `curve`
/// mirror, or a `Texture`'s slot.
fn arguments(
    module: &Resolved,
    ctx: &MirrorCtx,
    params: &BTreeMap<String, Value>,
    resources: &EmitterResources,
    life: [f32; 2],
) -> Result<BTreeMap<String, Value>, ReferenceError> {
    let mut out = BTreeMap::new();
    for (ordinal, (name, param)) in module.descriptor.params.iter().enumerate() {
        let value = match module.args.get(name) {
            None => param.default,
            Some(ParamValue::Lit(v)) => *v,
            Some(ParamValue::Param { name: p, scale }) => {
                let v = params
                    .get(p)
                    .ok_or_else(|| unsupported(format!("no effect parameter `{p}`")))?;
                scaled(*v, *scale)
            }
            Some(ParamValue::Random { min, max }) => {
                random(*min, *max, ordinal as u32, &ctx.random)?
            }
            Some(ParamValue::Curve(c)) => {
                let slot = resources.curve_slot(c).unwrap_or_default() as u32;
                let curves = ctx.interface::<CurveMirror>(CurveInterface::NAME)?;
                let v = curves.at_age(slot, life[0], life[1]);
                match param.ty {
                    AttrType::F32 => Value::F32(v[0]),
                    AttrType::Float2 => Value::Float2([v[0], v[1]]),
                    AttrType::Float3 => Value::Float3([v[0], v[1], v[2]]),
                    AttrType::Float4 => Value::Float4(v),
                    ty => return Err(unsupported(format!("a curve for a {ty:?} parameter"))),
                }
            }
            Some(ParamValue::Texture(t)) => {
                Value::U32(resources.texture_slot(t).unwrap_or_default() as u32)
            }
            Some(other) => return Err(unsupported(format!("the argument {other:?}"))),
        };
        out.insert(name.clone(), value);
    }
    Ok(out)
}

/// `v * scale` as the template writes it (integers through `float`).
fn scaled(v: Value, scale: f32) -> Value {
    if scale == 1.0 {
        return v;
    }
    match v {
        Value::F32(x) => Value::F32(x * scale),
        Value::Float2(x) => Value::Float2(x.map(|c| c * scale)),
        Value::Float3(x) => Value::Float3(x.map(|c| c * scale)),
        Value::Float4(x) => Value::Float4(x.map(|c| c * scale)),
        Value::U32(x) => Value::U32((x as f32 * scale) as u32),
        Value::I32(x) => Value::I32((x as f32 * scale) as i32),
    }
}

/// A `Random` argument's draw: `lerp(min, max, t)` per component, or an integer between.
fn random(min: Value, max: Value, ordinal: u32, key: &RandomKey) -> Result<Value, ReferenceError> {
    let t = |c: u32| sparx_argument_random(key, 4 * ordinal + c);
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let mix = |a: &[f32], b: &[f32]| -> Vec<f32> {
        (0..a.len())
            .map(|c| lerp(a[c], b[c], t(c as u32)))
            .collect()
    };
    Ok(match (min, max) {
        (Value::F32(a), Value::F32(b)) => Value::F32(lerp(a, b, t(0))),
        (Value::Float2(a), Value::Float2(b)) => Value::Float2(array(&mix(&a, &b))),
        (Value::Float3(a), Value::Float3(b)) => Value::Float3(array(&mix(&a, &b))),
        (Value::Float4(a), Value::Float4(b)) => Value::Float4(array(&mix(&a, &b))),
        (Value::U32(a), Value::U32(b)) => {
            Value::U32(sparx_argument_between(key, 4 * ordinal, a, b))
        }
        (Value::I32(a), Value::I32(b)) => {
            Value::I32(sparx_argument_between_i32(key, 4 * ordinal, a, b))
        }
        (a, b) => {
            return Err(unsupported(format!(
                "a Random between {:?} and {:?}",
                a.ty(),
                b.ty()
            )));
        }
    })
}

fn array<const N: usize>(v: &[f32]) -> [f32; N] {
    std::array::from_fn(|i| v[i])
}

fn resolve_stack(stack: &[ModuleUse]) -> Result<Vec<Resolved>, ReferenceError> {
    stack
        .iter()
        .map(|used| {
            let no_module = || ReferenceError::NoModule {
                module: used.module.clone(),
            };
            let name = used
                .module
                .strip_prefix(BUILTIN_PREFIX)
                .ok_or_else(no_module)?;
            let builtin = builtin_module(&used.module).ok_or_else(no_module)?;
            let mirror = module_mirror(name).ok_or_else(no_module)?;
            let descriptor =
                read_module(builtin.descriptor).map_err(|e| ReferenceError::Descriptor {
                    module: name.to_owned(),
                    reason: describe(&e),
                })?;
            Ok(Resolved {
                descriptor,
                mirror,
                args: used.args.clone(),
            })
        })
        .collect()
}

/// Every layout attribute at zero.
fn blank(layout: &AttributeLayout) -> BTreeMap<String, Value> {
    layout
        .regions()
        .iter()
        .map(|r| (r.name.clone(), zero(r.ty)))
        .collect()
}

fn zero(ty: AttrType) -> Value {
    match ty {
        AttrType::F32 => Value::F32(0.0),
        AttrType::Float2 => Value::Float2([0.0; 2]),
        AttrType::Float3 => Value::Float3([0.0; 3]),
        AttrType::Float4 => Value::Float4([0.0; 4]),
        AttrType::U32 => Value::U32(0),
        AttrType::I32 => Value::I32(0),
    }
}

fn f32_of(particle: &BTreeMap<String, Value>, name: &str) -> f32 {
    match particle.get(name) {
        Some(Value::F32(v)) => *v,
        _ => 0.0,
    }
}

fn f3_of(particle: &BTreeMap<String, Value>, name: &str) -> [f32; 3] {
    match particle.get(name) {
        Some(Value::Float3(v)) => *v,
        _ => [0.0; 3],
    }
}

fn unsupported(what: String) -> ReferenceError {
    ReferenceError::Unsupported { what }
}

fn describe(diagnostics: &[crate::validate::VfxDiagnostic]) -> String {
    diagnostics
        .iter()
        .map(|d| format!("{}: {}", d.path, d.message))
        .collect::<Vec<_>>()
        .join("; ")
}

/// The run's transform as the `transform` interface mirrors it.
fn transform_of(run: &ReferenceRun) -> TransformMirror {
    TransformMirror {
        world: run.instance.world,
        previous: run.instance.previous_world,
        dt: run.instance.tick_dt,
        entities: run.instance.entities.values().copied().collect(),
    }
}

/// The mirrors of the interfaces emitter `name`'s modules name and its arguments imply, and
/// `transform` for a `World` emitter (its spawns are placed by it).
fn mirrors(
    effect: &Effect,
    name: &str,
    sim: &EmitterSim,
    run: &ReferenceRun,
) -> Result<MirrorSet, ReferenceError> {
    let mut names = BTreeSet::new();
    if sim.emitter.sim_space == SimSpace::World {
        names.insert(TransformInterface::NAME);
    }
    for module in sim.spawn.iter().chain(&sim.update) {
        names.extend(module.descriptor.interfaces.iter().map(String::as_str));
        for arg in module.args.values() {
            match arg {
                ParamValue::Curve(_) => names.insert(CurveInterface::NAME),
                ParamValue::Texture(_) => names.insert(TextureInterface::NAME),
                _ => false,
            };
        }
    }
    let inputs = FrameInputs {
        effect,
        emitter: name,
        instance: &run.instance,
        frame: &run.frame,
    };
    InterfaceRegistry::builtins()
        .mirrors(names, &inputs)
        .map_err(|e| unsupported(e.to_string()))
}

/// `lerp(a, b, t)` per component, as Slang's `lerp`.
fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}
