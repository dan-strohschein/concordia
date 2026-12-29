//! Taking turns (M23a 23a.3, ADR-0300): limits, queues, and every way a turn comes back.

use std::collections::BTreeMap;
use std::num::NonZeroUsize;

use concordia_ai::{
    Abort, Agent, AiConfig, BbType, BbValue, BehaviorTree, Blackboard, Brain, BtState, CmpOp,
    NodeKind, Spec, TaskKind, Trees, TurnOrder, TurnPool, TurnPools, Turns, add_ai_processors,
    insert_ai_resources,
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

fn wait(seconds: f32) -> Spec {
    Spec::new(NodeKind::Task(TaskKind::Wait { seconds }))
}

fn turn(cost: u32, child: Spec) -> Spec {
    Spec::new(NodeKind::TakeTurn {
        pool: "strike".into(),
        key: "target".into(),
        cost,
    })
    .children(vec![child])
}

/// `first`, or else circle for ever.
fn or_circle(first: Spec) -> Spec {
    Spec::new(NodeKind::Selector).children(vec![first, wait(1e6)])
}

fn tree(root: Spec) -> BehaviorTree {
    let keys = [("target", BbType::Entity), ("eager", BbType::Bool)];
    let keys = keys.map(|(k, t)| (k.to_owned(), t));
    BehaviorTree::build(BTreeMap::from(keys), root).unwrap()
}

/// `strike<cost>`: strikes for 0.1 s (6 ticks) at a time, circling in between.
fn setup(threads: usize) -> Setup {
    let strike = |cost| tree(or_circle(turn(cost, wait(0.1))));
    let long = tree(or_circle(turn(1, wait(1e6))));
    let cooled = Spec::new(NodeKind::Cooldown { seconds: 1.0 }).children(vec![turn(1, wait(0.1))]);
    let if_eager = Spec::new(NodeKind::Condition {
        key: "eager".into(),
        op: CmpOp::Eq,
        value: BbValue::Bool(true),
        abort: Abort::None,
    })
    .children(vec![turn(1, wait(1e6))]);
    let trees = [
        ("strike1", strike(1)),
        ("strike2", strike(2)),
        ("strike3", strike(3)),
        ("long", long),
        ("cooled", tree(or_circle(cooled))),
        ("eager", tree(or_circle(if_eager))),
        ("idle", tree(wait(1e6))),
    ];
    let mut world = World::new();
    world.insert_resource(SimRng::new(3));
    world.insert_resource(Trees::from_trees(trees.map(|(n, t)| (n.to_owned(), t))));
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
    fn thing(&mut self, x: f32) -> EntityId {
        let id = self.world.spawn(&mut self.ids).unwrap();
        let t = Transform {
            translation: Vec3::new(x, 0.0, 0.0),
            ..Transform::default()
        };
        self.world.insert(id, t).unwrap();
        id
    }

    fn target(&mut self, limit: u32, order: TurnOrder, hold_seconds: f32) -> EntityId {
        let id = self.thing(0.0);
        let pool = TurnPool {
            limit,
            order,
            hold_seconds,
        };
        let pools = BTreeMap::from([("strike".to_owned(), pool)]);
        self.world.insert(id, TurnPools { pools }).unwrap();
        id
    }

    fn actor(&mut self, tree: &str, x: f32, target: EntityId) -> EntityId {
        let id = self.thing(x);
        let trees = self.world.resource::<Trees>().unwrap().clone();
        let mut bb = Blackboard::for_tree(trees.get(tree).unwrap());
        bb.set("target", BbValue::Entity(target)).unwrap();
        self.world.insert(id, bb).unwrap();
        self.world.insert(id, BtState::default()).unwrap();
        self.world.insert(id, Brain { tree: tree.into() }).unwrap();
        id
    }

    fn step(&mut self, ticks: u32) {
        self.sim.step(&mut self.world, &self.jobs, ticks);
    }

    fn turns(&self, id: EntityId) -> Turns {
        self.world.get::<Turns>(id).cloned().unwrap_or_default()
    }

    fn holds(&self, id: EntityId) -> bool {
        !self.turns(id).held.is_empty()
    }

    fn holders(&self, ids: &[EntityId]) -> Vec<usize> {
        (0..ids.len()).filter(|i| self.holds(ids[*i])).collect()
    }

    fn say_eager(&mut self, id: EntityId, eager: bool) {
        let mut bb = self.world.get::<Blackboard>(id).unwrap().clone();
        bb.set("eager", BbValue::Bool(eager)).unwrap();
        self.world.insert(id, bb).unwrap();
    }
}

#[test]
fn no_more_than_the_limit_hold_turns_in_a_pool() {
    let mut s = setup(1);
    let target = s.target(3, TurnOrder::Fair, 10.0);
    let ids: Vec<_> = (0..12)
        .map(|i| s.actor(["strike1", "strike2"][i % 2], i as f32, target))
        .collect();
    let mut most = 0;
    for _ in 0..240 {
        s.step(1);
        let held: u32 = ids
            .iter()
            .flat_map(|id| s.turns(*id).held)
            .map(|t| t.cost)
            .sum();
        assert!(held <= 3, "{held} held at once");
        most = most.max(held);
    }
    assert_eq!(most, 3, "the whole limit gets used");
}

#[test]
fn with_fair_turns_every_waiter_gets_one_in_the_end() {
    // Nine cheap strikers and one costly one, who needs the whole limit.
    let mut s = setup(1);
    let target = s.target(2, TurnOrder::Fair, 10.0);
    let mut ids: Vec<_> = (0..9)
        .map(|i| s.actor("strike1", i as f32, target))
        .collect();
    ids.push(s.actor("strike2", 9.0, target));
    let mut got = [0; 10];
    let mut held_before = [false; 10];
    for _ in 0..300 {
        s.step(1);
        for (k, id) in ids.iter().enumerate() {
            let now = s.holds(*id);
            got[k] += u32::from(now && !held_before[k]);
            held_before[k] = now;
        }
    }
    let (least, most) = (got.iter().min().unwrap(), got.iter().max().unwrap());
    assert!(*least >= 2 && most - least <= 1, "shared evenly: {got:?}");
}

#[test]
fn nearest_turns_go_to_whoever_is_closest() {
    let mut s = setup(1);
    let target = s.target(1, TurnOrder::Nearest, 10.0);
    let ids = [8.0, 2.0, 5.0].map(|x| s.actor("long", x, target));
    s.step(3);
    assert_eq!(s.holders(&ids), [1]);
    s.world.despawn(ids[1]).unwrap();
    s.step(2);
    assert_eq!(s.holders(&ids), [2]);
}

#[test]
fn a_dead_despawned_or_switched_off_holder_gives_its_turn_back() {
    let mut s = setup(1);
    let target = s.target(1, TurnOrder::Fair, 0.0);
    let ids: Vec<_> = (0..4).map(|i| s.actor("long", i as f32, target)).collect();
    s.step(3);
    let first = s.holders(&ids);
    assert_eq!(first.len(), 1);
    // Despawned.
    s.world.despawn(ids[first[0]]).unwrap();
    s.step(2);
    let second = s.holders(&ids);
    assert!(second.len() == 1 && second != first, "{second:?}");
    // Switched off (how a game stops an actor that died).
    s.world
        .insert(
            ids[second[0]],
            Agent {
                enabled: false,
                ..Agent::default()
            },
        )
        .unwrap();
    s.step(2);
    let third = s.holders(&ids);
    assert!(third.len() == 1 && third != second, "{third:?}");
    assert_eq!(
        s.turns(ids[second[0]]).waiting,
        [],
        "and it leaves the queue"
    );
    // Given another tree.
    s.world
        .insert(
            ids[third[0]],
            Brain {
                tree: "idle".into(),
            },
        )
        .unwrap();
    s.step(2);
    let fourth = s.holders(&ids);
    assert!(fourth.len() == 1 && fourth != third, "{fourth:?}");
}

#[test]
fn a_turn_held_too_long_is_taken_back_and_its_branch_stops() {
    let mut s = setup(1);
    let target = s.target(1, TurnOrder::Fair, 0.5);
    let ids = [1.0, 2.0].map(|x| s.actor("long", x, target));
    s.step(2);
    let first = s.holders(&ids);
    let strike = 2; // Selector, TakeTurn, Wait.
    let striking = |s: &Setup, k: usize| {
        let state = s.world.get::<BtState>(ids[k]).unwrap();
        state.nodes[strike].running
    };
    assert!(first.len() == 1 && striking(&s, first[0]));
    s.step(29);
    assert_eq!(s.holders(&ids), first, "held for 0.5 s");
    s.step(1);
    let second = s.holders(&ids);
    assert!(second.len() == 1 && second != first, "{second:?}");
    assert!(striking(&s, second[0]) && !striking(&s, first[0]));
}

#[test]
fn pools_on_two_entities_are_separate() {
    let mut s = setup(1);
    let one = s.target(1, TurnOrder::Fair, 10.0);
    let other = s.target(2, TurnOrder::Fair, 10.0);
    let at_one: Vec<_> = (0..3).map(|i| s.actor("long", i as f32, one)).collect();
    let at_other: Vec<_> = (0..3).map(|i| s.actor("long", i as f32, other)).collect();
    s.step(4);
    assert_eq!(
        (s.holders(&at_one).len(), s.holders(&at_other).len()),
        (1, 2)
    );
}

#[test]
fn a_waiting_actor_keeps_doing_its_other_branch_until_its_turn_comes() {
    let mut s = setup(1);
    let target = s.target(1, TurnOrder::Fair, 0.0);
    let holder = s.actor("long", 1.0, target);
    s.step(2);
    let waiter = s.actor("long", 2.0, target);
    s.step(2);
    let circle = 3;
    let started = |s: &Setup| {
        let node = s.world.get::<BtState>(waiter).unwrap().nodes[circle].clone();
        node.running.then_some(node.start)
    };
    let since = started(&s);
    assert!(since.is_some());
    s.step(60);
    assert_eq!(started(&s), since, "it never starts circling afresh");
    s.world.despawn(holder).unwrap();
    s.step(1);
    assert!(
        s.holds(waiter) && started(&s).is_none(),
        "it strikes at once"
    );
}

#[test]
fn waiting_for_a_turn_does_not_start_a_cooldown() {
    let mut s = setup(1);
    let target = s.target(1, TurnOrder::Fair, 0.0);
    let holder = s.actor("long", 1.0, target);
    s.step(2);
    let waiter = s.actor("cooled", 2.0, target);
    s.step(10);
    s.world.despawn(holder).unwrap();
    s.step(1);
    assert!(s.holds(waiter));
    s.step(8);
    let turns = s.turns(waiter);
    assert!(
        turns.held.is_empty() && turns.waiting.is_empty(),
        "now it cools down: {turns:?}"
    );
    s.step(60);
    assert!(s.holds(waiter), "and goes again");
}

#[test]
fn an_actor_that_no_longer_wants_a_turn_leaves_the_queue() {
    let mut s = setup(1);
    let target = s.target(1, TurnOrder::Fair, 0.0);
    let holder = s.actor("long", 1.0, target);
    s.step(2);
    let [first, second] = [2.0, 3.0].map(|x| s.actor("eager", x, target));
    s.say_eager(first, true);
    s.step(5);
    s.say_eager(second, true);
    s.step(5);
    assert_eq!(
        (s.turns(first).waiting.len(), s.turns(second).waiting.len()),
        (1, 1)
    );
    s.say_eager(first, false);
    s.step(1);
    assert!(s.turns(first).waiting.is_empty());
    s.world.despawn(holder).unwrap();
    s.step(2);
    assert!(!s.holds(first) && s.holds(second));
}

#[test]
fn an_undeclared_pool_has_no_limit_and_a_turn_dearer_than_the_limit_never_comes() {
    let mut s = setup(1);
    let nobody = s.thing(0.0);
    let ids: Vec<_> = (0..5).map(|i| s.actor("long", i as f32, nobody)).collect();
    s.step(3);
    assert_eq!(s.holders(&ids).len(), 5);
    let target = s.target(2, TurnOrder::Fair, 10.0);
    let dear = s.actor("strike3", 1.0, target);
    s.step(1);
    let cheap = s.actor("long", 2.0, target);
    s.step(5);
    assert!(
        !s.holds(dear) && s.holds(cheap),
        "and it doesn't block the queue"
    );
}

#[test]
fn a_turn_with_something_that_is_gone_ends() {
    let mut s = setup(1);
    let target = s.target(1, TurnOrder::Fair, 0.0);
    let ids = [1.0, 2.0].map(|x| s.actor("long", x, target));
    s.step(3);
    assert_eq!(s.holders(&ids).len(), 1);
    s.world.despawn(target).unwrap();
    s.step(3);
    assert_eq!(s.holders(&ids), [] as [usize; 0]);
}

fn crowd(threads: usize) -> WorldHash {
    let mut s = setup(threads);
    let targets = [
        s.target(3, TurnOrder::Fair, 1.0),
        s.target(4, TurnOrder::Nearest, 1.0),
    ];
    let trees = ["strike1", "strike2", "long", "cooled"];
    for i in 0..80 {
        s.actor(trees[i % 4], (i * 7 % 80) as f32, targets[i / 4 % 2]);
    }
    s.step(150);
    s.world.state_hash().unwrap()
}

#[test]
fn turns_are_the_same_at_1_and_8_threads() {
    assert_eq!(crowd(1), crowd(8));
}

#[test]
fn a_malformed_turn_is_refused() {
    let refused = |pool: &str, key: &str, cost| {
        let kind = NodeKind::TakeTurn {
            pool: pool.into(),
            key: key.into(),
            cost,
        };
        let keys = BTreeMap::from([
            ("target".to_owned(), BbType::Entity),
            ("eager".to_owned(), BbType::Bool),
        ]);
        BehaviorTree::build(keys, Spec::new(kind).children(vec![wait(1.0)])).is_err()
    };
    assert!(refused("", "target", 1) && refused("a", "target", 0));
    assert!(refused("a", "eager", 1) && refused("a", "nobody", 1));
    assert!(!refused("a", "target", 1));
}
