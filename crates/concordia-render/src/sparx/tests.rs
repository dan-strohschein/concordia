//! 11.6's GPU simulation tests: the passes against the CPU reference (`reference::simulate`),
//! the list invariants, determinism, culling and the frame path. Each runs on the test device's
//! backend (Vulkan or Metal) and skips without one unless it is required.

use std::collections::BTreeMap;
use std::sync::Arc;

use concordia_core::math::{Mat4, Vec3};
use concordia_rhi::{Command, Device};
use concordia_sparx::Effect;
use concordia_sparx::codegen::{KernelInputs, KernelStore};
use concordia_sparx::engine::{EffectCull, ParticleStep, fixed_seed};
use concordia_sparx::format::{AttrType, Value};
use concordia_sparx::reference::{ReferenceRun, ReferenceSim};
use proptest::prelude::*;

use super::SparxKernelCompiler;
use super::pool::{COUNTER_WORDS, SliceAllocator, counter};
use super::sim::{DefinitionId, FrameInput, SimInstance, SparxSim};
use crate::test_gpu;

pub(super) const DT: f32 = 1.0 / 60.0;
pub(super) const SEED: u64 = 0x5eed_0000_0000_0011;

/// A device, the simulation on it, and the kernel store.
pub(super) struct Rig {
    pub(super) device: Arc<dyn Device>,
    pub(super) sim: SparxSim,
    pub(super) store: KernelStore,
    _dir: tempfile::TempDir,
}

pub(super) fn rig() -> Option<Rig> {
    let device = test_gpu::device()?;
    let sim = SparxSim::new(device.clone(), &test_gpu::compiler()).expect("sparx passes");
    let dir = tempfile::tempdir().unwrap();
    Some(Rig {
        device,
        sim,
        store: KernelStore::new(dir.path().to_path_buf()),
        _dir: dir,
    })
}

pub(super) fn effect(text: &str) -> Effect {
    concordia_sparx::read_effect(text).unwrap_or_else(|e| panic!("{e:?}"))
}

/// One emitter `e` with `capacity`, spawn rules and stacks.
pub(super) fn emitter(capacity: u32, spawn: &str, spawn_stack: &str, update_stack: &str) -> Effect {
    effect(&format!(
        r#"Effect(version: 1, emitters: {{ "e": (capacity: {capacity},
           bounds: (min: (-2.0, -2.0, -2.0), max: (2.0, 2.0, 2.0)), spawn: [{spawn}],
           spawn_stack: [{spawn_stack}], update_stack: [{update_stack}]) }})"#
    ))
}

pub(super) fn module(name: &str, args: &str) -> String {
    format!(r#"(module: "builtin:vfx-module/{name}", args: {{ {args} }})"#)
}

/// The core modules of `gpu_matches_cpu_reference_for_core_modules`.
fn core_effect() -> Effect {
    emitter(
        2048,
        "Rate(per_second: Lit(F32(300.0))), Burst(at: 0.0, count: 120)",
        &[
            module(
                "spawn_sphere",
                "\"radius\": Lit(F32(0.5)), \"center\": Lit(Float3((0.0, 1.0, 0.0)))",
            ),
            module(
                "init_lifetime",
                "\"shortest\": Lit(F32(0.5)), \"longest\": Random(min: F32(1.0), max: F32(2.0))",
            ),
        ]
        .join(", "),
        &[
            module("gravity", "\"acceleration\": Lit(Float3((0.0, -9.8, 0.0)))"),
            module("drag", "\"coefficient\": Lit(F32(0.8))"),
            module(
                "color_over_life",
                "\"start\": Lit(Float4((1.0, 0.5, 0.2, 1.0))), \"end\": Lit(Float4((0.1, 0.1, 0.1, 0.0)))",
            ),
            module("kill_by_age", ""),
        ]
        .join(", "),
    )
}

impl Rig {
    pub(super) fn define(&mut self, effect: &Effect) -> DefinitionId {
        self.define_with(effect, &KernelInputs::builtins())
    }

    /// Defines emitter `e` of `effect` from `inputs` (project modules, other interfaces).
    pub(super) fn define_with(&mut self, effect: &Effect, inputs: &KernelInputs) -> DefinitionId {
        self.define_emitter(effect, "e", inputs)
    }

    /// Defines emitter `name` of `effect` from `inputs`.
    pub(super) fn define_emitter(
        &mut self,
        effect: &Effect,
        name: &str,
        inputs: &KernelInputs,
    ) -> DefinitionId {
        let compiler = SparxKernelCompiler::new(test_gpu::compiler());
        self.sim
            .define(
                "assets/vfx/test.vfx.ron",
                effect,
                name,
                inputs,
                &self.store,
                &compiler,
            )
            .unwrap_or_else(|e| panic!("{e}"))
    }

    /// Records and runs one frame, then frees its per-frame buffers.
    pub(super) fn run(&mut self, input: &FrameInput) -> Vec<Command> {
        let frame = self.sim.frame(input).unwrap();
        test_gpu::run(self.device.as_ref(), &frame.commands);
        for b in frame.keep {
            self.device.destroy_buffer(b);
        }
        frame.commands.commands
    }

    /// Every slice of `def`, read back.
    pub(super) fn read(&self, def: DefinitionId) -> Vec<SliceState> {
        let d = self.sim.definition(def).unwrap();
        let Some(pool) = d.pool() else {
            return Vec::new();
        };
        let dev = self.device.as_ref();
        let items = u64::from(pool.slices * pool.capacity) * 4;
        let counters = test_gpu::download(
            dev,
            pool.counters,
            u64::from(pool.slices * COUNTER_WORDS) * 4,
        );
        let alive = test_gpu::download(dev, d.alive_list().unwrap(), items);
        let dead = test_gpu::download(dev, pool.dead, items);
        let draws = test_gpu::download(dev, pool.draws, u64::from(pool.slices) * 16);
        let attributes = test_gpu::download(
            dev,
            pool.attributes,
            u64::from(pool.slices) * pool.pool_bytes,
        );
        let layout = d.layout();
        (0..pool.slices)
            .map(|s| {
                let c: [u32; 8] = counters[(s * COUNTER_WORDS) as usize..][..8]
                    .try_into()
                    .unwrap();
                let base = (s * pool.capacity) as usize;
                let listed = &alive[base..base + c[counter::ALIVE] as usize];
                let particles = listed
                    .iter()
                    .map(|&slot| {
                        let attrs = layout
                            .regions()
                            .iter()
                            .map(|r| {
                                let at = (u64::from(s) * pool.pool_bytes
                                    + r.offset
                                    + u64::from(slot) * u64::from(r.stride))
                                    / 4;
                                (r.name.clone(), decode(r.ty, &attributes[at as usize..]))
                            })
                            .collect();
                        (slot, attrs)
                    })
                    .collect();
                SliceState {
                    counters: c,
                    dead: dead[base..base + c[counter::DEAD] as usize].to_vec(),
                    particles,
                    draw: draws[(s * 4) as usize..][..4].try_into().unwrap(),
                    attribute_words: attributes[(u64::from(s) * pool.pool_bytes / 4) as usize..]
                        [..(pool.pool_bytes / 4) as usize]
                        .to_vec(),
                }
            })
            .collect()
    }
}

/// One slice read back: counters, dead stack, live particles (slot, attributes) in list order.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct SliceState {
    pub(super) counters: [u32; 8],
    pub(super) dead: Vec<u32>,
    pub(super) particles: Vec<(u32, BTreeMap<String, Value>)>,
    draw: [u32; 4],
    attribute_words: Vec<u32>,
}

