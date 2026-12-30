//! Actors under the game's control (M23a 23a.1, gaps G1–G6): brains that appear in play, following,
//! actions the game carries out, timed turns, switching off, swapping trees, and interests.

use std::collections::BTreeMap;
use std::num::NonZeroUsize;

use concordia_ai::{
    Acting, Agent, AiActAborted, AiActDone, AiActStarted, AiConfig, AiNoise, AiTell, BbType,
    BbValue, BehaviorTree, Blackboard, Brain, BtState, Faction, Interest, Interests, Memory,
    NodeKind, Notice, Pace, Perceiver, Pick, Spec, TaskKind, Trees, add_ai_processors,
    insert_ai_resources,
};
use concordia_core::id::{DeterministicIdGen, EntityId};
use concordia_core::jobs::JobSystem;
use concordia_core::math::{Quat, Vec3};
use concordia_core::rng::SimRng;
use concordia_core::time::TickRate;
use concordia_nav::NavAgent;
use concordia_scene::builtin::Transform;
use concordia_terra::{Component, Schedule, SimLoop, World};

const TREE: &str = "a.bt.ron";
const OTHER: &str = "b.bt.ron";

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

/// `body`, then `ok` or `bad` on the blackboard, then nothing more.
fn told(body: Spec) -> BehaviorTree {
    let keys = BTreeMap::from([
        ("goal".into(), BbType::Entity),
        ("ok".into(), BbType::Bool),
        ("bad".into(), BbType::Bool),
    ]);
    let seq = |children| Spec::new(NodeKind::Sequence).children(children);
    let root = Spec::new(NodeKind::Selector).children(vec![
        seq(vec![body, note("ok"), wait()]),
        seq(vec![note("bad"), wait()]),
    ]);
    BehaviorTree::build(keys, root).unwrap()
}

fn follow() -> BehaviorTree {
    told(task(TaskKind::MoveTo {
        key: "goal".into(),
        follow: true,
        pace: Pace::Walk,
    }))
}

fn act(limit_seconds: f32) -> TaskKind {
    TaskKind::Act {
        action: "wave".into(),
        target_key: String::new(),
        limit_seconds,
    }
}

struct Setup {
    world: World,
    sim: SimLoop,
    ids: DeterministicIdGen,
    jobs: JobSystem,
}

fn setup(trees: &[(&str, BehaviorTree)]) -> Setup {
    let mut world = World::new();
    world.insert_resource(SimRng::new(3));
    world.insert_resource(Trees::from_trees(
        trees.iter().map(|(n, t)| ((*n).to_owned(), t.clone())),
    ));
    insert_ai_resources(&mut world);
    let mut schedule = Schedule::new();
    add_ai_processors(&mut schedule, AiConfig::default());
    let sim = SimLoop::new(TickRate::HZ_60, schedule, &mut world).unwrap();
    Setup {
        world,
        sim,
        ids: DeterministicIdGen::new(9),
        jobs: JobSystem::new(NonZeroUsize::MIN).unwrap(),
    }
}

fn at(x: f32, z: f32) -> Transform {
    Transform {
        translation: Vec3::new(x, 0.0, z),
        ..Transform::default()
    }
}

impl Setup {
    fn thing(&mut self, t: Transform) -> EntityId {
        let id = self.world.spawn(&mut self.ids).unwrap();
        self.world.insert(id, t).unwrap();
        id
    }

    /// An actor with only a brain: `ai.prepare` gives it the rest.
    fn actor(&mut self, tree: &str) -> EntityId {
        let id = self.thing(Transform::default());
        self.world.insert(id, Brain { tree: tree.into() }).unwrap();
        self.world.insert(id, NavAgent::default()).unwrap();
        id
    }

    /// An actor ready to think, with `goal` on its blackboard.
    fn seeker(&mut self, goal: EntityId) -> EntityId {
        let id = self.actor(TREE);
        self.step(1);
        self.tell(id, "goal", BbValue::Entity(goal));
        self.step(2);
        id
    }

