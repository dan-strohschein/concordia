//! Crowds that think in groups (M7 7.7, P2): agents near each other share one mind.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use common::{Level, Rig, going, idle};
use concordia_core::id::EntityId;
use concordia_core::math::Vec3;
use concordia_nav::{
    CrowdAgent, CrowdGroup, CrowdMember, CrowdMind, NavAgent, NavAreaGrid, NavArrived, NavStatus,
};
use concordia_scene::builtin::Transform;
use concordia_terra::WorldHash;
use concordia_terra_sim::{Template, TemplateLibrary};
use serde_json::json;

fn mind(group_size: u32) -> CrowdMind {
    CrowdMind {
        template: String::new(),
        group_size,
    }
}

/// A `cols` × `rows` block of agents 1 m apart round `center`, each with `mind`.
fn block(
    level: &mut Level,
    center: Vec3,
    (cols, rows): (u32, u32),
    mind: &CrowdMind,
) -> Vec<EntityId> {
    let middle = Vec3::new(cols as f32 - 1.0, 0.0, rows as f32 - 1.0) * 0.5;
    (0..cols * rows)
        .map(|i| {
            let at = Vec3::new((i % cols) as f32, 0.0, (i / cols) as f32);
            let id = level.crowd_agent(center + at - middle, idle());
            level.world.insert(id, mind.clone()).unwrap();
            id
        })
        .collect()
}

fn groups(rig: &mut Rig) -> BTreeMap<EntityId, CrowdGroup> {
    let mut out = BTreeMap::new();
    let mut query = rig.world.query::<&CrowdGroup>().unwrap();
    query.for_each(&mut rig.world, |id, g| {
        out.insert(id, g.clone());
    });
    out
}

fn member(rig: &Rig, id: EntityId) -> CrowdMember {
    *rig.world.get::<CrowdMember>(id).unwrap()
}

fn send(rig: &mut Rig, group: EntityId, to: Vec3) {
    let mut agent = rig.world.get::<NavAgent>(group).unwrap().clone();
    agent.target = Some(to);
    rig.world.insert(group, agent).unwrap();
}

/// Steps until `group` arrives, for at most `ticks`; how many times it has arrived by the end.
fn arrivals(rig: &mut Rig, group: EntityId, ticks: u32) -> Vec<NavArrived> {
    let mut out = Vec::new();
    for _ in 0..ticks {
        rig.step(1);
        let here = rig.arrived().into_iter().filter(|(id, _)| *id == group);
        out.extend(here.map(|(_, signal)| signal));
    }
    out
}

#[test]
fn agents_near_each_other_share_a_group() {
    // Two blocks 40 m apart, 20 agents each, in groups of up to 20: each block is one group.
    let mut level = Level::floor(40.0, 10.0);
    let mind = mind(20);
    let left = block(&mut level, Vec3::new(-20.0, 0.0, 0.0), (5, 4), &mind);
    let right = block(&mut level, Vec3::new(20.0, 0.0, 0.0), (5, 4), &mind);
    let loner = level.crowd_agent(Vec3::ZERO, idle());
    let mut rig = Rig::new(level);
    rig.step(3);
    let made = groups(&mut rig);
    assert_eq!(made.len(), 2);
    for (block, x) in [(&left, -20.0), (&right, 20.0)] {
        let of: BTreeSet<EntityId> = block.iter().map(|id| member(&rig, *id).group).collect();
        assert_eq!(of.len(), 1, "one group for the block");
        let group = *of.first().unwrap();
        assert_eq!(made[&group].members, 20);
        assert!(rig.pos(group).distance(Vec3::new(x, rig.pos(group).y, 0.0)) < 0.1);
    }
    assert!(
        rig.world.get::<CrowdMember>(loner).is_none(),
        "it has no CrowdMind"
    );
}

#[test]
fn a_group_sends_everyone_with_one_plan_and_arrives_once() {
    let mut level = Level::floor(30.0, 10.0);
    let agents = block(&mut level, Vec3::new(-15.0, 0.0, 0.0), (5, 5), &mind(100));
    // One plan a tick: with a plan each, the 25 would set off over 25 ticks.
    let mut rig = Rig::planning(level, 3, 1, |_| {});
    rig.step(3);
    let group = member(&rig, agents[0]).group;
    let goal = Vec3::new(15.0, 0.0, 0.0);
    send(&mut rig, group, goal);
    rig.step(2);
    for id in &agents {
        assert_eq!(rig.nav(*id).status, NavStatus::Moving);
        assert!(!member(&rig, *id).alone);
    }
    let signals = arrivals(&mut rig, group, 900);
    assert_eq!(signals.len(), 1);
    assert_eq!(signals[0].target, goal);
    for id in &agents {
        let want = goal + member(&rig, *id).place;
        let off = (rig.pos(*id) - want) * Vec3::new(1.0, 0.0, 1.0);
        assert!(off.length() < 1.0, "{id} keeps its place, off by {off}");
    }
    assert!(
        rig.pos(group).x > 13.0,
        "the group stays in the middle of its members"
    );
}