pub(super) fn decode(ty: AttrType, w: &[u32]) -> Value {
    let f = |i: usize| f32::from_bits(w[i]);
    match ty {
        AttrType::F32 => Value::F32(f(0)),
        AttrType::Float2 => Value::Float2([f(0), f(1)]),
        AttrType::Float3 => Value::Float3([f(0), f(1), f(2)]),
        AttrType::Float4 => Value::Float4([f(0), f(1), f(2), f(3)]),
        AttrType::U32 => Value::U32(w[0]),
        AttrType::I32 => Value::I32(w[0] as i32),
    }
}

pub(super) fn id_of(attributes: &BTreeMap<String, Value>) -> u32 {
    match attributes["id"] {
        Value::U32(id) => id,
        other => panic!("id is {other:?}"),
    }
}

pub(super) fn components(v: &Value) -> Vec<f64> {
    match v {
        Value::F32(x) => vec![f64::from(*x)],
        Value::Float2(x) => x.iter().map(|c| f64::from(*c)).collect(),
        Value::Float3(x) => x.iter().map(|c| f64::from(*c)).collect(),
        Value::Float4(x) => x.iter().map(|c| f64::from(*c)).collect(),
        Value::U32(x) => vec![f64::from(*x)],
        Value::I32(x) => vec![f64::from(*x)],
    }
}

/// Steps `first..first + n` of `DT`, numbered as ticks.
pub(super) fn steps(first: u64, n: u64) -> Vec<ParticleStep> {
    (first..first + n)
        .map(|k| ParticleStep {
            step: k,
            tick: k,
            dt: DT,
        })
        .collect()
}

pub(super) fn instance<'a>(
    key: u64,
    def: DefinitionId,
    params: &'a BTreeMap<String, Value>,
) -> SimInstance<'a> {
    SimInstance {
        key,
        definition: def,
        world: Mat4::IDENTITY,
        params,
        seed: fixed_seed(SEED, "e"),
        playing: true,
        cull: EffectCull::Simulate,
        bursts: &[],
        first_id: 0,
        inputs: None,
        prewarm: true,
        source: None,
    }
}

pub(super) fn reference(effect: &Effect, first_id: u32) -> ReferenceSim {
    ReferenceSim::new(
        effect,
        &ReferenceRun {
            seed: SEED,
            first_id,
            ..ReferenceRun::new(0)
        },
    )
    .unwrap()
}

/// The largest relative difference of `gpu` from the reference, `|g - c| / max(|c|, floor)`.
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct Error {
    pub(super) relative: f64,
    pub(super) absolute: f64,
}

