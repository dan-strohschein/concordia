//! Acting together (M23a 23a.3, ADR-0300): groups, places around something, and calls.

use std::collections::BTreeMap;
use std::num::NonZeroUsize;

use concordia_ai::{
    Agent, AiCalled, AiConfig, BbType, BbValue, BehaviorTree, Blackboard, Brain, BtState, Calls,
    Faction, Filter, Generator, Group, Heard, Measure, Member, Memory, NodeKind, Perceiver,
    PositionQuery, Queries, Remembered, Role, Sense, Spec, Standing, Subject, TaskKind, Trees,
    WhenLost, add_ai_processors, insert_ai_resources,
};
use concordia_core::id::{DeterministicIdGen, EntityId};
use concordia_core::jobs::JobSystem;
use concordia_core::math::Vec3;
use concordia_core::rng::SimRng;
use concordia_core::time::TickRate;
use concordia_scene::builtin::Transform;
use concordia_terra::{Schedule, SimLoop, World, WorldHash};

struct Setup {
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

/// Does `first`, then nothing more.
fn once(first: TaskKind) -> Spec {
    Spec::new(NodeKind::Sequence).children(vec![task(first), wait()])
}

fn tree(root: Spec) -> BehaviorTree {
    let keys = [
        ("target", BbType::Entity),
        ("target_position", BbType::Vec3),
        ("spot", BbType::Vec3),
        ("call", BbType::Text),
        ("call_from", BbType::Entity),
        ("group.enemy", BbType::Entity),
        ("group.role", BbType::Text),
        ("group.size", BbType::Int),
    ];
    let keys = keys.map(|(k, t)| (k.to_owned(), t));
    BehaviorTree::build(BTreeMap::from(keys), root).unwrap()
}

fn setup(threads: usize) -> Setup {
    let surround = Spec::new(NodeKind::TakePlace {
        around: "target".into(),
        radius: 4.0,
        key: "spot".into(),
    })
    .children(vec![wait()]);
    let share = TaskKind::Share {
        key: "target".into(),
        group_key: "enemy".into(),
    };
    let shout = TaskKind::Call {
        topic: "help".into(),
        about_key: "target".into(),
    };
    let find = TaskKind::FindPosition {
        query: "apart.query.ron".into(),
        key: "spot".into(),
    };
    let trees = [
        ("idle", wait()),
        ("surround", surround),
        ("share", once(share)),
        ("shout", once(shout)),
        ("apart", once(find)),
    ];
    let trees = trees.map(|(n, root)| (n.to_owned(), tree(root)));
    let apart = PositionQuery {
        generator: Generator::Ring {
            around: Subject::Me,
            radii: vec![2.0],
            count: 4,
        },
        filters: vec![Filter::Within {
            measure: Measure::NearestMate,
            min: Some(3.0),
            max: None,
        }],
        scores: Vec::new(),
        on_navmesh: true,
    };
    let mut world = World::new();
    world.insert_resource(SimRng::new(3));
    world.insert_resource(Trees::from_trees(trees));
    world.insert_resource(Queries::new([("apart.query.ron".to_owned(), Ok(apart))]));
    insert_ai_resources(&mut world);
    let mut schedule = Schedule::new();
    add_ai_processors(&mut schedule, AiConfig::default());
    let sim = SimLoop::new(TickRate::HZ_60, schedule, &mut world).unwrap();
    Setup {
        world,
        sim,
        ids: DeterministicIdGen::new(9),
        jobs: JobSystem::new(NonZeroUsize::new(threads).unwrap()).unwrap(),
    }
}

impl Setup {
    fn thing(&mut self, x: f32, z: f32) -> EntityId {
        let id = self.world.spawn(&mut self.ids).unwrap();
        self.move_to(id, x, z);
        id
    }

    fn move_to(&mut self, id: EntityId, x: f32, z: f32) {
        let t = Transform {
            translation: Vec3::new(x, 0.0, z),
            ..Transform::default()
        };
        self.world.insert(id, t).unwrap();
    }

