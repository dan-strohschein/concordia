//! A world where actors walk without a navmesh, for tests of what brains decide.
//!
//! Its walker stands in for navigation: each tick it moves every actor straight at its `NavAgent`'s
//! target by `max_speed` × dt, stops within `target_desired_distance` (0.25 m) and raises
//! `NavArrived` once. At 60 Hz an actor at 3 m/s goes 0.05 m a tick.
#![allow(dead_code)]

use std::num::NonZeroUsize;

use concordia_ai::{
    AiConfig, BbType, BbValue, BehaviorTree, Blackboard, Brain, BtState, NodeKind, Spec, TaskKind,
    Trees, add_ai_processors, insert_ai_resources,
};
use concordia_core::id::{DeterministicIdGen, EntityId};
use concordia_core::jobs::JobSystem;
use concordia_core::math::Vec3;
use concordia_core::rng::SimRng;
use concordia_core::time::TickRate;
use concordia_nav::{NavAgent, NavAgentState, NavArrived, NavStatus};
use concordia_scene::builtin::Transform;
use concordia_terra::{Component, Phase, Schedule, SimLoop, SystemCtx, World, system};

pub const TREE: &str = "a.bt.ron";
pub const NEAR: f32 = 0.25;

pub struct Rig {
    pub world: World,
    pub sim: SimLoop,
    pub ids: DeterministicIdGen,
    pub jobs: JobSystem,
    /// Ticks played.
    pub ticks: u64,
}

pub fn task(kind: TaskKind) -> Spec {
    Spec::new(NodeKind::Task(kind))
}

pub fn wait() -> Spec {
    task(TaskKind::Wait { seconds: 1e6 })
}

pub fn note(key: &str) -> Spec {
    task(TaskKind::SetBlackboard {
        key: key.into(),
        value: BbValue::Bool(true),
    })
}

pub fn build(root: Spec) -> BehaviorTree {
    let keys = [
        ("goal", BbType::Entity),
        ("route", BbType::Entity),
        ("place", BbType::Vec3),
        ("home", BbType::Vec3),
        ("in_danger", BbType::Bool),
        ("ok", BbType::Bool),
        ("bad", BbType::Bool),
    ];
    BehaviorTree::build(keys.map(|(k, t)| (k.to_owned(), t)).into(), root).unwrap()
}

/// `kind`, then `ok` or `bad` on the blackboard, then nothing more.
pub fn told(kind: TaskKind) -> BehaviorTree {
    let seq = |children| Spec::new(NodeKind::Sequence).children(children);
    build(Spec::new(NodeKind::Selector).children(vec![
        seq(vec![task(kind), note("ok"), wait()]),
        seq(vec![note("bad"), wait()]),
    ]))
}

pub fn walker(world: &mut World, ctx: &SystemCtx<'_>) {
    let mut arrived = Vec::new();
    let mut query = world
        .query::<(&NavAgent, &mut Transform, &mut NavAgentState)>()
        .unwrap();
    query.for_each(world, |id, (nav, t, state)| {
        let Some(goal) = nav.target else {
            *state = NavAgentState::default();
            return;
        };
        if state.planned_for != Some(goal) {
            state.planned_for = Some(goal);
            state.status = NavStatus::Moving;
            state.waypoints = vec![goal];
        }
        if state.status != NavStatus::Moving {
            return;
        }
        let d = Vec3::new(goal.x - t.translation.x, 0.0, goal.z - t.translation.z);
        if d.length() <= nav.target_desired_distance {
            state.status = NavStatus::Arrived;
            arrived.push((id, goal, t.translation));
        } else {
            t.translation += d.normalize() * (nav.max_speed * ctx.dt).min(d.length());
        }
    });
    for (id, target, position) in arrived {
        world.signal(
            id,
            NavArrived {
                target,
                position,
                partial: false,
            },
        );
    }
}

pub fn rig(tree: BehaviorTree, threads: usize) -> Rig {
    let mut world = World::new();
    world.insert_resource(SimRng::new(5));
    world.insert_resource(Trees::from_trees([(TREE.to_owned(), tree)]));
    insert_ai_resources(&mut world);
    let mut schedule = Schedule::new();
    add_ai_processors(&mut schedule, AiConfig::default());
    schedule.add_in(Phase::Physics, system("test.walker", walker));
    let sim = SimLoop::new(TickRate::HZ_60, schedule, &mut world).unwrap();
    Rig {
        world,
        sim,
        ids: DeterministicIdGen::new(9),
        jobs: JobSystem::new(NonZeroUsize::new(threads).unwrap()).unwrap(),
        ticks: 0,
    }
}

impl Rig {
    pub fn thing(&mut self, x: f32, z: f32) -> EntityId {
        let id = self.world.spawn(&mut self.ids).unwrap();
        let t = Transform {
            translation: Vec3::new(x, 0.0, z),
            ..Transform::default()
        };
        self.world.insert(id, t).unwrap();
        id
    }

    /// An actor at 3 m/s, facing +Z.
    pub fn actor(&mut self, x: f32, z: f32, goal: Option<EntityId>) -> EntityId {
        let id = self.thing(x, z);
        let tree = self
            .world
            .resource::<Trees>()
            .unwrap()
            .get(TREE)
            .unwrap()
            .clone();
        let mut bb = Blackboard::for_tree(&tree);
        let goal = goal.map_or(BbValue::None, BbValue::Entity);
        bb.set("goal", goal).unwrap();
        let nav = NavAgent {
            max_speed: 3.0,
            target_desired_distance: NEAR,
            ..NavAgent::default()
        };
        self.put(id, bb);
        self.put(id, nav);
        self.put(id, NavAgentState::default());
        self.put(id, BtState::default());
        self.put(id, Brain { tree: TREE.into() });
        id
    }

    pub fn put(&mut self, id: EntityId, c: impl Component) {
        self.world.insert(id, c).unwrap();
    }

    pub fn step(&mut self, ticks: u32) {
        self.sim.step(&mut self.world, &self.jobs, ticks);
        self.ticks += u64::from(ticks);
    }

    pub fn at(&self, id: EntityId) -> Vec3 {
        self.world.get::<Transform>(id).unwrap().translation
    }

    pub fn move_to(&mut self, id: EntityId, x: f32, z: f32) {
        self.world.get_mut::<Transform>(id).unwrap().translation = Vec3::new(x, 0.0, z);
    }

    /// Degrees from +Z toward +X.
    pub fn yaw(&self, id: EntityId) -> f32 {
        let f = self.world.get::<Transform>(id).unwrap().rotation * Vec3::Z;
        f.x.atan2(f.z).to_degrees()
    }

    pub fn target(&self, id: EntityId) -> Option<Vec3> {
        self.world.get::<NavAgent>(id).unwrap().target
    }

    /// Whether the move succeeded or failed (none: still going).
    pub fn ended(&self, id: EntityId) -> Option<bool> {
        let bb = self.world.get::<Blackboard>(id).unwrap();
        let on = |k| bb.get(k) == Some(&BbValue::Bool(true));
        match (on("ok"), on("bad")) {
            (true, _) => Some(true),
            (_, true) => Some(false),
            _ => None,
        }
    }

    /// Ticks until the move ends, watching `each` tick.
    pub fn until_ended(&mut self, id: EntityId, most: u32, mut each: impl FnMut(&Self)) -> u32 {
        for tick in 0..most {
            if self.ended(id).is_some() {
                return tick;
            }
            self.step(1);
            each(self);
        }
        panic!("still going at {:?} after {most} ticks", self.at(id));
    }
}
