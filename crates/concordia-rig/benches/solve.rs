//! IK solver cost (`just bench -p concordia-rig`); results recorded in `BASELINE.md`.
#![allow(missing_docs)]

use std::hint::black_box;
use std::num::NonZeroU32;

use concordia_core::math::{Quat, Vec3};
use concordia_rig::solve::ik::{ChainJoint, ccd, fabrik, two_bone};
use criterion::{Criterion, criterion_group, criterion_main};

const CHAIN_JOINTS: usize = 12;

fn joint(position: Vec3) -> ChainJoint {
    ChainJoint {
        position,
        rotation: Quat::IDENTITY,
    }
}

/// A gently curling 12-joint chain (11 bones of 0.25) with a reachable target off its side.
fn chain() -> Vec<ChainJoint> {
    let mut at = Vec3::ZERO;
    (0..CHAIN_JOINTS)
        .map(|i| {
            let j = joint(at);
            at += Quat::from_rotation_z(0.08 * i as f32) * Vec3::Y * 0.25;
            j
        })
        .collect()
}

fn bench_two_bone(c: &mut Criterion) {
    let (root, mid, tip) = (
        joint(Vec3::ZERO),
        joint(Vec3::new(0.0, -0.45, 0.05)),
        joint(Vec3::new(0.0, -0.9, 0.0)),
    );
    let (target, pole) = (Vec3::new(0.2, -0.6, 0.3), Vec3::new(0.0, -0.4, 2.0));
    c.bench_function("two_bone", |b| {
        b.iter(|| two_bone(black_box(root), mid, tip, black_box(target), pole, 1.0))
    });
}

fn bench_chains(c: &mut Criterion) {
    let start = chain();
    let target = Vec3::new(1.2, 1.6, 0.4);
    let ten = NonZeroU32::new(10).expect("non-zero");
    c.bench_function("fabrik_12_joints_10_iterations", |b| {
        b.iter(|| {
            let mut joints = start.clone();
            // A tolerance below f32 resolution runs all ten iterations.
            fabrik(&mut joints, black_box(target), 1e-9, ten, &[])
        })
    });
    c.bench_function("ccd_12_joints_10_iterations", |b| {
        b.iter(|| {
            let mut joints = start.clone();
            ccd(&mut joints, black_box(target), 1e-9, ten, &[])
        })
    });
}

criterion_group!(benches, bench_two_bone, bench_chains);
criterion_main!(benches);