    fn step(&mut self, ticks: u32) {
        self.sim.step(&mut self.world, &self.jobs, ticks);
    }

    fn tell(&mut self, id: EntityId, key: &str, value: BbValue) {
        let key = key.into();
        self.world.signal(id, AiTell { key, value });
    }

    fn switch(&mut self, id: EntityId, enabled: bool) {
        self.world
            .insert(
                id,
                Agent {
                    enabled,
                    ..Agent::default()
                },
            )
            .unwrap();
    }

    fn key(&self, id: EntityId, key: &str) -> Option<BbValue> {
        self.world.get::<Blackboard>(id)?.get(key).cloned()
    }

    fn is(&self, id: EntityId, key: &str) -> bool {
        self.key(id, key) == Some(BbValue::Bool(true))
    }

    fn walking_to(&self, id: EntityId) -> Option<Vec3> {
        self.world.get::<NavAgent>(id).unwrap().target
    }

    /// Steps tick by tick, counting `S` raised on `id`.
    fn raised<S: Component + Clone>(&mut self, id: EntityId, ticks: u32) -> Vec<S> {
        let mut out = Vec::new();
        for _ in 0..ticks {
            self.step(1);
            let new = self.world.pending_signals::<S>().into_iter();
            out.extend(new.filter(|(t, _)| *t == id).map(|(_, s)| s.clone()));
        }
        out
    }
}

#[test]
fn a_brain_spawned_in_play_thinks_on_its_next_turn() {
    let mut s = setup(&[(TREE, told(note("ok")))]);
    s.step(5);
    let id = s.actor(TREE);
    s.world.insert(id, Perceiver::default()).unwrap();
    s.step(1);
    assert!(
        s.world.get::<BtState>(id).is_some(),
        "set up on its first tick"
    );
    assert!(s.world.get::<Memory>(id).is_some());
    s.step(1);
    assert!(s.is(id, "ok"), "it thinks on the next");
}

#[test]
fn a_brain_naming_an_unloaded_tree_stays_idle() {
    let mut s = setup(&[]);
    let id = s.actor("missing.bt.ron");
    s.step(3);
    assert!(s.world.get::<Blackboard>(id).is_none());
    let trees = s.world.resource::<Trees>().unwrap();
    let why = trees.get("missing.bt.ron").unwrap_err();
    assert!(why.contains("[ai] preload"), "{why}");
}

#[test]
fn move_to_follows_a_target_that_moves() {
    let mut s = setup(&[(TREE, follow())]);
    let prey = s.thing(at(10.0, 0.0));
    let id = s.seeker(prey);
    assert_eq!(s.walking_to(id), Some(Vec3::new(10.0, 0.0, 0.0)));
    s.world.insert(prey, at(10.0, 0.2)).unwrap();
    s.step(1);
    assert_eq!(
        s.walking_to(id),
        Some(Vec3::new(10.0, 0.0, 0.0)),
        "a small step inside the arrival distance needs no new path"
    );
    s.world.insert(prey, at(10.0, 6.0)).unwrap();
    s.step(1);
    assert_eq!(s.walking_to(id), Some(Vec3::new(10.0, 0.0, 6.0)));
    s.world.insert(id, at(9.8, 6.0)).unwrap();
    s.step(1);
    assert!(s.is(id, "ok"), "it caught up");
    assert_eq!(s.walking_to(id), None, "and leaves no goal behind");
}

