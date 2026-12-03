//! M12 gate item 8 (R9): rig evaluation scale, judged bar by bar with `known_gap::judge` against
//! `tests/perf/m12_rig_gaps.ron` (12.0b measures on the reference machine and writes it; a miss
//! is a known gap with its margin, and the fix goes to M7 7.0i). Release builds only, in a solo
//! window; off the reference machine (the M3 Pro, `tests/perf/reference.ron`) the verdict is
//! `NotReference` and nothing is asserted. No `tests/perf/budgets/m12-*` files: the budget format
//! is GPU-only.
//!
//! The bars, each "value ≤ limit" (the plan's provisional numbers, which 12.0b fixes):
//! - `mannequin_us_per_instance_all_cores`: the mannequin rig on every core (≥ 2,000 per ms: 0.5);
//! - `mannequin_us_per_instance_one_thread`: on one thread (≥ 300 per ms: 3.33);
//! - `fabrik_12_joint_us`: a 12-joint FABRIK solve at 10 iterations (2.0);
//! - `crowd_rig_ms_per_tick`: the crowd scene's `rig.*` systems per tick (1.0).

use std::path::PathBuf;
use std::time::Instant;

use concordia_anim::{BoundClip, Pose};
use concordia_core::math::Vec3;
use concordia_rig::engine::{BoundRig, RigInstance};
use concordia_rig::solve::ik::{ChainJoint, fabrik};
use concordia_scene::builtin::Transform;
use concordia_tests::known_gap::{GateGaps, judge};
use concordia_tests::rig_content::RIGS;
use concordia_tests::rig_gate::{MANNEQUIN_SKIN, RigGate, component_space, scene};

/// The gaps file 12.0b writes.
const GAPS: &str = "tests/perf/m12_rig_gaps.ron";
/// The bars, by name.
const BARS: [&str; 4] = [
    "mannequin_us_per_instance_all_cores",
    "mannequin_us_per_instance_one_thread",
    "fabrik_12_joint_us",
    "crowd_rig_ms_per_tick",
];
/// Mannequin instances per measurement.
const INSTANCES: usize = 4000;
/// Crowd ticks measured (after a warm-up of as many).
const CROWD_TICKS: u32 = 60;

/// The gaps file, failing with its path when 12.0b hasn't written it.
fn gaps() -> GateGaps {
    let path: PathBuf = concordia_tests::repo_root().join(GAPS);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!(
            "M12 gate item 8 needs {GAPS} (12.0b measures on the reference machine and writes \
             it): {e}"
        )
    });
    let gaps = GateGaps::from_text(&text).unwrap_or_else(|e| panic!("{GAPS}: {e}"));
    for bar in BARS {
        gaps.bar(bar).unwrap_or_else(|e| panic!("{GAPS}: {e}"));
    }
    gaps
}

/// Why this run is not the reference (None on the M3 Pro).
fn not_reference() -> Option<String> {
    let root = concordia_tests::repo_root();
    let text = std::fs::read_to_string(root.join("tests/perf/reference.ron")).unwrap();
    let reference = concordia_perf::machine::ReferenceMachine::read(&text).unwrap();
    let backend = concordia_rhi_select::choose_from_env(Default::default()).ok()?;
    let Ok(device) = concordia_rhi_select::new_headless(backend) else {
        return Some("no GPU device to identify the machine".into());
    };
    use concordia_perf::machine::HostProbe;
    let host = concordia_perf::machine::SystemProbe.host(device.caps());
    reference.mismatch(&host)
}

/// Microseconds per call of `work` over `n` calls, best of three runs.
fn micros_each(n: usize, mut work: impl FnMut()) -> f32 {
    (0..3)
        .map(|_| {
            let start = Instant::now();
            for _ in 0..n {
                work();
            }
            start.elapsed().as_secs_f64() * 1e6 / n as f64
        })
        .fold(f64::INFINITY, f64::min) as f32
}