#[test]
fn a_group_walks_round_a_wall_together() {
    // A wall across most of the floor; the way is round its end at z > 6.
    let mut level = Level::floor(20.0, 10.0);
    level.static_box(Vec3::new(0.0, 1.0, -2.0), Vec3::new(0.5, 1.5, 8.0));
    let agents = block(&mut level, Vec3::new(-10.0, 0.0, -4.0), (4, 4), &mind(100));
    let mut rig = Rig::new(level);
    rig.step(3);
    let group = member(&rig, agents[0]).group;
    send(&mut rig, group, Vec3::new(10.0, 0.0, -4.0));
    assert_eq!(arrivals(&mut rig, group, 1500).len(), 1);
    for id in &agents {
        assert!(rig.pos(*id).x > 5.0, "{id} got round: {}", rig.pos(*id));
    }
}

#[test]
fn a_group_sent_to_a_wall_still_arrives() {
    // The goal is at the floor's corner, so most members' places are off the navmesh.
    let mut level = Level::floor(20.0, 20.0);
    let agents = block(&mut level, Vec3::ZERO, (7, 7), &mind(100));
    let mut rig = Rig::new(level);
    rig.step(3);
    let group = member(&rig, agents[0]).group;
    send(&mut rig, group, Vec3::new(19.0, 0.0, 19.0));
    assert_eq!(arrivals(&mut rig, group, 1500).len(), 1);
}

#[test]
fn a_member_cut_off_from_its_group_plans_for_itself() {
    // A wall between the one agent and the other 9; the way round is far longer than a walk
    // straight to the group's path.
    let mut level = Level::floor(30.0, 20.0);
    level.static_box(Vec3::new(-10.0, 1.0, -3.0), Vec3::new(0.5, 1.5, 16.0));
    let mind = mind(100);
    let block = block(&mut level, Vec3::new(-6.0, 0.0, -12.0), (3, 3), &mind);
    let cut_off = level.crowd_agent(Vec3::new(-14.0, 0.0, -12.0), idle());
    level.world.insert(cut_off, mind).unwrap();
    let mut rig = Rig::new(level);
    rig.step(3);
    let group = member(&rig, cut_off).group;
    assert_eq!(member(&rig, block[0]).group, group);
    send(&mut rig, group, Vec3::new(20.0, 0.0, -12.0));
    rig.step(4);
    assert!(member(&rig, cut_off).alone);
    assert!(block.iter().all(|id| !member(&rig, *id).alone));
    rig.step(2400);
    assert!(rig.pos(cut_off).x > 5.0, "{}", rig.pos(cut_off));
}

#[test]
fn members_come_and_go() {
    let mut level = Level::floor(20.0, 10.0);
    let mind = mind(10);
    let agents = block(&mut level, Vec3::ZERO, (3, 3), &mind);
    let mut rig = Rig::new(level);
    rig.step(3);
    let group = member(&rig, agents[0]).group;
    // One without its mind leaves; a newcomer nearby takes a free place; with no mind left the
    // group goes too.
    rig.world.remove::<CrowdMind>(agents[0]).unwrap();
    let id: EntityId = concordia_core::id::name_based(Default::default(), b"new").unwrap();
    rig.world.spawn_with_id(id).unwrap();
    {
        let source = agents[1];
        let (t, a) = (
            *rig.world.get::<Transform>(source).unwrap(),
            rig.world.get::<CrowdAgent>(source).unwrap().clone(),
        );
        rig.world.insert(id, t).unwrap();
        rig.world.insert(id, a).unwrap();
        rig.world.insert(id, idle()).unwrap();
        rig.world.insert(id, mind.clone()).unwrap();
    }
    rig.step(3);
    assert!(rig.world.get::<CrowdMember>(agents[0]).is_none());
    assert_eq!(member(&rig, id).group, group);
    assert_eq!(groups(&mut rig)[&group].members, 9);
    for agent in agents[1..].iter().chain([&id]) {
        rig.world.despawn(*agent).unwrap();
    }
    rig.step(3);
    assert!(groups(&mut rig).is_empty());
    assert!(!rig.world.contains(group));
}