/// The author's default for a lost target: go to where it was last seen, then stop.
#[test]
fn a_follower_goes_to_where_it_last_sensed_the_target_then_gives_up() {
    let mut s = setup(&[(TREE, follow())]);
    let prey = s.thing(at(0.0, 5.0));
    s.world
        .insert(
            prey,
            Faction {
                name: "prey".into(),
            },
        )
        .unwrap();
    let id = s.actor(TREE);
    let senses = Perceiver {
        memory_seconds: 1.0,
        ..Perceiver::default()
    };
    s.world.insert(id, senses).unwrap();
    s.world
        .insert(
            id,
            Interests {
                by_name: BTreeMap::from([("goal".into(), Interest::default())]),
            },
        )
        .unwrap();
    s.step(3);
    assert_eq!(s.walking_to(id), Some(Vec3::new(0.0, 0.0, 5.0)));
    // It vanishes far behind the actor, who can't know that.
    s.world.insert(prey, at(0.0, -50.0)).unwrap();
    s.step(10);
    assert_eq!(
        s.walking_to(id),
        Some(Vec3::new(0.0, 0.0, 5.0)),
        "still the last seen place"
    );
    s.world.insert(id, at(0.0, 5.0)).unwrap();
    s.step(10);
    assert!(!s.is(id, "ok"), "an empty place isn't the target");
    s.step(60);
    assert!(s.is(id, "bad"), "its memory faded");
    assert_eq!(s.walking_to(id), None);
}

#[test]
fn an_act_waits_for_the_games_answer() {
    for (success, key) in [(true, "ok"), (false, "bad")] {
        let mut s = setup(&[(TREE, told(task(act(10.0))))]);
        let id = s.actor(TREE);
        let started = s.raised::<AiActStarted>(id, 30);
        assert_eq!(started.len(), 1, "asked once: {started:?}");
        assert_eq!((started[0].action.as_str(), started[0].act), ("wave", 1));
        s.world.signal(id, AiActDone { act: 99, success });
        s.step(2);
        assert!(!s.is(id, key), "an answer to another act changes nothing");
        s.world.signal(id, AiActDone { act: 1, success });
        s.step(1);
        assert!(s.is(id, key));
        assert!(s.world.get::<Acting>(id).unwrap().waiting.is_empty());
    }
}

#[test]
fn an_unanswered_act_fails_at_its_limit() {
    let mut s = setup(&[(TREE, told(task(act(0.5))))]);
    let id = s.actor(TREE);
    s.step(2);
    s.step(29);
    assert!(!s.is(id, "bad"), "29 ticks after it started");
    let aborted = s.raised::<AiActAborted>(id, 5);
    assert!(s.is(id, "bad"));
    assert_eq!(
        aborted,
        [AiActAborted {
            act: 1,
            action: "wave".into()
        }]
    );
}

#[test]
fn dropping_an_act_tells_the_game_once() {
    let limited = Spec::new(NodeKind::TimeLimit { seconds: 0.2 }).children(vec![task(act(0.0))]);
    let mut s = setup(&[(TREE, told(limited))]);
    let id = s.actor(TREE);
    let aborted = s.raised::<AiActAborted>(id, 60);
    assert_eq!(aborted.len(), 1, "{aborted:?}");
    s.world.signal(
        id,
        AiActDone {
            act: 1,
            success: true,
        },
    );
    s.step(2);
    assert!(!s.is(id, "ok"), "a late answer is ignored");
}

#[test]
fn turning_takes_as_long_as_its_speed_says() {
    let face = |turn_speed| {
        told(task(TaskKind::FaceTarget {
            key: "goal".into(),
            turn_speed,
        }))
    };
    // A quarter turn at 90° a second is 60 ticks.
    let mut s = setup(&[(TREE, face(90.0))]);
    let goal = s.thing(at(5.0, 0.0));
    let id = s.actor(TREE);
    s.step(1);
    s.tell(id, "goal", BbValue::Entity(goal));
    let facing = |s: &Setup| s.world.get::<Transform>(id).unwrap().rotation * Vec3::Z;
    s.step(30);
    let half = facing(&s);
    assert!(
        (half.x - half.z).abs() < 1e-3,
        "45° after half the time: {half}"
    );
    s.step(28);
    assert!(!s.is(id, "ok"));
    s.step(2);
    assert!(s.is(id, "ok"));
    assert!((facing(&s).x - 1.0).abs() < 1e-4);
}

