//! One crowd tick at 10,000 and 100,000 agents (`just bench -p concordia-terra-crowd`); results recorded in
//! `BASELINE.md`, with no pass/fail line (`crowd_of_10k_agents_avoids_overlap` is M7 7.7's).
#![allow(missing_docs)]

#[path = "../tests/common/mod.rs"]
mod common;

use common::{Level, Rig, going};
use concordia_core::id::EntityId;
use concordia_core::math::Vec3;
use concordia_nav::{CrowdAgent, CrowdGroup, CrowdMind, NavAgent};
use concordia_scene::builtin::{Transform, lod_position};
use concordia_terra::{LodProfile, Phase, lod_system};
use criterion::{Criterion, criterion_group, criterion_main};

/// Ticks before timing: every agent is planned for after 157.
const WARM_UP_TICKS: u32 = 160;

/// 2.5c.1's lattice of `side` × `side` agents (1.5 m apart, each walking to the point opposite the
/// centre), planned and walking; `lod` adds a viewer at one corner with the template example's
/// profile. With a `mind`, its groups are sent instead.
fn field(side: usize, threads: usize, avoidance: bool, lod: bool, mind: Option<&CrowdMind>) -> Rig {
    let edge = 0.75 * side as f32;
    let mut level = Level::floor(edge + 5.0, edge + 5.0);
    let crowd = CrowdAgent {
        avoidance: avoidance.then(Default::default),
        ..CrowdAgent::default()
    };
    let mut ids: Vec<EntityId> = Vec::new();
    for i in 0..side {
        for j in 0..side {
            let along = |k: usize| 0.75 - edge + 1.5 * k as f32;
            let at = Vec3::new(along(i), 0.0, along(j));
            let target = Vec3::new(-at.x, 0.0, -at.z);
            let id = level.crowd_agent_with(at, going(target, 3.0), crowd.clone());
            if let Some(mind) = mind {
                level.world.insert(id, mind.clone()).unwrap();
            }
            ids.push(id);
        }
    }
    if lod {
        let profile = LodProfile::new([20.0, 60.0, 120.0], [2, 4, 8], 2.0).unwrap();
        level.lod(Vec3::new(-edge, 0.0, -edge), &ids, profile);
    }
    let plans = (side * side).div_ceil(156) as u32;
    let mut rig = Rig::planning(level, threads, plans, |schedule| {
        if lod {
            schedule.add_in(Phase::PrePhysics, lod_system(lod_position));
        }
    });
    if mind.is_some() {
        send_groups(&mut rig);
    }
    rig.step(WARM_UP_TICKS);
    rig
}

/// Sends every group to the point opposite the centre.
fn send_groups(rig: &mut Rig) {
    rig.step(3);
    let mut groups = Vec::new();
    let mut query = rig
        .world
        .query::<(&CrowdGroup, &NavAgent, &Transform)>()
        .unwrap();
    query.for_each(&mut rig.world, |id, (_, agent, t)| {
        let at = t.translation;
        let target = Some(Vec3::new(-at.x, at.y, -at.z));
        groups.push((
            id,
            NavAgent {
                target,
                ..agent.clone()
            },
        ));
    });
    for (id, agent) in groups {
        rig.world.insert(id, agent).unwrap();
    }
}

fn crowd_10k(c: &mut Criterion) {
    let mut group = c.benchmark_group("crowd_10k");
    group.sample_size(20);
    for (avoidance, lod, name) in [
        (false, false, "plain"),
        (false, true, "lod"),
        (true, false, "avoidance"),
        (true, true, "avoidance_lod"),
    ] {
        for threads in [1, 8] {
            let mut rig = field(100, threads, avoidance, lod, None);
            group.bench_function(format!("{name}_{threads}_threads"), |b| {
                b.iter(|| rig.step(1));
            });
        }
    }
    group.finish();
}

/// M7 7.9's gate: 99,856 agents, avoiding, with LOD.
fn crowd_100k(c: &mut Criterion) {
    let mut group = c.benchmark_group("crowd_100k");
    group.sample_size(10);
    let mind = CrowdMind::default();
    let runs = [
        ("avoidance_lod", None, 1),
        ("avoidance_lod", None, 8),
        ("avoidance_lod", None, 16),
        ("avoidance_lod", None, 24),
        ("groups", Some(&mind), 8),
        ("groups", Some(&mind), 16),
    ];
    for (name, mind, threads) in runs {
        let mut rig = field(316, threads, true, true, mind);
        group.bench_function(format!("{name}_{threads}_threads"), |b| {
            b.iter(|| rig.step(1));
        });
        for (step, took) in rig.times().into_iter().take(12) {
            println!("  {step}: {:.2} ms", took.as_secs_f64() * 1e3);
        }
    }
    group.finish();
}

criterion_group!(benches, crowd_10k, crowd_100k);
criterion_main!(benches);
