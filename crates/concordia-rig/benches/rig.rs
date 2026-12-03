//! Whole-rig cost (`cargo bench -p concordia-rig --bench rig`): the gate's mannequin rig, and
//! spike 2 (named versus slot access for control values at 1,000 instances); results recorded in
//! `BASELINE.md`.
#![allow(missing_docs)]

#[path = "../tests/support/mannequin.rs"]
#[allow(dead_code)]
mod mannequin;

use std::hint::black_box;
use std::sync::Arc;

use concordia_anim::Pose;
use concordia_rig::engine::{BoundRig, RigInstance};
use concordia_rig::program::{ControlSlot, RigEvent};
use concordia_rig::read_rig_with;
use concordia_rig::unit::BuiltinUnits;
use concordia_scene::builtin::Transform;
use criterion::{Criterion, criterion_group, criterion_main};

const RIG: &str = include_str!("../../../examples/m12-rig/assets/anim/rigs/mannequin.rig.ron");
const RIG_ID: &str = "asset:01a238a6-4c20-7b11-8e2a-5d3f6c7a9b10";
const INSTANCES: usize = 1000;

fn bound() -> BoundRig {
    let rig = read_rig_with(RIG, None, &BuiltinUnits).expect("the mannequin rig reads");
    BoundRig::compile(&rig, Arc::new(mannequin::skeleton()), &BuiltinUnits)
        .expect("the mannequin rig compiles")
}

/// The walk's 48 frames as input poses.
fn walk_poses(bound: &BoundRig) -> Vec<Pose> {
    let clip = mannequin::walk();
    (0..48)
        .map(|f| {
            let mut pose = bound.skeleton().rest_pose();
            clip.sample(f as f32 / 30.0, &mut pose)
                .expect("the walk samples");
            pose
        })
        .collect()
}

/// An instance setting every control to its initial value (the most a component can name).
fn full_instance(bound: &BoundRig) -> RigInstance {
    let mut instance = RigInstance::new(RIG_ID.parse().expect("the rig id"));
    instance.controls = bound
        .program()
        .controls()
        .iter()
        .map(|(name, value)| (name.to_owned(), value))
        .collect();
    instance
}

/// The 28-unit mannequin rig (the "30-unit biped"): one `BoundRig::solve` over a walk frame.
fn bench_mannequin(c: &mut Criterion) {
    let bound = bound();
    let poses = walk_poses(&bound);
    let instance = RigInstance::new(RIG_ID.parse().expect("the rig id"));
    let at = Transform::default();
    let mut i = 0;
    c.bench_function("mannequin_rig_solve", |b| {
        b.iter(|| {
            i = (i + 1) % poses.len();
            bound.solve(black_box(&poses[i]), &at, &instance, None)
        })
    });
    let full = full_instance(&bound);
    c.bench_function("mannequin_rig_solve_all_controls_named", |b| {
        b.iter(|| {
            i = (i + 1) % poses.len();
            bound.solve(black_box(&poses[i]), &at, &full, None)
        })
    });
}

/// Spike 2: setting every control of 1,000 instances by name (`RigInstance.controls`, a
/// binary search per name, as `BoundRig::solve` does) against by slot; then a whole solve per
/// instance each way (a fresh frame and named controls against a reused frame and slots).
fn bench_spike_2(c: &mut Criterion) {
    let bound = bound();
    let program = bound.program();
    let full = full_instance(&bound);
    let instances: Vec<RigInstance> = (0..INSTANCES).map(|_| full.clone()).collect();
    let slotted: Vec<Vec<(ControlSlot, _)>> = instances
        .iter()
        .map(|inst| {
            inst.controls
                .iter()
                .filter_map(|(n, v)| Some((program.control(n)?, *v)))
                .collect()
        })
        .collect();
    let mut frame = program.frame();
    c.bench_function("spike2_controls_named_1000", |b| {
        b.iter(|| {
            for inst in &instances {
                for (name, value) in &inst.controls {
                    if let Some(slot) = program.control(black_box(name)) {
                        let _ = frame.set_control(slot, *value);
                    }
                }
            }
        })
    });
    c.bench_function("spike2_controls_slot_1000", |b| {
        b.iter(|| {
            for inst in &slotted {
                for &(slot, value) in inst {
                    let _ = frame.set_control(black_box(slot), value);
                }
            }
        })
    });
    c.bench_function("spike2_frame_alloc_1000", |b| {
        b.iter(|| {
            for _ in 0..INSTANCES {
                black_box(program.frame());
            }
        })
    });
    let poses = walk_poses(&bound);
    let at = Transform::default();
    c.bench_function("spike2_solve_named_fresh_frame_1000", |b| {
        b.iter(|| {
            for (k, inst) in instances.iter().enumerate() {
                black_box(
                    bound
                        .solve(&poses[k % poses.len()], &at, inst, None)
                        .unwrap(),
                );
            }
        })
    });
    c.bench_function("spike2_solve_slot_reused_frame_1000", |b| {
        b.iter(|| {
            for (k, inst) in slotted.iter().enumerate() {
                frame.set_pose(&poses[k % poses.len()]).unwrap();
                frame.set_world(at).unwrap();
                for &(slot, value) in inst {
                    let _ = frame.set_control(slot, value);
                }
                program.evaluate(RigEvent::Forward, &mut frame).unwrap();
                // `solve` returns an owned pose; so does this path.
                black_box(frame.pose().clone());
            }
        })
    });
}

criterion_group!(benches, bench_mannequin, bench_spike_2);
criterion_main!(benches);