/// Compares slice 0 with the reference: counters, slots and ids in list order exactly, and every
/// attribute's components; returns the largest errors.
pub(super) fn compare(gpu: &SliceState, cpu: &ReferenceSim, floor: f64) -> Error {
    compare_emitter(gpu, cpu, "e", floor)
}

/// [`compare`] for the reference's emitter `name`.
pub(super) fn compare_emitter(
    gpu: &SliceState,
    cpu: &ReferenceSim,
    name: &str,
    floor: f64,
) -> Error {
    let set = cpu.particles();
    let e = &set.emitters[name];
    let c = e.counters;
    assert_eq!(
        &gpu.counters[..5],
        &[c.alive, c.dead, c.spawned, c.killed, c.dropped],
        "counters (alive, dead, spawned, killed, dropped)"
    );
    let gpu_order: Vec<(u32, u32)> = gpu
        .particles
        .iter()
        .map(|(slot, a)| (*slot, id_of(a)))
        .collect();
    let cpu_order: Vec<(u32, u32)> = e.particles.iter().map(|p| (p.slot, p.id())).collect();
    assert_eq!(gpu_order, cpu_order, "slots and ids in alive-list order");
    assert_eq!(gpu.dead, e.dead, "the dead stack");
    let mut err = Error::default();
    for ((_, g), p) in gpu.particles.iter().zip(&e.particles) {
        for (name, cv) in &p.attributes {
            for (gc, cc) in components(&g[name]).iter().zip(components(cv)) {
                let abs = (gc - cc).abs();
                err.absolute = err.absolute.max(abs);
                err.relative = err.relative.max(abs / cc.abs().max(floor));
            }
        }
    }
    err
}

/// Runs `effect` for `ticks` on the GPU (4 steps per frame) and the reference side by side,
/// comparing every 20 ticks; returns the largest errors seen.
pub(super) fn run_against_reference(effect: &Effect, ticks: u64, floor: f64) -> Option<Error> {
    let mut rig = rig()?;
    let def = rig.define(effect);
    let params = BTreeMap::new();
    let mut cpu = reference(effect, 0);
    let mut worst = Error::default();
    let mut tick = 1;
    while tick <= ticks {
        let n = (ticks + 1 - tick).min(4);
        let s = steps(tick, n);
        rig.run(&FrameInput {
            steps: &s,
            instances: &[instance(1, def, &params)],
            view_proj: None,
            interfaces: None,
        });
        for _ in 0..n {
            cpu.step(&BTreeMap::new()).unwrap();
        }
        tick += n;
        if (tick - 1) % 20 == 0 || tick > ticks {
            let e = compare(&rig.read(def)[0], &cpu, floor);
            worst.relative = worst.relative.max(e.relative);
            worst.absolute = worst.absolute.max(e.absolute);
        }
    }
    Some(worst)
}

#[test]
fn gpu_matches_cpu_reference_for_core_modules() {
    let Some(err) = run_against_reference(&core_effect(), 240, 1.0) else {
        return;
    };
    eprintln!(
        "core modules, 240 ticks: max relative {:.3e}, max absolute {:.3e}",
        err.relative, err.absolute
    );
    assert!(err.relative <= 1e-4, "{err:?}");
}

#[test]
fn gpu_matches_cpu_reference_for_curl_noise() {
    let effect = emitter(
        1024,
        "Rate(per_second: Lit(F32(200.0)))",
        &[
            module("spawn_sphere", "\"radius\": Lit(F32(1.0))"),
            module("init_lifetime", "\"shortest\": Lit(F32(1.0)), \"longest\": Lit(F32(2.0))"),
        ]
        .join(", "),
        &[
            module(
                "curl_noise_force",
                "\"strength\": Lit(F32(2.0)), \"frequency\": Lit(F32(1.5)), \"scroll\": Lit(Float3((0.3, 0.1, 0.0)))",
            ),
            module("kill_by_age", ""),
        ]
        .join(", "),
    );
    let Some(err) = run_against_reference(&effect, 240, 1.0) else {
        return;
    };
    eprintln!(
        "curl noise, 240 ticks: max relative {:.3e}, max absolute {:.3e}",
        err.relative, err.absolute
    );
    assert!(err.relative <= CURL_NOISE_TOLERANCE, "{err:?}");
}

#[test]
fn gpu_matches_cpu_reference_for_ring_emission() {
    let effect = emitter(
        1024,
        "Rate(per_second: Lit(F32(200.0)))",
        &[
            module(
                "spawn_ring",
                "\"axis\": Lit(Float3((0.3, 1.0, -0.2))), \"radius\": Lit(F32(2.0)), \"inner_radius\": Lit(F32(0.5)), \"height\": Lit(F32(0.25))",
            ),
            module("init_lifetime", "\"shortest\": Lit(F32(1.0)), \"longest\": Lit(F32(2.0))"),
            module(
                "init_velocity_cone",
                "\"direction\": Lit(Float3((0.0, 0.0, -1.0))), \"angle\": Lit(F32(0.6))",
            ),
        ]
        .join(", "),
        &[module("gravity", ""), module("kill_by_age", "")].join(", "),
    );
    let Some(err) = run_against_reference(&effect, 240, 1.0) else {
        return;
    };
    eprintln!(
        "ring emission, 240 ticks: max relative {:.3e}, max absolute {:.3e}",
        err.relative, err.absolute
    );
    assert!(err.relative <= 1e-4, "{err:?}");
}