    fn actor(&mut self, tree: &str, x: f32, z: f32, target: Option<EntityId>) -> EntityId {
        let id = self.thing(x, z);
        let trees = self.world.resource::<Trees>().unwrap().clone();
        let mut bb = Blackboard::for_tree(trees.get(tree).unwrap());
        let target = target.map_or(BbValue::None, BbValue::Entity);
        bb.set("target", target).unwrap();
        self.world.insert(id, bb).unwrap();
        self.world.insert(id, BtState::default()).unwrap();
        self.world.insert(id, Brain { tree: tree.into() }).unwrap();
        id
    }

    fn group(&mut self, roles: &[(&str, u32, WhenLost)]) -> EntityId {
        let id = self.world.spawn(&mut self.ids).unwrap();
        let roles = roles.iter().map(|(name, count, when_lost)| {
            let role = Role {
                count: *count,
                when_lost: *when_lost,
            };
            ((*name).to_owned(), role)
        });
        let group = Group {
            keys: BTreeMap::from([("enemy".to_owned(), BbType::Entity)]),
            roles: roles.collect(),
        };
        self.world.insert(id, group).unwrap();
        id
    }

    fn join(&mut self, id: EntityId, group: EntityId, role: Option<&str>) {
        let member = Member {
            group: Some(group),
            role: role.map(str::to_owned),
        };
        self.world.insert(id, member).unwrap();
    }

    fn answers(&mut self, id: EntityId, topic: &str, change: impl FnOnce(&mut Calls)) {
        let mut calls = Calls {
            answers: BTreeMap::from([(topic.to_owned(), true)]),
            ..Calls::default()
        };
        change(&mut calls);
        self.world.insert(id, calls).unwrap();
    }

    fn step(&mut self, ticks: u32) {
        self.sim.step(&mut self.world, &self.jobs, ticks);
    }

    fn key(&self, id: EntityId, key: &str) -> Option<BbValue> {
        self.world.get::<Blackboard>(id)?.get(key).cloned()
    }

    fn role(&self, id: EntityId) -> Option<String> {
        self.world.get::<Member>(id)?.role.clone()
    }

    fn spot(&self, id: EntityId) -> Vec3 {
        match self.key(id, "spot") {
            Some(BbValue::Vec3(v)) => Vec3::from_array(v),
            other => panic!("no spot: {other:?}"),
        }
    }