#[test]
fn members_of_a_removed_group_are_grouped_again() {
    let mut level = Level::floor(20.0, 10.0);
    let agents = block(&mut level, Vec3::ZERO, (3, 3), &mind(10));
    let mut rig = Rig::new(level);
    rig.step(3);
    let group = member(&rig, agents[0]).group;
    rig.world.despawn(group).unwrap();
    rig.step(4);
    assert_eq!(groups(&mut rig).len(), 1);
    assert!(rig.world.contains(member(&rig, agents[0]).group));
}

#[test]
fn a_group_without_a_way_fails_with_its_members() {
    let mut level = Level::floor(10.0, 10.0);
    let agents = block(&mut level, Vec3::ZERO, (3, 3), &mind(10));
    let mut rig = Rig::new(level);
    rig.step(3);
    let group = member(&rig, agents[0]).group;
    send(&mut rig, group, Vec3::new(500.0, 0.0, 0.0));
    rig.step(1);
    let failed: Vec<EntityId> = rig.failed().into_iter().map(|(id, _)| id).collect();
    assert_eq!(failed, [group], "only the mind hears of it");
    rig.step(2);
    assert!(
        agents
            .iter()
            .all(|id| rig.nav(*id).status == NavStatus::Failed)
    );
}

#[test]
fn a_group_is_spawned_from_its_minds_template() {
    // The template gives the group a component, as it would a brain.
    let mut level = Level::floor(10.0, 10.0);
    let mut registry = concordia_reflect::TypeRegistry::new();
    concordia_nav::register_types(&mut registry).unwrap();
    let components = [
        ("NavAreaGrid", json!({ "cell_size": 7.0 })),
        ("CrowdAgent", json!({})),
        ("CrowdMind", json!({ "template": "leader" })),
    ];
    let template = Template::new("leader", "A group's mind.", components);
    let compiled = template.compile(&registry).unwrap();
    let library = BTreeMap::from([("leader".to_owned(), Arc::new(compiled))]);
    level
        .world
        .insert_resource(TemplateLibrary(Arc::new(library)));
    let mind = CrowdMind {
        template: "leader".into(),
        group_size: 10,
    };
    let agents = block(&mut level, Vec3::ZERO, (3, 3), &mind);
    let mut rig = Rig::new(level);
    rig.step(2);
    let group = member(&rig, agents[0]).group;
    assert_eq!(rig.world.get::<NavAreaGrid>(group).unwrap().cell_size, 7.0);
    // The template's own crowd settings don't make the mind a walker, or a member of a group.
    assert!(rig.world.get::<CrowdAgent>(group).is_none());
    rig.step(3);
    assert_eq!(groups(&mut rig).len(), 1);
}

/// Hashes at a few ticks of 400 agents in groups of 25 crossing the floor.
fn crossing(threads: usize) -> Vec<WorldHash> {
    let mut level = Level::floor(40.0, 20.0);
    block(&mut level, Vec3::new(-20.0, 0.0, 0.0), (20, 20), &mind(25));
    let mut rig = Rig::with(level, threads, |_| {});
    rig.step(3);
    let made: Vec<EntityId> = groups(&mut rig).into_keys().collect();
    assert_eq!(made.len(), 16);
    for group in made {
        let to = rig.pos(group) + Vec3::new(40.0, 0.0, 0.0);
        send(&mut rig, group, to);
    }
    [1, 60, 240]
        .into_iter()
        .map(|ticks| {
            rig.step(ticks);
            rig.hash()
        })
        .collect()
}

#[test]
fn groups_are_deterministic_across_runs_and_threads() {
    let one = crossing(1);
    assert_eq!(one, crossing(1));
    assert_eq!(one, crossing(8));
}

#[test]
fn an_agent_without_a_mind_keeps_its_own_target() {
    let mut level = Level::floor(20.0, 10.0);
    block(&mut level, Vec3::new(-10.0, 0.0, 0.0), (3, 3), &mind(10));
    let to = Vec3::new(10.0, 0.0, 5.0);
    let own = level.crowd_agent(Vec3::new(-10.0, 0.0, 5.0), going(to, 3.0));
    let mut rig = Rig::new(level);
    rig.step(600);
    assert_eq!(rig.nav(own).status, NavStatus::Arrived);
    assert_eq!(rig.world.get::<NavAgent>(own).unwrap().target, Some(to));
}