/// M21 21.75: a ring spawning along part of a turn matches its CPU mirror.
#[test]
fn gpu_matches_cpu_reference_for_ring_arc() {
    let effect = emitter(
        1024,
        "Rate(per_second: Lit(F32(200.0)))",
        &[
            module(
                "spawn_ring",
                "\"axis\": Lit(Float3((0.3, 1.0, -0.2))), \"radius\": Lit(F32(2.0)), \"inner_radius\": Lit(F32(0.5)), \"arc\": Lit(Float2((0.6, 0.9)))",
            ),
            module("init_lifetime", "\"shortest\": Lit(F32(1.0)), \"longest\": Lit(F32(2.0))"),
        ]
        .join(", "),
        &[module("gravity", ""), module("kill_by_age", "")].join(", "),
    );
    let Some(err) = run_against_reference(&effect, 120, 1.0) else {
        return;
    };
    eprintln!(
        "ring arc, 120 ticks: max relative {:.3e}, max absolute {:.3e}",
        err.relative, err.absolute
    );
    assert!(err.relative <= 1e-4, "{err:?}");
}

#[test]
fn gpu_matches_cpu_reference_for_rotation() {
    let effect = emitter(
        1024,
        "Rate(per_second: Lit(F32(200.0)))",
        &[
            module("spawn_point", ""),
            module(
                "init_lifetime",
                "\"shortest\": Lit(F32(0.5)), \"longest\": Lit(F32(1.5))",
            ),
            module(
                "init_rotation",
                "\"smallest\": Lit(F32(-1.0)), \"largest\": Lit(F32(1.0))",
            ),
        ]
        .join(", "),
        &[
            module("rotate", "\"rate\": Random(min: F32(-3.0), max: F32(3.0))"),
            module("kill_by_age", ""),
        ]
        .join(", "),
    );
    let Some(err) = run_against_reference(&effect, 240, 1.0) else {
        return;
    };
    eprintln!(
        "rotation, 240 ticks: max relative {:.3e}, max absolute {:.3e}",
        err.relative, err.absolute
    );
    assert!(err.relative <= 1e-4, "{err:?}");
}

/// M21 21.53: `collide_plane` with `kill` (Niagara's Kill Particles; Godot's hide on contact)
/// kills falling particles on the GPU exactly when and where its CPU mirror does.
#[test]
fn gpu_matches_cpu_reference_for_kill_on_contact() {
    let effect = emitter(
        1024,
        "Rate(per_second: Lit(F32(200.0)))",
        &[
            module("spawn_sphere", "\"radius\": Lit(F32(0.5))"),
            module(
                "init_lifetime",
                "\"shortest\": Lit(F32(1.0)), \"longest\": Lit(F32(2.0))",
            ),
            module(
                "init_velocity_cone",
                "\"direction\": Lit(Float3((0.0, 1.0, 0.0))), \"angle\": Lit(F32(0.8))",
            ),
        ]
        .join(", "),
        &[
            module("gravity", ""),
            module(
                "collide_plane",
                "\"origin\": Lit(Float3((0.0, -0.75, 0.0))), \"kill\": Lit(U32(1))",
            ),
            module("kill_by_age", ""),
        ]
        .join(", "),
    );
    let Some(err) = run_against_reference(&effect, 240, 1.0) else {
        return;
    };
    eprintln!(
        "kill on contact, 240 ticks: max relative {:.3e}, max absolute {:.3e}",
        err.relative, err.absolute
    );
    assert!(err.relative <= 1e-4, "{err:?}");
}

/// M11 11.8b follow-up: `inherit_motion` (a body's `linear + angular × position`, after a cone)
/// on the GPU matches its CPU mirror.
#[test]
fn gpu_matches_cpu_reference_for_inherited_motion() {
    let effect = emitter(
        1024,
        "Rate(per_second: Lit(F32(200.0)))",
        &[
            module("spawn_sphere", "\"radius\": Lit(F32(0.5))"),
            module(
                "init_lifetime",
                "\"shortest\": Lit(F32(0.5)), \"longest\": Lit(F32(1.5))",
            ),
            module(
                "init_velocity_cone",
                "\"direction\": Lit(Float3((0.0, 0.0, -1.0))), \"angle\": Lit(F32(1.2))",
            ),
            module(
                "inherit_motion",
                "\"linear\": Lit(Float3((3.0, -1.0, 0.5))), \"angular\": Lit(Float3((0.0, 2.0, 1.0)))",
            ),
        ]
        .join(", "),
        &[module("gravity", ""), module("kill_by_age", "")].join(", "),
    );
    let Some(err) = run_against_reference(&effect, 240, 1.0) else {
        return;
    };
    eprintln!(
        "inherited motion, 240 ticks: max relative {:.3e}, max absolute {:.3e}",
        err.relative, err.absolute
    );
    assert!(err.relative <= 1e-4, "{err:?}");
}