#[test]
fn a_turn_takes_the_short_way_round() {
    let tree = told(task(TaskKind::FaceTarget {
        key: "goal".into(),
        turn_speed: 90.0,
    }));
    let mut s = setup(&[(TREE, tree)]);
    // From 170° to -170°: 20° through the back, not 340° through the front.
    let turned = |deg: f32| Quat::from_rotation_y(deg.to_radians());
    let toward = turned(-170.0) * Vec3::Z * 5.0;
    let goal = s.thing(at(toward.x, toward.z));
    let id = s.actor(TREE);
    s.world
        .insert(
            id,
            Transform {
                rotation: turned(170.0),
                ..Transform::default()
            },
        )
        .unwrap();
    let mut bb = Blackboard::for_tree(s.world.resource::<Trees>().unwrap().get(TREE).unwrap());
    bb.set("goal", BbValue::Entity(goal)).unwrap();
    s.world.insert(id, bb).unwrap();
    s.step(16);
    assert!(s.is(id, "ok"), "20° at 90° a second is 14 ticks");
}

#[test]
fn an_actor_switched_off_stops_and_keeps_nothing_running() {
    let both = Spec::new(NodeKind::Parallel {
        policy: concordia_ai::ParallelPolicy::All,
    })
    .children(vec![
        task(TaskKind::MoveTo {
            key: "goal".into(),
            follow: true,
            pace: Pace::Walk,
        }),
        task(act(0.0)),
    ]);
    let keys = BTreeMap::from([("goal".into(), BbType::Entity)]);
    let mut s = setup(&[(TREE, BehaviorTree::build(keys, both).unwrap())]);
    let goal = s.thing(at(9.0, 0.0));
    let id = s.seeker(goal);
    assert!(s.walking_to(id).is_some());
    s.switch(id, false);
    let aborted = s.raised::<AiActAborted>(id, 5);
    assert_eq!(aborted.len(), 1);
    assert_eq!(s.walking_to(id), None);
    assert!(s.world.get::<BtState>(id).unwrap().running().is_empty());
    assert_eq!(
        s.key(id, "goal"),
        Some(BbValue::Entity(goal)),
        "it keeps what it knew"
    );
    s.switch(id, true);
    let started = s.raised::<AiActStarted>(id, 3);
    assert_eq!(started.len(), 1, "on again, it decides afresh");
    assert_eq!(started[0].act, aborted[0].act + 1);
    assert!(s.walking_to(id).is_some());
}

#[test]
fn an_actor_switched_off_senses_nothing_new() {
    let mut s = setup(&[(TREE, told(wait()))]);
    let id = s.actor(TREE);
    s.world.insert(id, Perceiver::default()).unwrap();
    s.switch(id, false);
    s.step(2);
    let bang = s.thing(at(0.0, 2.0));
    s.world.signal(
        bang,
        AiNoise {
            position: [0.0, 0.0, 2.0],
            radius: 10.0,
            loudness: 1.0,
        },
    );
    s.step(2);
    assert!(s.world.get::<Memory>(id).unwrap().entries.is_empty());
}

#[test]
fn a_swapped_profile_runs_on_the_next_turn() {
    let keys = BTreeMap::from([
        ("goal".into(), BbType::Entity),
        ("ok".into(), BbType::Text),
        ("swapped".into(), BbType::Bool),
    ]);
    let other = BehaviorTree::build(
        keys,
        Spec::new(NodeKind::Sequence).children(vec![note("swapped"), wait()]),
    )
    .unwrap();
    let mut s = setup(&[(TREE, follow()), (OTHER, other)]);
    let goal = s.thing(at(9.0, 0.0));
    let id = s.seeker(goal);
    s.tell(id, "ok", BbValue::Bool(true));
    s.step(1);
    assert!(s.walking_to(id).is_some());
    s.world.insert(id, Brain { tree: OTHER.into() }).unwrap();
    s.step(1);
    assert_eq!(s.walking_to(id), None, "the old tree's walk stopped");
    assert!(s.is(id, "swapped"));
    assert_eq!(
        s.key(id, "goal"),
        Some(BbValue::Entity(goal)),
        "same name and type: kept"
    );
    assert_eq!(s.key(id, "ok"), None, "another type: dropped");
}