    fn heard(&self, ids: &[EntityId]) -> Vec<usize> {
        let help = Some(BbValue::Text("help".into()));
        (0..ids.len())
            .filter(|i| self.key(ids[*i], "call") == help)
            .collect()
    }
}

#[test]
fn a_member_learns_only_what_another_shares() {
    let mut s = setup(1);
    let enemy = s.thing(9.0, 9.0);
    let [pack, rivals] = [s.group(&[]), s.group(&[])];
    let quiet = s.actor("idle", 0.0, 0.0, Some(enemy));
    let mate = s.actor("idle", 1.0, 0.0, None);
    let rival = s.actor("idle", 2.0, 0.0, None);
    s.join(quiet, pack, None);
    s.join(mate, pack, None);
    s.join(rival, rivals, None);
    s.step(10);
    assert_eq!(s.key(mate, "group.enemy"), None, "nobody told it");
    assert_eq!(s.key(mate, "group.size"), Some(BbValue::Int(2)));
    let talker = s.actor("share", 3.0, 0.0, Some(enemy));
    s.join(talker, pack, None);
    s.step(10);
    assert_eq!(s.key(mate, "group.enemy"), Some(BbValue::Entity(enemy)));
    assert_eq!(s.key(mate, "group.size"), Some(BbValue::Int(3)));
    assert_eq!(s.key(rival, "group.enemy"), None, "another group");
    s.world.despawn(pack).unwrap();
    s.step(2);
    assert_eq!(s.key(mate, "group.enemy"), None);
    assert_eq!(s.world.get::<Member>(mate).unwrap().group, None);
}

/// A leader at x = 0 and three others at 6, 2 and 4.
fn pack(when_lost: WhenLost) -> (Setup, EntityId, [EntityId; 4]) {
    let mut s = setup(1);
    let group = s.group(&[("leader", 1, when_lost)]);
    let ids = [0.0, 6.0, 2.0, 4.0].map(|x| s.actor("idle", x, 0.0, None));
    s.join(ids[0], group, Some("leader"));
    for id in &ids[1..] {
        s.join(*id, group, None);
    }
    s.step(3);
    (s, group, ids)
}

fn leaders(s: &Setup, ids: &[EntityId]) -> Vec<usize> {
    let leader = Some("leader".to_owned());
    (0..ids.len())
        .filter(|i| s.role(ids[*i]) == leader)
        .collect()
}

#[test]
fn a_lost_role_passes_to_the_nearest_member_or_stays_vacant() {
    let (mut s, _, ids) = pack(WhenLost::PassOn);
    assert_eq!(leaders(&s, &ids), [0]);
    s.world.despawn(ids[0]).unwrap();
    s.step(2);
    assert_eq!(leaders(&s, &ids), [2], "x = 2 is nearest to where it was");
    assert_eq!(
        s.key(ids[2], "group.role"),
        Some(BbValue::Text("leader".into()))
    );
    // Switched off counts as lost, and switching on again doesn't take the role back.
    s.world
        .insert(
            ids[2],
            Agent {
                enabled: false,
                ..Agent::default()
            },
        )
        .unwrap();
    s.step(2);
    assert_eq!(leaders(&s, &ids), [3]);
    s.world
        .insert(
            ids[2],
            Agent {
                enabled: true,
                ..Agent::default()
            },
        )
        .unwrap();
    s.step(2);
    assert_eq!(leaders(&s, &ids), [3]);

    let (mut s, group, ids) = pack(WhenLost::StayVacant);
    s.world.despawn(ids[0]).unwrap();
    s.step(30);
    assert_eq!(leaders(&s, &ids), [] as [usize; 0]);
    // The game may still choose one itself, and it is lost in the same way.
    s.join(ids[1], group, Some("leader"));
    s.step(2);
    assert_eq!(leaders(&s, &ids), [1]);
    s.world.despawn(ids[1]).unwrap();
    s.step(5);
    assert_eq!(leaders(&s, &ids), [] as [usize; 0]);
}

#[test]
fn a_group_hands_out_each_role_as_often_as_it_says() {
    let mut s = setup(1);
    let roles = [
        ("flanker", 2, WhenLost::PassOn),
        ("leader", 1, WhenLost::PassOn),
    ];
    let group = s.group(&roles);
    let ids: Vec<_> = (0..5)
        .map(|i| s.actor("idle", i as f32, 0.0, None))
        .collect();
    for id in &ids {
        s.join(*id, group, None);
    }
    s.step(3);
    let count = |role: &str| {
        ids.iter()
            .filter(|id| s.role(**id).as_deref() == Some(role))
            .count()
    };
    assert_eq!((count("flanker"), count("leader")), (2, 1));
}

#[test]
fn places_are_even_and_nobody_crosses_the_circle() {
    let mut s = setup(1);
    let target = s.thing(10.0, 10.0);
    // Five actors at angles 0, 10, 20, 90 and 200 degrees, at different distances.
    let angles = [0.0f32, 10.0, 20.0, 90.0, 200.0];
    let ids: Vec<_> = angles
        .iter()
        .enumerate()
        .map(|(i, a)| {
            let (sin, cos) = a.to_radians().sin_cos();
            let r = 6.0 + i as f32;
            s.actor("surround", 10.0 + sin * r, 10.0 + cos * r, Some(target))
        })
        .collect();
    s.step(3);
    let angle = |s: &Setup, id: EntityId, c: Vec3| {
        let d = s.spot(id) - c;
        assert!((d.length() - 4.0).abs() < 1e-3, "{d:?}");
        d.x.atan2(d.z).to_degrees().rem_euclid(360.0)
    };
    let center = Vec3::new(10.0, 0.0, 10.0);
    let spots: Vec<f32> = ids.iter().map(|id| angle(&s, *id, center)).collect();
    for k in 0..5 {
        let step = (spots[(k + 1) % 5] - spots[k]).rem_euclid(360.0);
        assert!(
            (step - 72.0).abs() < 0.1,
            "evenly spaced, in the order they stood: {spots:?}"
        );
    }
    // The places follow what they are around, and close up when someone leaves.
    s.move_to(target, 12.0, 10.0);
    s.world
        .insert(
            ids[1],
            Agent {
                enabled: false,
                ..Agent::default()
            },
        )
        .unwrap();
    s.step(3);
    let center = Vec3::new(12.0, 0.0, 10.0);
    let left = [0, 2, 3, 4].map(|k| angle(&s, ids[k], center));
    for k in 0..4 {
        let step = (left[(k + 1) % 4] - left[k]).rem_euclid(360.0);
        assert!((step - 90.0).abs() < 0.1, "{left:?}");
    }
    assert!(s.world.get::<Standing>(ids[1]).unwrap().spots.is_empty());
    s.world.despawn(target).unwrap();
    s.step(3);
    let standing = |id: &EntityId| s.world.get::<Standing>(*id).unwrap().spots.len();
    assert_eq!(ids.iter().map(standing).sum::<usize>(), 0);
}

#[test]
fn someone_already_in_place_is_not_sent_elsewhere() {
    let mut s = setup(1);
    let target = s.thing(0.0, 0.0);
    let ids = [(4.0, 0.0), (-4.0, 0.0)].map(|(x, z)| s.actor("surround", x, z, Some(target)));
    s.step(5);
    for (id, x) in ids.iter().zip([4.0, -4.0]) {
        assert!(s.spot(*id).distance(Vec3::new(x, 0.0, 0.0)) < 1e-3);
    }
}

#[test]
fn a_query_can_keep_its_distance_from_the_group() {
    let mut s = setup(1);
    let group = s.group(&[]);
    // Points 2 m to +Z, +X, -Z and -X; the mate stands 2 m to +Z, a stranger to +X.
    let me = s.actor("apart", 0.0, 0.0, None);
    let mate = s.actor("idle", 0.0, 2.0, None);
    let _stranger = s.actor("idle", 2.0, 0.0, None);
    s.join(me, group, None);
    s.join(mate, group, None);
    s.step(5);
    // +X is 2.83 m from the mate, so the first point left is -Z.
    assert!(
        s.spot(me).distance(Vec3::new(0.0, 0.0, -2.0)) < 1e-3,
        "{:?}",
        s.spot(me)
    );
    let alone = s.actor("apart", 50.0, 0.0, None);
    s.step(5);
    assert!(s.spot(alone).distance(Vec3::new(50.0, 0.0, 2.0)) < 1e-3);
}

/// Hearers at 5, 15 and 30 m who answer "help", and one at 5 m who answers "dinner".
fn hearers(s: &mut Setup) -> [EntityId; 4] {
    let ids = [5.0, 15.0, 30.0, 5.0].map(|x| s.actor("idle", x, 0.0, None));
    for (id, topic) in ids.iter().zip(["help", "help", "help", "dinner"]) {
        s.answers(*id, topic, |_| {});
    }
    ids
}

#[test]
fn a_call_reaches_only_those_in_range_who_answer_its_topic() {
    let mut s = setup(1);
    let enemy = s.thing(-5.0, 0.0);
    let ids = hearers(&mut s);
    let caller = s.actor("shout", 0.0, 0.0, Some(enemy));
    s.step(5);
    assert_eq!(
        s.heard(&ids),
        [] as [usize; 0],
        "answers take at least 0.2 s"
    );
    s.step(65);
    assert_eq!(s.heard(&ids), [0, 1], "20 m by default");
    assert_eq!(s.key(ids[0], "call_from"), Some(BbValue::Entity(caller)));
}

#[test]
fn a_call_does_not_chain_by_default() {
    let mut s = setup(1);
    let enemy = s.thing(-5.0, 0.0);
    let ids = hearers(&mut s);
    s.actor("shout", 0.0, 0.0, Some(enemy));
    s.step(300);
    assert_eq!(s.heard(&ids), [0, 1]);

    // Told to pass it on, the one at 15 m reaches the one at 30, and it stops there.
    let mut s = setup(1);
    let enemy = s.thing(-5.0, 0.0);
    let ids = hearers(&mut s);
    for id in &ids[..3] {
        s.answers(*id, "help", |c| c.pass_on = true);
    }
    s.actor("shout", 0.0, 0.0, Some(enemy));
    s.step(300);
    assert_eq!(s.heard(&ids), [0, 1, 2]);
    let waiting = |id: &EntityId| s.world.get::<Heard>(*id).map_or(0, |h| h.waiting.len());
    assert_eq!(
        ids.iter().map(waiting).sum::<usize>(),
        0,
        "nobody answers it twice"
    );
}

#[test]
fn answers_are_varied_and_a_switched_off_actor_gives_none() {
    let mut s = setup(1);
    let ids: Vec<_> = (0..12)
        .map(|i| s.actor("idle", i as f32, 0.0, None))
        .collect();
    for id in &ids {
        s.answers(*id, "help", |c| c.delay = (0.1, 1.0));
    }
    s.world
        .insert(
            ids[3],
            Agent {
                enabled: false,
                ..Agent::default()
            },
        )
        .unwrap();
    let bell = s.thing(0.0, 0.0);
    // The game itself may call: this bell has no brain.
    let ring = AiCalled {
        topic: "help".into(),
        ..AiCalled::default()
    };
    s.world.signal(bell, ring);
    let mut answered = BTreeMap::new();
    for tick in 0..80 {
        s.step(1);
        for k in s.heard(&ids) {
            answered.entry(k).or_insert(tick);
        }
    }
    assert!(
        answered.len() == 11 && !answered.contains_key(&3),
        "{answered:?}"
    );
    let ticks: std::collections::BTreeSet<_> = answered.values().collect();
    assert!(ticks.len() >= 6, "spread out: {answered:?}");
    assert!(
        **ticks.first().unwrap() >= 5 && **ticks.last().unwrap() <= 63,
        "{ticks:?}"
    );
}

#[test]
fn answering_tells_where_the_caller_last_saw_them() {
    let mut s = setup(1);
    let enemy = s.thing(-5.0, 0.0);
    s.world
        .insert(
            enemy,
            Faction {
                name: "town".into(),
            },
        )
        .unwrap();
    let ids = [5.0, 6.0].map(|x| s.actor("idle", x, 0.0, None));
    for (id, side) in ids.iter().zip(["pack", "town"]) {
        let blind = Perceiver {
            sight_range: 0.0,
            hearing_range: 0.0,
            ..Perceiver::default()
        };
        s.world.insert(*id, blind).unwrap();
        s.world.insert(*id, Memory::default()).unwrap();
        s.world.insert(*id, Faction { name: side.into() }).unwrap();
        s.answers(*id, "help", |_| {});
    }
    s.actor("shout", 0.0, 0.0, Some(enemy));
    s.step(2);
    s.move_to(enemy, -40.0, 0.0);
    s.step(70);
    let told = &s.world.get::<Memory>(ids[0]).unwrap().entries[0];
    assert_eq!((told.entity, told.sense), (enemy, Sense::Told));
    assert_eq!(told.position, [-5.0, 0.0, 0.0], "not where it is now");
    assert_eq!(s.key(ids[0], "target"), Some(BbValue::Entity(enemy)));
    assert_eq!(
        s.key(ids[0], "target_position"),
        Some(BbValue::Vec3([-5.0, 0.0, 0.0]))
    );
    assert_eq!(s.key(ids[1], "target"), None, "its own side is no target");
    s.step(360);
    assert_eq!(s.key(ids[0], "target"), None, "it fades like any memory");
}

#[test]
fn what_a_hearer_saw_itself_since_is_not_replaced_by_a_call() {
    let mut s = setup(1);
    let enemy = s.thing(-5.0, 0.0);
    let ids = hearers(&mut s);
    let itself = |last_tick| Remembered {
        entity: enemy,
        position: [9.0, 0.0, 9.0],
        sense: Sense::Sight,
        strength: 1.0,
        last_tick,
    };
    // The first saw it after the call was raised, the second before.
    s.step(10);
    for (id, tick) in [(ids[0], 1000), (ids[1], 0)] {
        let entries = vec![itself(tick)];
        s.world.insert(id, Memory { entries }).unwrap();
    }
    s.actor("shout", 0.0, 0.0, Some(enemy));
    s.step(60);
    let knows = |id| s.world.get::<Memory>(id).unwrap().entries[0].position;
    assert_eq!(knows(ids[0]), [9.0, 0.0, 9.0], "its own eyes");
    assert_eq!(knows(ids[1]), [-5.0, 0.0, 0.0], "newer news");
}

#[test]
fn an_answer_can_join_the_callers_group() {
    let mut s = setup(1);
    let enemy = s.thing(-5.0, 0.0);
    let [pack, others] = [s.group(&[]), s.group(&[])];
    let ids = hearers(&mut s);
    s.answers(ids[0], "help", |c| c.join = true);
    s.answers(ids[1], "help", |c| c.join = true);
    s.join(ids[1], others, None);
    let caller = s.actor("shout", 0.0, 0.0, Some(enemy));
    s.join(caller, pack, None);
    s.step(80);
    let group = |id| s.world.get::<Member>(id).and_then(|m| m.group);
    assert_eq!(group(ids[0]), Some(pack));
    assert_eq!(group(ids[1]), Some(others), "it has a group already");
}

fn crowd(threads: usize) -> WorldHash {
    let mut s = setup(threads);
    let targets = [s.thing(0.0, 0.0), s.thing(30.0, 0.0)];
    let roles = [
        ("leader", 1, WhenLost::PassOn),
        ("flanker", 3, WhenLost::StayVacant),
    ];
    let groups = [s.group(&roles), s.group(&roles)];
    let trees = ["surround", "share", "shout", "idle"];
    for i in 0..80usize {
        let (x, z) = ((i * 7 % 40) as f32, (i * 3 % 17) as f32);
        let id = s.actor(trees[i % 4], x, z, Some(targets[i / 4 % 2]));
        s.join(id, groups[i % 2], None);
        s.answers(id, "help", |c| c.pass_on = i % 3 == 0);
    }
    s.step(120);
    s.world.state_hash().unwrap()
}

#[test]
fn acting_together_is_the_same_at_1_and_8_threads() {
    assert_eq!(crowd(1), crowd(8));
}

#[test]
fn malformed_teamwork_is_refused() {
    let refused = |spec: Spec| {
        let keys = BTreeMap::from([
            ("who".to_owned(), BbType::Entity),
            ("spot".to_owned(), BbType::Vec3),
        ]);
        BehaviorTree::build(keys, spec).is_err()
    };
    let place = |around: &str, radius, key: &str| {
        let (around, key) = (around.into(), key.into());
        Spec::new(NodeKind::TakePlace {
            around,
            radius,
            key,
        })
        .children(vec![wait()])
    };
    assert!(!refused(place("who", 2.0, "spot")));
    assert!(refused(place("spot", 2.0, "spot")) && refused(place("who", 2.0, "who")));
    assert!(refused(place("who", 0.0, "spot")) && refused(place("who", f32::NAN, "spot")));
    let call = |topic: &str, about: &str| {
        let (topic, about_key) = (topic.into(), about.into());
        task(TaskKind::Call { topic, about_key })
    };
    assert!(!refused(call("help", "")) && !refused(call("help", "who")));
    assert!(refused(call("", "who")) && refused(call("help", "spot")));
    let share = |key: &str, group_key: &str| {
        let (key, group_key) = (key.into(), group_key.into());
        task(TaskKind::Share { key, group_key })
    };
    assert!(!refused(share("who", "enemy")));
    assert!(refused(share("nobody", "enemy")) && refused(share("who", "")));
}