/// Measured in 11.6b (see the plan's As built): sin/cos on the GPU differ from Rust's in the
/// last bits, and curl noise integrates them over 240 ticks.
const CURL_NOISE_TOLERANCE: f64 = 1e-4;

#[test]
fn spawns_beyond_capacity_are_dropped_and_counted_never_silent() {
    let Some(mut rig) = rig() else {
        return;
    };
    let effect = emitter(
        64,
        "Burst(at: 0.0, count: 100), Rate(per_second: Lit(F32(600.0)))",
        "",
        "",
    );
    let def = rig.define(&effect);
    let params = BTreeMap::new();
    let mut cpu = reference(&effect, 0);
    for k in 0..3 {
        rig.run(&FrameInput {
            steps: &steps(1 + 2 * k, 2),
            instances: &[instance(1, def, &params)],
            view_proj: None,
            interfaces: None,
        });
        cpu.step(&BTreeMap::new()).unwrap();
        cpu.step(&BTreeMap::new()).unwrap();
    }
    let slice = &rig.read(def)[0];
    compare(slice, &cpu, 1.0);
    assert_eq!(slice.counters[counter::ALIVE], 64);
    assert_eq!(
        slice.counters[counter::DROPPED],
        100 + 60 - 64,
        "every refused spawn is counted"
    );
}

#[test]
fn dead_particles_never_render() {
    let Some(mut rig) = rig() else {
        return;
    };
    // kill_in_box (not inverted) kills everything inside a huge box: every particle, every tick.
    let effect = emitter(
        256,
        "Rate(per_second: Lit(F32(600.0)))",
        "",
        &module(
            "kill_in_box",
            "\"extent\": Lit(Float3((1000.0, 1000.0, 1000.0)))",
        ),
    );
    let def = rig.define(&effect);
    let params = BTreeMap::new();
    rig.run(&FrameInput {
        steps: &steps(1, 4),
        instances: &[instance(1, def, &params)],
        view_proj: None,
        interfaces: None,
    });
    let slice = &rig.read(def)[0];
    assert_eq!(slice.counters[counter::ALIVE], 0);
    assert_eq!(slice.counters[counter::KILLED], 40);
    assert_eq!(slice.draw[1], 0, "the finalized draw draws no particle");
    assert_eq!(slice.counters[counter::DEAD], 256);
}

#[test]
fn id_wraparound_keeps_rng_and_sort_valid() {
    let Some(mut rig) = rig() else {
        return;
    };
    let effect = core_effect();
    let def = rig.define(&effect);
    let params = BTreeMap::new();
    let first_id = u32::MAX - 50;
    let mut cpu = reference(&effect, first_id);
    for k in 0..10 {
        let inst = SimInstance {
            first_id,
            ..instance(1, def, &params)
        };
        rig.run(&FrameInput {
            steps: &steps(1 + 4 * k, 4),
            instances: &[inst],
            view_proj: None,
            interfaces: None,
        });
        for _ in 0..4 {
            cpu.step(&BTreeMap::new()).unwrap();
        }
    }
    let slice = &rig.read(def)[0];
    let err = compare(slice, &cpu, 1.0);
    assert!(err.relative <= 1e-4, "{err:?}");
    let ids: Vec<u32> = slice.particles.iter().map(|(_, a)| id_of(a)).collect();
    assert!(
        ids.contains(&u32::MAX) && ids.contains(&0),
        "the ids wrapped: {:?}",
        &ids[..8]
    );
    // List order is spawn order, so the sort tie-break (id, wrapping from the first id) is too.
    let ranks: Vec<u32> = ids.iter().map(|id| id.wrapping_sub(first_id)).collect();
    assert!(
        ranks.windows(2).all(|w| w[0] < w[1]),
        "spawn order survives the wrap"
    );
}

/// Runs the core effect twice from scratch: every buffer and list byte for byte.
#[test]
fn two_runs_give_byte_identical_attribute_buffers() {
    let run = || -> Option<Vec<SliceState>> {
        let mut rig = rig()?;
        let def = rig.define(&core_effect());
        let params = BTreeMap::new();
        for k in 0..30 {
            rig.run(&FrameInput {
                steps: &steps(1 + 4 * k, 4),
                instances: &[instance(1, def, &params), instance(2, def, &params)],
                view_proj: None,
                interfaces: None,
            });
        }
        Some(rig.read(def))
    };
    let Some(a) = run() else {
        return;
    };
    let b = run().unwrap();
    for (s, (x, y)) in a.iter().zip(&b).enumerate() {
        assert!(
            x.attribute_words == y.attribute_words,
            "slice {s}: attribute bytes differ"
        );
    }
}

#[test]
fn alive_list_order_is_identical_run_to_run() {
    let run = || -> Option<Vec<Vec<u32>>> {
        let mut rig = rig()?;
        let def = rig.define(&core_effect());
        let params = BTreeMap::new();
        let mut orders = Vec::new();
        for k in 0..20 {
            rig.run(&FrameInput {
                steps: &steps(1 + 4 * k, 4),
                instances: &[instance(1, def, &params)],
                view_proj: None,
                interfaces: None,
            });
            orders.push(rig.read(def)[0].particles.iter().map(|p| p.0).collect());
        }
        Some(orders)
    };
    let Some(a) = run() else {
        return;
    };
    assert_eq!(a, run().unwrap());
}

