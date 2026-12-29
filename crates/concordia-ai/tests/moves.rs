//! Richer moves (M23a 23a.4): each against hand-computed motion.
//!
//! **The rig** has no navmesh. Its walker stands in for navigation: each tick it moves every actor
//! straight at its `NavAgent`'s target by `max_speed` × dt, stops within `target_desired_distance`
//! (0.25 m) and raises `NavArrived` once. At 60 Hz an actor at 3 m/s goes 0.05 m a tick. What needs
//! walls runs on the whole engine, at the end.

use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::sync::Arc;

use concordia_ai::{
    Abort, Agent, AiConfig, BbType, BbValue, BehaviorTree, Blackboard, Brain, BtState, CmpOp,
    Danger, DangerShape, Memory, Moves, Moving, NodeKind, Pace, Remembered, Route, RouteOrder,
    Sense, Spec, TaskKind, Trees, add_ai_processors, insert_ai_resources,
};
use concordia_api::{Engine, EngineConfig};
use concordia_core::id::{DeterministicIdGen, EntityId, SessionId};
use concordia_core::jobs::JobSystem;
use concordia_core::math::{Quat, Vec3};
use concordia_core::rng::SimRng;
use concordia_core::time::TickRate;
use concordia_nav::{NavAgent, NavAgentState, NavArrived, NavStatus};
use concordia_scene::builtin::Transform;
use concordia_terra::{Component, Phase, Schedule, SimLoop, SystemCtx, World, WorldHash, system};
use serde_json::{Value, json};

const TREE: &str = "a.bt.ron";
const NEAR: f32 = 0.25;

struct Rig {
    world: World,
    sim: SimLoop,
    ids: DeterministicIdGen,
    jobs: JobSystem,
}

fn task(kind: TaskKind) -> Spec {
    Spec::new(NodeKind::Task(kind))
}

fn wait() -> Spec {
    task(TaskKind::Wait { seconds: 1e6 })
}

fn note(key: &str) -> Spec {
    task(TaskKind::SetBlackboard {
        key: key.into(),
        value: BbValue::Bool(true),
    })
}

fn build(root: Spec) -> BehaviorTree {
    let keys = [
        ("goal", BbType::Entity),
        ("route", BbType::Entity),
        ("place", BbType::Vec3),
        ("in_danger", BbType::Bool),
        ("ok", BbType::Bool),
        ("bad", BbType::Bool),
    ];
    BehaviorTree::build(keys.map(|(k, t)| (k.to_owned(), t)).into(), root).unwrap()
}

/// `kind`, then `ok` or `bad` on the blackboard, then nothing more.
fn told(kind: TaskKind) -> BehaviorTree {
    let seq = |children| Spec::new(NodeKind::Sequence).children(children);
    build(Spec::new(NodeKind::Selector).children(vec![
        seq(vec![task(kind), note("ok"), wait()]),
        seq(vec![note("bad"), wait()]),
    ]))
}

fn walker(world: &mut World, ctx: &SystemCtx<'_>) {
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

fn rig(tree: BehaviorTree, threads: usize) -> Rig {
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
    }
}

impl Rig {
    fn thing(&mut self, x: f32, z: f32) -> EntityId {
        let id = self.world.spawn(&mut self.ids).unwrap();
        let t = Transform {
            translation: Vec3::new(x, 0.0, z),
            ..Transform::default()
        };
        self.world.insert(id, t).unwrap();
        id
    }