/// Solves `poses` with `bound` on `threads` threads; microseconds per instance.
fn mannequin(bound: &BoundRig, poses: &[Pose], threads: usize) -> f32 {
    let rig = "asset:01a238a6-4c20-7b11-8e2a-5d3f6c7a9b10";
    let instance = RigInstance::new(rig.parse().expect("the mannequin rig's id"));
    let at = Transform::default();
    let per = INSTANCES.div_ceil(threads);
    let total = micros_each(1, || {
        std::thread::scope(|s| {
            for t in 0..threads {
                let (instance, poses) = (&instance, poses);
                s.spawn(move || {
                    for i in t * per..((t + 1) * per).min(INSTANCES) {
                        let pose = &poses[i % poses.len()];
                        std::hint::black_box(bound.solve(pose, &at, instance, None).unwrap());
                    }
                });
            }
        });
    });
    total / INSTANCES as f32
}

/// One 12-joint FABRIK solve at 10 iterations (the reed's stalk, a target it can't settle on in
/// fewer); microseconds.
fn fabrik_12(gate: &mut RigGate) -> f32 {
    let reed = gate.skeleton(scene("reed").skin);
    let rest = component_space(&reed, &reed.rest_pose());
    let chain: Vec<ChainJoint> = rest
        .iter()
        .map(|&(position, rotation)| ChainJoint { position, rotation })
        .collect();
    let target = Vec3::new(1.2, 1.4, 0.9);
    let ten = std::num::NonZeroU32::new(10).unwrap();
    let mut scratch = chain.clone();
    let probe = fabrik(&mut scratch, target, 1e-6, ten, &[]).unwrap();
    assert_eq!(probe.iterations, 10, "the solve runs all 10 iterations");
    micros_each(20_000, || {
        scratch.copy_from_slice(&chain);
        std::hint::black_box(fabrik(&mut scratch, target, 1e-6, ten, &[]).unwrap());
    })
}

/// The crowd scene's `rig.*` systems per tick (ms): each wave of systems is timed between the
/// engine's observations, and the waves that run a rig system are summed.
fn crowd(gate: &mut RigGate) -> f32 {
    gate.scene(&scene("crowd"));
    gate.step(CROWD_TICKS);
    let mut rig = 0.0f64;
    for _ in 0..CROWD_TICKS {
        let mut last = Instant::now();
        gate.engine()
            .step_play_observed(&mut |label, _| {
                let now = Instant::now();
                if label.split(", ").any(|s| s.starts_with("rig.")) {
                    rig += (now - last).as_secs_f64();
                }
                last = now;
            })
            .unwrap();
    }
    (rig * 1000.0 / f64::from(CROWD_TICKS)) as f32
}

/// Item 8: every bar measured in release and judged (a pass, a known gap within its margin, or
/// `NotReference` off the M3 Pro); fails naming the gaps file until 12.0b writes it.
#[test]
fn m12_rig_perf_scale_is_judged() {
    let gaps = gaps();
    if cfg!(debug_assertions) {
        println!("m12 perf: release only (`cargo nextest run --release`); not measured");
        return;
    }
    let mut gate = RigGate::open();
    let bound = gate.bound(RIGS[0], MANNEQUIN_SKIN);
    let walk = gate.clip("asset:01a238a6-4bbe-7725-b1e1-8a4811bd72cb#clip/walk");
    let clip = BoundClip::bind(&walk, bound.skeleton()).unwrap();
    let poses: Vec<Pose> = (0..48)
        .map(|f| {
            let mut pose = bound.skeleton().rest_pose();
            clip.sample(f as f32 / 30.0, &mut pose).unwrap();
            pose
        })
        .collect();
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let measured = [
        mannequin(&bound, &poses, cores),
        mannequin(&bound, &poses, 1),
        fabrik_12(&mut gate),
        crowd(&mut gate),
    ];
    let elsewhere = not_reference();
    let mut failures = Vec::new();
    for (name, value) in BARS.iter().zip(measured) {
        let bar = gaps.bar(name).unwrap();
        let verdict = judge(
            name,
            value,
            bar.limit,
            bar.gaps(false).get(*name),
            gaps.margin,
        );
        match (&elsewhere, verdict) {
            (_, Ok(line)) => println!("m12 perf {line}"),
            (Some(why), Err(e)) => println!("m12 perf NotReference ({why}): {e}"),
            (None, Err(e)) => failures.push(e),
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}