#[test]
fn no_slot_is_alive_twice() {
    let Some(mut rig) = rig() else {
        return;
    };
    let effect = core_effect();
    let def = rig.define(&effect);
    let params = BTreeMap::new();
    for k in 0..40 {
        rig.run(&FrameInput {
            steps: &steps(1 + 3 * k, 3),
            instances: &[instance(1, def, &params)],
            view_proj: None,
            interfaces: None,
        });
        let slice = &rig.read(def)[0];
        let mut slots: Vec<u32> = slice
            .particles
            .iter()
            .map(|p| p.0)
            .chain(slice.dead.iter().copied())
            .collect();
        slots.sort_unstable();
        assert_eq!(
            slots,
            (0..2048).collect::<Vec<_>>(),
            "frame {k}: alive and dead slots are a permutation"
        );
    }
}

#[test]
fn instances_of_one_definition_share_one_dispatch() {
    let Some(mut rig) = rig() else {
        return;
    };
    let def = rig.define(&core_effect());
    let params = BTreeMap::new();
    let count = |commands: &[Command]| {
        commands
            .iter()
            .filter(|c| {
                matches!(
                    c,
                    Command::Dispatch { .. } | Command::DispatchIndirect { .. }
                )
            })
            .count()
    };
    let mut dispatches = Vec::new();
    for n in [1u64, 2, 8] {
        let instances: Vec<SimInstance> = (0..n).map(|k| instance(k + 1, def, &params)).collect();
        // The first frame with new instances also empties their slices; the second is steady.
        rig.run(&FrameInput {
            steps: &steps(1, 1),
            instances: &instances,
            view_proj: None,
            interfaces: None,
        });
        let commands = rig.run(&FrameInput {
            steps: &steps(2, 1),
            instances: &instances,
            view_proj: None,
            interfaces: None,
        });
        dispatches.push(count(&commands));
    }
    assert!(
        dispatches.iter().all(|d| *d == dispatches[0]),
        "dispatches by instance count 1, 2, 8: {dispatches:?}"
    );
}

#[test]
fn paused_hidden_instances_resume_where_they_stopped() {
    let Some(mut rig) = rig() else {
        return;
    };
    let effect = emitter(
        256,
        "Rate(per_second: Lit(F32(120.0)))",
        &module(
            "init_lifetime",
            "\"shortest\": Lit(F32(10.0)), \"longest\": Lit(F32(10.0))",
        ),
        &[module("gravity", ""), module("kill_by_age", "")].join(", "),
    );
    let def = rig.define(&effect);
    let params = BTreeMap::new();
    // A camera at the origin looking down -Z: the emitter at z = +50 is behind it.
    let proj = concordia_core::math::camera::rh::proj::directx::perspective(1.0, 1.0, 1000.0, 0.1);
    let view_proj = Some(proj);
    let at = |z: f32| Mat4::from_translation(Vec3::new(0.0, 0.0, z));
    let paused = |key, world| SimInstance {
        world,
        cull: EffectCull::PauseWhenHidden,
        ..instance(key, def, &params)
    };
    let simulated = |key, world| SimInstance {
        world,
        ..instance(key, def, &params)
    };
    let frame = |rig: &mut Rig, first, world| {
        rig.run(&FrameInput {
            steps: &steps(first, 4),
            instances: &[paused(1, world), simulated(2, world)],
            view_proj,
            interfaces: None,
        });
        rig.read(def)
    };
    let shown = frame(&mut rig, 1, at(-10.0));
    assert!(shown[0].draw[1] > 0, "visible: drawn");
    let hidden = frame(&mut rig, 5, at(50.0));
    assert_eq!(
        hidden[0].particles, shown[0].particles,
        "paused: not a bit changed"
    );
    assert_eq!(
        hidden[0].counters[..5],
        shown[0].counters[..5],
        "the five counters"
    );
    assert_eq!(hidden[0].draw[1], 0, "hidden: not drawn");
    assert_eq!(hidden[1].draw[1], 0, "hidden: not drawn");
    assert!(
        hidden[1].counters[counter::SPAWNED] > shown[1].counters[counter::SPAWNED],
        "Simulate keeps going"
    );
    let back = frame(&mut rig, 9, at(-10.0));
    // The paused one resumes from its own time: four more steps than when it stopped, exactly as
    // the instance that never paused was after its first eight steps' first four.
    let age = |s: &SliceState| match s.particles[0].1["age"] {
        Value::F32(a) => a,
        _ => 0.0,
    };
    let mut expected = age(&shown[0]);
    for _ in 0..4 {
        expected += DT;
    }
    assert_eq!(age(&back[0]), expected);
    assert_eq!(
        back[0].counters[counter::SPAWNED],
        hidden[1].counters[counter::SPAWNED]
    );
}