    /// An actor at 3 m/s, facing +Z.
    fn actor(&mut self, x: f32, z: f32, goal: Option<EntityId>) -> EntityId {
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

    fn put(&mut self, id: EntityId, c: impl Component) {
        self.world.insert(id, c).unwrap();
    }

    fn step(&mut self, ticks: u32) {
        self.sim.step(&mut self.world, &self.jobs, ticks);
    }

    fn at(&self, id: EntityId) -> Vec3 {
        self.world.get::<Transform>(id).unwrap().translation
    }

    fn move_to(&mut self, id: EntityId, x: f32, z: f32) {
        self.world.get_mut::<Transform>(id).unwrap().translation = Vec3::new(x, 0.0, z);
    }

    /// Degrees from +Z toward +X.
    fn yaw(&self, id: EntityId) -> f32 {
        let f = self.world.get::<Transform>(id).unwrap().rotation * Vec3::Z;
        f.x.atan2(f.z).to_degrees()
    }

    fn target(&self, id: EntityId) -> Option<Vec3> {
        self.world.get::<NavAgent>(id).unwrap().target
    }

    /// Whether the move succeeded or failed (none: still going).
    fn ended(&self, id: EntityId) -> Option<bool> {
        let bb = self.world.get::<Blackboard>(id).unwrap();
        let on = |k| bb.get(k) == Some(&BbValue::Bool(true));
        match (on("ok"), on("bad")) {
            (true, _) => Some(true),
            (_, true) => Some(false),
            _ => None,
        }
    }

    /// Ticks until the move ends, watching `each` tick.
    fn until_ended(&mut self, id: EntityId, most: u32, mut each: impl FnMut(&Self)) -> u32 {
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

fn key() -> String {
    "goal".into()
}

#[test]
fn strafing_circles_and_keeps_watching() {
    for (clockwise, sign) in [(false, 1.0f32), (true, -1.0)] {
        let kind = TaskKind::Strafe {
            key: key(),
            radius: 5.0,
            clockwise,
            seconds: 4.0,
        };
        let mut r = rig(told(kind), 1);
        let foe = r.thing(0.0, 0.0);
        let me = r.actor(0.0, 5.0, Some(foe));
        r.put(me, Moves::default());
        let mut swept = 0.0f32;
        let mut last = 0.0f32;
        let ticks = r.until_ended(me, 300, |r| {
            let p = r.at(me);
            assert!((4.4..5.4).contains(&p.length()), "off the circle: {p:?}");
            let angle = p.x.atan2(p.z);
            let d = angle - last;
            swept += d - std::f32::consts::TAU * (d / std::f32::consts::TAU).round();
            last = angle;
        });
        // 4 s at 3 m/s is 12 m of a 31.4 m circle: 2.4 radians, less what the chords cut off.
        assert!((239..=243).contains(&ticks), "{ticks}");
        assert!((2.2..2.6).contains(&(swept * sign)), "{swept}");
        let p = r.at(me);
        let off = r.yaw(me) - (-p.x).atan2(-p.z).to_degrees();
        assert!(
            (off - 360.0 * (off / 360.0).round()).abs() < 5.0,
            "it faces the middle: {off}"
        );
        assert_eq!(r.target(me), None);
    }
}

#[test]
fn a_distance_is_kept_from_both_sides_without_looking_away() {
    let kind = || TaskKind::KeepDistance {
        key: key(),
        min: 4.0,
        max: 6.0,
    };
    // Too near: from 2 m to the middle of the band, 5 m, but it stops as soon as it is inside.
    for (start, end) in [(2.0, 4.0), (9.0, 6.0)] {
        let mut r = rig(told(kind()), 1);
        let foe = r.thing(0.0, 0.0);
        let me = r.actor(0.0, start, Some(foe));
        r.put(me, Moves::default());
        r.until_ended(me, 200, |_| {});
        assert_eq!(r.ended(me), Some(true));
        assert!(
            (r.at(me).z - end).abs() < 0.11 && r.at(me).x.abs() < 1e-3,
            "{:?}",
            r.at(me)
        );
        assert!(
            (r.yaw(me).abs() - 180.0).abs() < 1.0,
            "facing them: {}",
            r.yaw(me)
        );
        assert_eq!(r.target(me), None);
    }
    let mut r = rig(told(kind()), 1);
    let foe = r.thing(0.0, 0.0);
    let me = r.actor(0.0, 5.0, Some(foe));
    r.step(2);
    assert_eq!(
        (r.ended(me), r.at(me).z),
        (Some(true), 5.0),
        "already there"
    );
}

#[test]
fn dodging_leaves_the_danger_area_by_the_short_side() {
    let mut r = rig(told(TaskKind::Dodge), 1);
    // 8 by 2 m, turned a quarter: its short way out is along X. The actor is 0.3 m off its middle.
    let area = r.thing(0.0, 0.0);
    r.world.get_mut::<Transform>(area).unwrap().rotation =
        Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
    let shape = DangerShape::Rect {
        half_x: 4.0,
        half_z: 1.0,
    };
    r.put(area, Danger { shape });
    let me = r.actor(0.3, 1.0, None);
    r.step(1);
    assert_eq!(
        r.ended(me),
        Some(false),
        "it hasn't noticed yet, so there is nothing to dodge"
    );

    let watch = Spec::new(NodeKind::Selector).children(vec![
        Spec::new(NodeKind::Condition {
            key: "in_danger".into(),
            op: CmpOp::Eq,
            value: BbValue::Bool(true),
            abort: Abort::Lower,
        })
        .children(vec![Spec::new(NodeKind::Sequence).children(vec![
            task(TaskKind::Dodge),
            note("ok"),
            wait(),
        ])]),
        wait(),
    ]);
    let mut r = rig(build(watch), 1);
    let area = r.thing(0.0, 0.0);
    r.world.get_mut::<Transform>(area).unwrap().rotation =
        Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
    r.put(area, Danger { shape });
    let me = r.actor(0.3, 1.0, None);
    r.step(11);
    assert_eq!(r.at(me).x, 0.3, "nobody reacts in under 0.2 s");
    let ticks = r.until_ended(me, 60, |_| {});
    let p = r.at(me);
    let edge = 1.0 + r.world.get::<NavAgent>(me).unwrap().radius;
    assert!(
        (edge - 0.01..edge + 0.1).contains(&p.x) && (p.z - 1.0).abs() < 1e-3,
        "{p:?}"
    );
    // Up to 0.3 s to react, then (edge - 0.3) m at 0.05 m a tick.
    assert!(
        ticks <= 9 + ((edge - 0.3) / 0.05).ceil() as u32 + 3,
        "{ticks}"
    );
    r.step(2);
    let bb = r.world.get::<Blackboard>(me).unwrap();
    assert_eq!(bb.get("in_danger"), Some(&BbValue::Bool(false)));
}

#[test]
fn dodging_one_area_does_not_step_into_another() {
    let tree = Spec::new(NodeKind::Sequence).children(vec![
        task(TaskKind::Wait { seconds: 0.5 }),
        task(TaskKind::Dodge),
        note("ok"),
        wait(),
    ]);
    let mut r = rig(build(tree), 1);
    // Two discs of 2 m, 2 m apart, with the actor in both; it is nearest the second's far side.
    for x in [0.0, 2.0] {
        let id = r.thing(x, 0.0);
        let shape = DangerShape::Circle { radius: 2.0 };
        r.put(id, Danger { shape });
    }
    let me = r.actor(1.2, 0.1, None);
    r.until_ended(me, 200, |_| {});
    let p = r.at(me);
    for x in [0.0, 2.0] {
        assert!(p.distance(Vec3::new(x, 0.0, 0.0)) > 2.0, "{p:?}");
    }
    // Asked not to, it never notices.
    let mut r = rig(told(TaskKind::Dodge), 1);
    let id = r.thing(0.0, 0.0);
    r.put(id, Danger::default());
    let me = r.actor(0.0, 0.5, None);
    let still = Moves {
        can_dodge: false,
        ..Moves::default()
    };
    r.put(me, still);
    r.step(60);
    assert_eq!((r.ended(me), r.at(me).z), (Some(false), 0.5));
}

#[test]
fn fleeing_runs_straight_away_until_far_enough() {
    let kind = TaskKind::Flee {
        key: key(),
        distance: 12.0,
    };
    let mut r = rig(told(kind), 1);
    let foe = r.thing(0.0, 0.0);
    let me = r.actor(2.0, 0.0, Some(foe));
    let quick = Moves {
        walk: 1.0,
        run: 6.0,
        ..Moves::default()
    };
    r.put(me, quick);
    let ticks = r.until_ended(me, 300, |_| {});
    let p = r.at(me);
    assert!((11.99..12.11).contains(&p.x) && p.z.abs() < 0.05, "{p:?}");
    // 10 m at 6 m/s, 0.1 m a tick; no stop at the goals in between.
    assert!((100..=106).contains(&ticks), "{ticks}");
    assert!(
        (r.yaw(me) - 90.0).abs() < 1.0,
        "it looks where it runs: {}",
        r.yaw(me)
    );
    assert_eq!(r.target(me), None);
}

/// The points a patrol stopped or turned at, in order, as indices.
fn visits(order: RouteOrder, start: f32, ticks: u32) -> (Vec<usize>, Option<bool>) {
    let kind = TaskKind::Patrol {
        route_key: String::new(),
    };
    let mut r = rig(told(kind), 1);
    let me = r.actor(start, 0.0, None);
    r.put(
        me,
        Route {
            points: vec![[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [4.0, 0.0, 0.0]],
            order,
            wait_seconds: 0.0,
        },
    );
    let mut goals: Vec<usize> = Vec::new();
    for _ in 0..ticks {
        r.step(1);
        if let Some(g) = r.target(me) {
            let k = (g.x / 2.0) as usize;
            if goals.last() != Some(&k) {
                goals.push(k);
            }
        }
    }
    (goals, r.ended(me))
}

#[test]
fn a_patrol_walks_every_point_in_its_order() {
    let (goals, end) = visits(RouteOrder::Loop, 0.0, 420);
    assert!(
        goals.starts_with(&[1, 2, 0, 1, 2]) || goals.starts_with(&[0, 1, 2, 0, 1, 2]),
        "{goals:?}"
    );
    assert_eq!(end, None);
    let (goals, _) = visits(RouteOrder::BackAndForth, 1.6, 420);
    assert!(
        goals.starts_with(&[1, 2, 1, 0, 1, 2]),
        "from the nearest point: {goals:?}"
    );
    let (goals, end) = visits(RouteOrder::Once, 0.6, 420);
    assert!(
        goals.ends_with(&[1, 2]) && end == Some(true),
        "{goals:?} {end:?}"
    );
}

#[test]
fn a_patrol_waits_at_each_point_and_reads_anothers_route() {
    let kind = TaskKind::Patrol {
        route_key: "route".into(),
    };
    let mut r = rig(told(kind), 1);
    let path = r.thing(0.0, 0.0);
    let route = Route {
        points: vec![[0.0, 0.0, 0.0], [0.0, 0.0, 3.0]],
        wait_seconds: 1.0,
        ..Route::default()
    };
    r.put(path, route);
    let me = r.actor(0.0, 0.0, None);
    let route = BbValue::Entity(path);
    r.world
        .get_mut::<Blackboard>(me)
        .unwrap()
        .set("route", route)
        .unwrap();
    r.step(58);
    assert_eq!(r.at(me).z, 0.0, "waiting a second");
    r.step(30);
    assert!((1.2..1.5).contains(&r.at(me).z), "{:?}", r.at(me));
    // A patrol without a route fails.
    let mut r = rig(
        told(TaskKind::Patrol {
            route_key: String::new(),
        }),
        1,
    );
    let me = r.actor(0.0, 0.0, None);
    r.step(2);
    assert_eq!(r.ended(me), Some(false));
}

#[test]
fn wandering_stays_within_its_radius_and_varies() {
    let kind = TaskKind::Wander {
        radius: 6.0,
        around_key: key(),
    };
    let mut r = rig(told(kind), 1);
    let home = r.thing(10.0, 10.0);
    let ids: Vec<_> = (0..12).map(|_| r.actor(10.0, 10.0, Some(home))).collect();
    r.step(1);
    let goals: Vec<Vec3> = ids.iter().map(|id| r.target(*id).unwrap()).collect();
    let from = Vec3::new(10.0, 0.0, 10.0);
    assert!(goals.iter().all(|g| g.distance(from) <= 6.0), "{goals:?}");
    for (i, a) in goals.iter().enumerate() {
        assert!(
            goals[..i].iter().all(|b| a.distance(*b) > 0.01),
            "{goals:?}"
        );
    }
    r.step(140);
    for (id, goal) in ids.iter().zip(&goals) {
        assert_eq!(r.ended(*id), Some(true));
        assert!(r.at(*id).distance(*goal) <= NEAR + 0.01);
    }
}

#[test]
fn investigating_goes_to_the_last_known_place_and_looks_around() {
    let kind = TaskKind::Investigate {
        key: key(),
        seconds: 3.0,
    };
    let mut r = rig(told(kind), 1);
    let foe = r.thing(40.0, 0.0);
    let me = r.actor(0.0, 0.0, Some(foe));
    r.put(me, Moves::default());
    r.put(
        me,
        Memory {
            entries: vec![Remembered {
                entity: foe,
                position: [0.0, 0.0, 3.0],
                last_tick: 0,
                strength: 1.0,
                sense: Sense::Sight,
            }],
        },
    );
    let mut yaws: Vec<f32> = Vec::new();
    let ticks = r.until_ended(me, 400, |r| yaws.push(r.yaw(me)));
    assert!((r.at(me).z - (3.0 - NEAR)).abs() < 0.06, "{:?}", r.at(me));
    // 55 ticks of walking, then 180 of looking.
    assert!((233..=239).contains(&ticks), "{ticks}");
    let most = yaws.iter().copied().fold(f32::MIN, f32::max);
    let least = yaws.iter().copied().fold(f32::MAX, f32::min);
    assert!(
        (most - 80.0).abs() < 1.0 && (least + 80.0).abs() < 1.0,
        "{least} {most}"
    );
    assert!(yaws.last().unwrap().abs() < 1.0, "it ends looking ahead");
}

#[test]
fn staying_near_follows_only_when_too_far() {
    let kind = TaskKind::StayNear {
        key: key(),
        distance: 4.0,
    };
    let mut r = rig(told(kind), 1);
    let friend = r.thing(0.0, 0.0);
    let me = r.actor(3.5, 0.0, Some(friend));
    r.step(30);
    assert_eq!(r.at(me).x, 3.5, "near enough");
    r.move_to(friend, -4.0, 0.0);
    r.step(200);
    let x = r.at(me).x;
    assert!((-1.3..=-1.1).contains(&x), "0.7 of 4 m away: {x}");
    assert_eq!((r.target(me), r.ended(me)), (None, None));
    r.world.despawn(friend).unwrap();
    r.step(2);
    assert_eq!(r.ended(me), Some(false), "nobody to stay near");
}

#[test]
fn a_move_stopped_midway_leaves_no_goal_behind() {
    let far = 500.0;
    let kinds = [
        TaskKind::Strafe {
            key: key(),
            radius: 5.0,
            clockwise: false,
            seconds: 0.0,
        },
        TaskKind::KeepDistance {
            key: key(),
            min: far,
            max: far + 1.0,
        },
        TaskKind::Flee {
            key: key(),
            distance: far,
        },
        TaskKind::Patrol {
            route_key: String::new(),
        },
        TaskKind::Wander {
            radius: far,
            around_key: String::new(),
        },
        TaskKind::Investigate {
            key: "place".into(),
            seconds: 1.0,
        },
        TaskKind::StayNear {
            key: key(),
            distance: 1.0,
        },
    ];
    for kind in kinds {
        for switch_off in [false, true] {
            let name = format!("{kind:?}, switched off: {switch_off}");
            // While `ok` isn't set, move; once it is, stand still.
            let moving = Spec::new(NodeKind::Condition {
                key: "ok".into(),
                op: CmpOp::Ne,
                value: BbValue::Bool(true),
                abort: Abort::SelfOnly,
            })
            .children(vec![task(kind.clone())]);
            let root = Spec::new(NodeKind::Selector).children(vec![moving, wait()]);
            let mut r = rig(build(root), 1);
            let foe = r.thing(0.0, 0.0);
            let me = r.actor(3.0, 0.0, Some(foe));
            r.put(
                me,
                Route {
                    points: vec![[0.0, 0.0, far]],
                    ..Route::default()
                },
            );
            let place = BbValue::Vec3([0.0, 0.0, far]);
            r.world
                .get_mut::<Blackboard>(me)
                .unwrap()
                .set("place", place)
                .unwrap();
            r.step(10);
            assert!(r.target(me).is_some(), "{name}");
            if switch_off {
                r.put(
                    me,
                    Agent {
                        enabled: false,
                        ..Agent::default()
                    },
                );
            } else {
                let mut bb = r.world.get::<Blackboard>(me).unwrap().clone();
                bb.set("ok", BbValue::Bool(true)).unwrap();
                r.put(me, bb);
            }
            r.step(3);
            assert_eq!(r.target(me), None, "{name}");
            assert!(
                r.world.get::<Moving>(me).unwrap().steps.is_empty(),
                "{name}"
            );
            let stopped = r.at(me);
            r.step(10);
            assert_eq!(r.at(me), stopped, "{name}");
        }
    }
}

#[test]
fn an_actor_faces_where_it_walks_only_with_moves() {
    let go = |pace| {
        let kind = TaskKind::MoveTo {
            key: "goal".into(),
            follow: false,
            pace,
        };
        rig(told(kind), 1)
    };
    let mut r = go(Pace::Run);
    let goal = r.thing(30.0, 0.0);
    let [plain, turning, scripted] = [0.0; 3].map(|x| r.actor(x, 0.0, Some(goal)));
    let slow = Moves {
        run: 6.0,
        turn: 90.0,
        ..Moves::default()
    };
    r.put(turning, slow);
    r.put(
        scripted,
        Moves {
            face_travel: false,
            ..slow
        },
    );
    r.step(31);
    // 90 degrees a second for just under half a second.
    assert!(
        (40.0..=46.0).contains(&r.yaw(turning)),
        "{}",
        r.yaw(turning)
    );
    assert_eq!((r.yaw(plain), r.yaw(scripted)), (0.0, 0.0));
    r.step(40);
    assert!((r.yaw(turning) - 90.0).abs() < 0.1);
    // Its own speed: 0.1 m a tick against 0.05.
    let ratio = r.at(turning).x / r.at(plain).x;
    assert!((ratio - 2.0).abs() < 0.01, "{ratio}");
    let mut r = go(Pace::Walk);
    let goal = r.thing(30.0, 0.0);
    let me = r.actor(0.0, 0.0, Some(goal));
    r.put(
        me,
        Moves {
            walk: 1.5,
            ..Moves::default()
        },
    );
    r.step(61);
    assert!((r.at(me).x - 1.5).abs() < 0.06, "{:?}", r.at(me));
}

fn crowd(threads: usize) -> WorldHash {
    let any = |kinds: Vec<TaskKind>| {
        let weights = vec![1.0; kinds.len()];
        let picks = kinds.into_iter().map(task).collect();
        Spec::new(NodeKind::Loop { count: 0 }).children(vec![
            Spec::new(NodeKind::RandomSelector { weights }).children(picks),
        ])
    };
    let tree = any(vec![
        TaskKind::Wander {
            radius: 5.0,
            around_key: String::new(),
        },
        TaskKind::Strafe {
            key: key(),
            radius: 6.0,
            clockwise: true,
            seconds: 0.5,
        },
        TaskKind::KeepDistance {
            key: key(),
            min: 3.0,
            max: 5.0,
        },
        TaskKind::Dodge,
        TaskKind::Flee {
            key: key(),
            distance: 9.0,
        },
        TaskKind::Wait { seconds: 0.1 },
    ]);
    let mut r = rig(build(tree), threads);
    let foes = [r.thing(0.0, 0.0), r.thing(12.0, 3.0)];
    for foe in foes {
        let shape = DangerShape::Circle { radius: 4.0 };
        r.put(foe, Danger { shape });
    }
    for i in 0..100usize {
        let (x, z) = ((i * 7 % 40) as f32 / 2.0, (i * 3 % 17) as f32);
        let id = r.actor(x, z, Some(foes[i % 2]));
        if i % 3 > 0 {
            r.put(id, Moves::default());
        }
    }
    r.step(240);
    r.world.state_hash().unwrap()
}

#[test]
fn moves_are_the_same_at_1_and_8_threads() {
    assert_eq!(crowd(1), crowd(8));
}

#[test]
fn malformed_moves_are_refused() {
    let refused = |kind| {
        let keys = BTreeMap::from([
            ("who".to_owned(), BbType::Entity),
            ("spot".to_owned(), BbType::Vec3),
            ("word".to_owned(), BbType::Text),
        ]);
        BehaviorTree::build(keys, task(kind)).is_err()
    };
    let flee = |key: &str, distance| TaskKind::Flee {
        key: key.into(),
        distance,
    };
    assert!(!refused(flee("who", 5.0)) && !refused(flee("spot", 5.0)));
    assert!(refused(flee("nobody", 5.0)) && refused(flee("who", 0.0)));
    assert!(refused(flee("who", f32::NAN)) && refused(flee("who", -1.0)));
    let keep = |min, max| TaskKind::KeepDistance {
        key: "who".into(),
        min,
        max,
    };
    assert!(!refused(keep(0.0, 2.0)) && refused(keep(3.0, 2.0)) && refused(keep(2.0, 2.0)));
    let patrol = |key: &str| TaskKind::Patrol {
        route_key: key.into(),
    };
    assert!(!refused(patrol("")) && !refused(patrol("who")));
    assert!(refused(patrol("spot")) && refused(patrol("nobody")));
}

/// The whole engine: a 20 by 20 m floor with a wall across x ±3 at z ±0.5, and one walking actor.
struct Yard {
    _dir: tempfile::TempDir,
    engine: Engine,
    session: SessionId,
    actor: Value,
}

fn at(x: f32, y: f32, z: f32) -> Value {
    json!({"translation": [x, y, z], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]})
}

fn solid(position: Value, half: [f32; 3]) -> Value {
    json!({"Transform": position, "RigidBody": {"kind": "Static"},
        "Collider": {"shape": {"Box": {"half_extents": half}}}})
}

impl Yard {
    fn new(tree: &BehaviorTree, (x, z): (f32, f32), thing: Value) -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("ai")).unwrap();
        let text = concordia_scene::write_document(tree).unwrap();
        std::fs::write(dir.path().join("ai/a.bt.ron"), text).unwrap();
        let mut config = EngineConfig::new(dir.path());
        config.deterministic_ids = Some(7);
        config.journal.sync = false;
        config.modules = vec![
            Arc::new(concordia_physics::PhysicsModule::default()),
            Arc::new(concordia_nav::NavModule::default()),
            Arc::new(concordia_ai::AiModule::default()),
        ];
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        let mut yard = Self {
            _dir: dir,
            engine,
            session,
            actor: Value::Null,
        };
        yard.ok(
            "session.open",
            json!({"client": "test", "actor": "agent:test"}),
        );
        yard.ok(
            "scene.new",
            json!({"path": "scenes/a.scene.ron", "name": "A"}),
        );
        yard.spawn(solid(at(0.0, -0.5, 0.0), [10.0, 0.5, 10.0]));
        yard.spawn(solid(at(0.0, 2.0, 0.0), [3.0, 2.0, 0.5]));
        yard.spawn(json!({"Transform": at(0.0, 0.0, 0.0), "NavMeshVolume": {"half_extents": [12.0, 5.0, 12.0]}}));
        let thing = yard.spawn(thing);
        let bb = serde_json::to_value(Blackboard::for_tree(tree)).unwrap();
        let mut bb = bb;
        bb["values"]["goal"] = json!({"Entity": thing});
        yard.actor = yard.spawn(json!({
            "Transform": at(x, 0.05, z), "ai.Brain": {"tree": "ai/a.bt.ron"}, "ai.Blackboard": bb,
            "NavAgent": {"max_speed": 4.0}, "CharacterController": {}, "CharacterMotion": {}, "ai.Moves": {},
        }));
        yard
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        self.engine
            .call(self.session, method, params.clone())
            .unwrap_or_else(|e| panic!("{method} {params}: {e:?}"))
    }

    fn spawn(&mut self, components: Value) -> Value {
        self.ok("entity.spawn", json!({"components": components}))["id"].clone()
    }

    /// Steps until the move ends: whether it succeeded, and where.
    fn finish(&mut self) -> (bool, f64, f64) {
        for _ in 0..80 {
            self.ok("sim.step", json!({"ticks": 10}));
            let id = self.actor.clone();
            let entity = self.ok("entity.get", json!({"id": id, "world": "play"}));
            let values = &entity["components"]["ai.Blackboard"]["values"];
            let on = |k: &str| values[k] == json!({"Bool": true});
            if on("ok") || on("bad") {
                let p = &entity["components"]["Transform"]["translation"];
                return (on("ok"), p[0].as_f64().unwrap(), p[2].as_f64().unwrap());
            }
        }
        let id = self.actor.clone();
        panic!(
            "the move never ended: {:#}",
            self.ok("entity.get", json!({"id": id, "world": "play"}))
        );
    }
}

#[test]
fn a_cornered_actor_fails_to_flee() {
    let flee = |distance| {
        told(TaskKind::Flee {
            key: key(),
            distance,
        })
    };
    let foe = json!({"Transform": at(4.0, 0.0, 4.0)});
    let mut yard = Yard::new(&flee(5.0), (5.0, 5.0), foe.clone());
    let (ok, x, z) = yard.finish();
    assert!(
        ok && (x - 4.0).hypot(z - 4.0) >= 5.0,
        "there was room: {x} {z}"
    );
    // The floor's corner is 8.5 m away: it runs there, and then there is nowhere left.
    let mut yard = Yard::new(&flee(30.0), (5.0, 5.0), foe);
    let (ok, x, z) = yard.finish();
    assert!(!ok && x > 7.5 && z > 7.5, "cornered: {ok} {x} {z}");
}

#[test]
fn dodging_beside_a_wall_goes_round_the_way_that_is_open() {
    let tree = build(Spec::new(NodeKind::Sequence).children(vec![
        task(TaskKind::Wait { seconds: 0.5 }),
        task(TaskKind::Dodge),
        note("ok"),
        wait(),
    ]));
    // The straight way out, +Z, is through the wall.
    let area = json!({"Transform": at(0.0, 0.0, -1.6), "ai.Danger": {"shape": {"Circle": {"radius": 1.5}}}});
    let mut yard = Yard::new(&tree, (0.0, -1.3), area);
    let (_, x, z) = yard.finish();
    assert!(x.hypot(z + 1.6) > 1.5 && z < -0.5, "{x} {z}");
    assert!(x.abs() < 3.0, "not around the wall: {x} {z}");
}