/// A protector's senses: who to guard, who to watch.
fn protector(s: &mut Setup) -> (EntityId, EntityId, EntityId) {
    let id = s.actor(TREE);
    let side =
        |s: &mut Setup, id, name: &str| s.world.insert(id, Faction { name: name.into() }).unwrap();
    side(s, id, "town");
    let senses = Perceiver {
        sight_fov: 360.0,
        ..Perceiver::default()
    };
    s.world.insert(id, senses).unwrap();
    let interest = |sides: &str, pick| Interest {
        notices: Notice::Sides(vec![sides.into()]),
        pick,
        enabled: true,
    };
    let by_name = BTreeMap::from([
        ("ward".into(), interest("town", Pick::Strongest)),
        ("threat".into(), interest("wolves", Pick::Nearest)),
    ]);
    s.world.insert(id, Interests { by_name }).unwrap();
    let ward = s.thing(at(0.0, 2.0));
    side(s, ward, "town");
    let far = s.thing(at(9.0, 0.0));
    side(s, far, "wolves");
    let near = s.thing(at(-4.0, 0.0));
    side(s, near, "wolves");
    (id, ward, near)
}

#[test]
fn an_actor_tracks_a_ward_and_a_threat_at_once() {
    let keys = ["ward", "threat", "target"].map(|k| (k.to_owned(), BbType::Entity));
    let mut keys = BTreeMap::from(keys);
    keys.insert("threat_position".into(), BbType::Vec3);
    let tree = BehaviorTree::build(keys, wait()).unwrap();
    let mut s = setup(&[(TREE, tree)]);
    let (id, ward, near) = protector(&mut s);
    s.step(3);
    assert_eq!(s.key(id, "ward"), Some(BbValue::Entity(ward)));
    assert_eq!(
        s.key(id, "threat"),
        Some(BbValue::Entity(near)),
        "the nearer wolf"
    );
    assert_eq!(
        s.key(id, "threat_position"),
        Some(BbValue::Vec3([-4.0, 0.0, 0.0]))
    );
    assert_ne!(
        s.key(id, "target"),
        Some(BbValue::Entity(ward)),
        "a friend is never the old `target`"
    );
    let mut interests = s.world.get::<Interests>(id).unwrap().clone();
    interests.by_name.get_mut("threat").unwrap().enabled = false;
    s.world.insert(id, interests).unwrap();
    s.step(1);
    assert_eq!(
        s.key(id, "threat"),
        None,
        "an interest switched off lets go"
    );
    assert_eq!(s.key(id, "ward"), Some(BbValue::Entity(ward)));
}

#[test]
fn a_tell_of_the_wrong_type_is_ignored() {
    let mut s = setup(&[(TREE, told(wait()))]);
    let id = s.actor(TREE);
    s.step(1);
    s.tell(id, "ok", BbValue::Int(3));
    s.tell(id, "no such key", BbValue::Bool(true));
    s.tell(id, "ok", BbValue::Bool(true));
    s.step(1);
    assert!(s.is(id, "ok"), "the valid one still counts");
}

#[test]
fn malformed_tasks_are_refused() {
    let refused = |kind: TaskKind| {
        let keys = BTreeMap::from([("goal".into(), BbType::Vec3)]);
        BehaviorTree::build(keys, task(kind)).unwrap_err().message
    };
    let aimed = |action: &str, target_key: &str, limit_seconds| TaskKind::Act {
        action: action.into(),
        target_key: target_key.into(),
        limit_seconds,
    };
    assert!(refused(aimed("", "", 1.0)).contains("action name"));
    assert!(refused(aimed("wave", "goal", 1.0)).contains("Entity"));
    assert!(refused(aimed("wave", "who", 1.0)).contains("isn't declared"));
    assert!(refused(aimed("wave", "", -1.0)).contains("seconds"));
    let turn = TaskKind::FaceTarget {
        key: "goal".into(),
        turn_speed: f32::NAN,
    };
    assert!(refused(turn).contains("turn_speed"));
}