#[test]
fn frame_path_has_no_blocking_readbacks() {
    let Some(device) = test_gpu::device() else {
        return;
    };
    let recording = Arc::new(concordia_testkit::recording::RecordingDevice::new(device));
    let device: Arc<dyn Device> = recording.clone();
    let mut sim = SparxSim::new(device.clone(), &test_gpu::compiler()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let store = KernelStore::new(dir.path().to_path_buf());
    let def = sim
        .define(
            "t.vfx.ron",
            &core_effect(),
            "e",
            &KernelInputs::builtins(),
            &store,
            &SparxKernelCompiler::new(test_gpu::compiler()),
        )
        .unwrap();
    let params = BTreeMap::new();
    recording.reset();
    let mut keep = Vec::new();
    for k in 0..20 {
        let frame = sim
            .frame(&FrameInput {
                steps: &steps(1 + 4 * k, 4),
                instances: &[instance(1, def, &params), instance(2, def, &params)],
                view_proj: Some(Mat4::IDENTITY),
                interfaces: None,
            })
            .unwrap();
        device
            .submit(concordia_rhi::Submit {
                queue: concordia_rhi::QueueKind::Graphics,
                commands: &frame.commands,
                wait: &[],
                signal: &[],
            })
            .unwrap();
        keep.extend(frame.keep);
    }
    assert_eq!(
        recording.host_waits(),
        0,
        "the frame path never waits on the GPU"
    );
    assert_eq!(recording.submits(), 20);
    device.wait_idle().unwrap();
    for b in keep {
        device.destroy_buffer(b);
    }
}

#[test]
fn compaction_uses_the_shared_scan() {
    // No second prefix sum: Sparx's shaders hold no shared-memory or wave scan and no atomics,
    // and its pool builds every prefix sum through `scan::Scan`.
    let root = env!("CARGO_MANIFEST_DIR");
    let shaders = [
        format!("{root}/shaders/sparx_passes.slang"),
        format!("{root}/../concordia-shaders/shaders/sparx_sim.slang"),
    ];
    for path in &shaders {
        let text = std::fs::read_to_string(path).unwrap();
        for banned in [
            "groupshared",
            "WavePrefix",
            "Interlocked",
            "GroupMemoryBarrier",
        ] {
            assert!(!text.contains(banned), "{path} uses {banned}");
        }
    }
    let template = concordia_sparx::codegen::prelude();
    assert!(!template.contains("groupshared"));
    let pool = include_str!("pool.rs");
    assert_eq!(
        pool.matches("Scan::prepare(").count(),
        1,
        "one scan helper, called for all three sums"
    );
    assert!(
        include_str!("sim.rs").contains("pool.scans[2].commands()"),
        "compaction's flags go through the shared scan"
    );
    for file in [include_str!("sim.rs"), include_str!("pool.rs")] {
        assert!(
            !file.contains("prefix_sum") && !file.contains("fn scan"),
            "no Rust prefix sum"
        );
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// 11.2's deferred test: live instances' slices never share a slot, whatever the churn.
    #[test]
    fn pool_slices_never_overlap(ops in prop::collection::vec((any::<bool>(), 0u64..24), 1..200)) {
        let mut alloc = SliceAllocator::new();
        for (add, key) in ops {
            match add {
                true => { alloc.acquire(key); }
                false => { alloc.release(key); }
            }
            let slices: Vec<u32> = alloc.owners().values().copied().collect();
            let mut unique = slices.clone();
            unique.sort_unstable();
            unique.dedup();
            prop_assert_eq!(unique.len(), slices.len());
            prop_assert!(slices.iter().all(|s| *s < alloc.slices()));
        }
    }

    /// Growth adds whole slices and keeps every live instance's slice (and so its bytes, at
    /// `layout.instance_offset(slice)`).
    #[test]
    fn pool_growth_never_moves_live_instances(ops in prop::collection::vec((any::<bool>(), 0u64..40), 1..200)) {
        let mut alloc = SliceAllocator::new();
        for (add, key) in ops {
            let before = alloc.owners().clone();
            let slices = alloc.slices();
            match add {
                true => {
                    let got = alloc.acquire(key);
                    if let Some(grown) = got.grew_to {
                        prop_assert!(grown > slices);
                        prop_assert_eq!(grown, (slices * 2).max(1));
                    }
                }
                false => { alloc.release(key); }
            }
            for (k, s) in &before {
                if let Some(now) = alloc.slice_of(*k) {
                    prop_assert_eq!(now, *s);
                }
            }
        }
    }

    /// `alive + dead == capacity` every tick, against the reference's counters.
    #[test]
    fn alive_plus_dead_always_equals_capacity(rate in 0.0f32..2000.0, lifetime in 0.02f32..1.0, burst in 0u32..300) {
        let Some(mut rig) = rig() else {
            return Ok(());
        };
        let effect = emitter(
            256,
            &format!("Rate(per_second: Lit(F32({rate:?}))), Burst(at: 0.05, count: {burst})"),
            &module("init_lifetime", &format!("\"shortest\": Lit(F32({:?})), \"longest\": Lit(F32({lifetime:?}))", lifetime * 0.5)),
            &module("kill_by_age", ""),
        );
        let def = rig.define(&effect);
        let params = BTreeMap::new();
        let mut cpu = reference(&effect, 0);
        for tick in 1..=24 {
            rig.run(&FrameInput { steps: &steps(tick, 1), instances: &[instance(1, def, &params)], view_proj: None, interfaces: None });
            cpu.step(&BTreeMap::new()).unwrap();
            let slice = &rig.read(def)[0];
            prop_assert_eq!(slice.counters[counter::ALIVE] + slice.counters[counter::DEAD], 256);
            compare(slice, &cpu, 1.0);
        }
    }
}

/// 11.2's deferred test on the GPU: a pool that grows (one instance, then three) keeps the first
/// instance's particles byte for byte at the same slice.
#[test]
fn pool_grows_by_whole_slices_and_never_moves_live_instances() {
    let Some(mut rig) = rig() else {
        return;
    };
    let def = rig.define(&core_effect());
    let params = BTreeMap::new();
    rig.run(&FrameInput {
        steps: &steps(1, 4),
        instances: &[instance(1, def, &params)],
        view_proj: None,
        interfaces: None,
    });
    let before = rig.read(def);
    assert_eq!(before.len(), 1);
    // No steps: the new instances only grow the pool (to 4 slices) and empty their slices.
    rig.run(&FrameInput {
        steps: &[],
        instances: &[
            instance(1, def, &params),
            instance(2, def, &params),
            instance(3, def, &params),
        ],
        view_proj: None,
        interfaces: None,
    });
    let after = rig.read(def);
    assert_eq!(after.len(), 4, "grown by whole slices");
    assert_eq!(rig.sim.definition(def).unwrap().slice_of(1), Some(0));
    assert_eq!(after[0].counters, before[0].counters, "counters");
    assert_eq!(after[0].dead, before[0].dead, "dead");
    assert_eq!(after[0].particles.len(), before[0].particles.len(), "count");
    for (i, (a, b)) in after[0]
        .particles
        .iter()
        .zip(&before[0].particles)
        .enumerate()
    {
        assert_eq!(a, b, "particle {i}");
    }
    assert_eq!(after[0].draw, before[0].draw, "draw");
    let diff: Vec<usize> = (0..after[0].attribute_words.len())
        .filter(|&i| after[0].attribute_words[i] != before[0].attribute_words[i])
        .collect();
    assert!(
        diff.is_empty(),
        "attribute words differ at {:?} of {}",
        &diff[..diff.len().min(20)],
        after[0].attribute_words.len()
    );
    assert!(
        after[1..]
            .iter()
            .all(|s| s.counters[counter::DEAD] == 2048 && s.particles.is_empty())
    );
}

/// V10: reported, never asserted. Run in a release build:
/// `cargo test -p concordia-render --release --lib sparx::tests::sparx_throughput_is_reported -- --ignored --nocapture`.
#[test]
#[ignore = "a release-build measurement (V10)"]
fn sparx_throughput_is_reported() {
    let Some(mut rig) = rig() else {
        return;
    };
    let effect = emitter(
        1 << 20,
        "Burst(at: 0.0, count: 1048576)",
        &[
            module("spawn_sphere", "\"radius\": Lit(F32(4.0))"),
            module(
                "init_lifetime",
                "\"shortest\": Lit(F32(1000.0)), \"longest\": Lit(F32(1000.0))",
            ),
        ]
        .join(", "),
        &[
            module("gravity", ""),
            module("drag", ""),
            module("kill_by_age", ""),
        ]
        .join(", "),
    );
    let def = rig.define(&effect);
    let params = BTreeMap::new();
    rig.run(&FrameInput {
        steps: &steps(1, 1),
        instances: &[instance(1, def, &params)],
        view_proj: None,
        interfaces: None,
    });
    assert_eq!(rig.read(def)[0].counters[counter::ALIVE], 1 << 20);
    let time = |rig: &mut Rig, n: u64, first: u64| {
        let t = std::time::Instant::now();
        for k in 0..n {
            rig.run(&FrameInput {
                steps: &steps(first + 4 * k, 4),
                instances: &[instance(1, def, &params)],
                view_proj: None,
                interfaces: None,
            });
        }
        t.elapsed().as_secs_f64() * 1e3 / (n * 4) as f64
    };
    time(&mut rig, 5, 2);
    let step = time(&mut rig, 25, 100);
    // The compaction's share: the flags' scan alone, 100 times.
    let pool = rig.sim.definition(def).unwrap().pool().unwrap();
    let scan: Vec<Command> = pool.scans[2].commands().to_vec();
    let t = std::time::Instant::now();
    let mut list = concordia_rhi::CommandList::new("scan");
    for _ in 0..100 {
        list.commands.extend(scan.iter().cloned());
    }
    test_gpu::run(rig.device.as_ref(), &list);
    let scan_ms = t.elapsed().as_secs_f64() * 1e3 / 100.0;
    eprintln!(
        "sparx 1M particles ({:?}): {step:.3} ms per step (setup, spawn, update, scan, compact, finalize; wall clock incl. submit), flags scan {scan_ms:.3} ms",
        rig.device.caps().backend
    );
}
