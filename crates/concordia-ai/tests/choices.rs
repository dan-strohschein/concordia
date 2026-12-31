//! Choosing actions, losing sight, giving up and home (M23a 23a.6, ADR-0303), in a world without
//! a navmesh (`walkers`: 60 ticks a second, 3 m/s).

mod walkers;

use std::collections::BTreeMap;

use concordia_ai::{
    Action, ActionTurn, Actions, Agent, AiActAborted, AiActDone, AiActStarted, AiDamaged, Chase,
    Following, Home, Limit, LostSight, Memory, Moves, NodeKind, Pace, Remembered, Rest, Sense,
    Spec, TaskKind, TurnPool, TurnPools, Using,
};
use concordia_core::id::EntityId;
use concordia_terra::WorldHash;
use walkers::{Rig, build, rig, task, told};

fn key() -> String {
    "goal".into()
}

fn use_action(approach: f32) -> TaskKind {
    TaskKind::UseAction {
        target_key: key(),
        approach,
        limit_seconds: 10.0,
    }
}

fn follow() -> TaskKind {
    TaskKind::MoveTo {
        key: key(),
        follow: true,
        pace: Pace::Walk,
    }
}

/// `kinds` in order of preference, or a moment's wait, over and over.
fn prefer(kinds: Vec<TaskKind>) -> Spec {
    let pause = TaskKind::Wait { seconds: 0.05 };
    let children = kinds.into_iter().chain([pause]).map(task).collect();
    let choice = Spec::new(NodeKind::Selector).children(children);
    Spec::new(NodeKind::Loop { count: 0 }).children(vec![choice])
}

fn action(min_range: f32, max_range: f32, weight: f32) -> Action {
    Action {
        min_range,
        max_range,
        weight,
        ..Action::default()
    }
}

fn list<const N: usize>(actions: [(&str, Action); N]) -> Actions {
    Actions {
        by_name: actions.map(|(n, a)| (n.to_owned(), a)).into(),
    }
}

/// An act that began: when, whose, and what.
type Began = (u32, EntityId, String);

/// Plays the game's part for `ticks`: each act succeeds after `length` ticks. The acts that began.
fn play(r: &mut Rig, ticks: u32, length: u32) -> Vec<Began> {
    let mut began = Vec::new();
    let mut under_way: Vec<(u32, EntityId, u64)> = Vec::new();
    for tick in 0..ticks {
        r.step(1);
        for (id, s) in r.world.pending_signals::<AiActStarted>() {
            began.push((tick, id, s.action.clone()));
            under_way.push((tick + length, id, s.act));
        }
        for (_, id, act) in under_way.extract_if(.., |(end, ..)| *end <= tick) {
            r.world.signal(id, AiActDone { act, success: true });
        }
    }
    began
}

/// `me` senses `whom` where it is, for the last time.
fn sensed(r: &mut Rig, me: EntityId, whom: EntityId) {
    let last_tick = r.ticks;
    let entry = Remembered {
        entity: whom,
        position: r.at(whom).to_array(),
        sense: Sense::Sight,
        strength: 1.0,
        last_tick,
    };
    let entries = vec![entry];
    r.put(me, Memory { entries });
}

// ---- Choosing

#[test]
fn actions_are_drawn_by_weight() {
    let mut r = rig(build(prefer(vec![use_action(0.0)])), 1);
    let foe = r.thing(0.0, 1.0);
    let me = r.actor(0.0, 0.0, Some(foe));
    r.put(
        me,
        list([
            ("bite", action(0.0, 2.0, 3.0)),
            ("shove", action(0.0, 2.0, 1.0)),
            ("never", action(0.0, 2.0, 0.0)),
        ]),
    );
    let began = play(&mut r, 6000, 1);
    let count = |name: &str| began.iter().filter(|(_, _, a)| a == name).count() as f32;
    let share = count("bite") / began.len() as f32;
    assert!(began.len() > 1000, "{}", began.len());
    assert!((0.71..0.79).contains(&share), "3 in 4: {share}");
    assert_eq!(count("never"), 0.0);
}

#[test]
fn only_actions_in_range_and_switched_on_are_chosen() {
    let actions = || {
        let off = Action {
            enabled: false,
            ..action(0.0, 9.0, 50.0)
        };
        list([
            ("bite", action(0.0, 2.0, 50.0)),
            ("leap", action(3.0, 6.0, 1.0)),
            ("off", off),
        ])
    };
    for (distance, expected) in [(1.0, Some("bite")), (4.0, Some("leap")), (8.0, None)] {
        let mut r = rig(told(use_action(0.0)), 1);
        let foe = r.thing(0.0, distance);
        let me = r.actor(0.0, 0.0, Some(foe));
        r.put(me, actions());
        let began = play(&mut r, 20, 1);
        let first = began.first().map(|(_, _, a)| a.as_str());
        assert_eq!(first, expected, "{distance} m away");
        assert_eq!(r.ended(me), Some(expected.is_some()));
    }
}

#[test]
fn an_actor_walks_into_range_before_it_acts() {
    let mut r = rig(told(use_action(10.0)), 1);
    let foe = r.thing(0.0, 8.0);
    let me = r.actor(0.0, 0.0, Some(foe));
    r.put(me, list([("bite", action(0.0, 2.0, 1.0))]));
    let began = play(&mut r, 60, 5);
    assert_eq!(began, [], "3 m on, 5 m away");
    let began = play(&mut r, 90, 5);
    assert_eq!(began.len(), 1);
    // 6 m to go at 0.05 m a tick, and a few ticks to notice.
    assert!((58..=66).contains(&began[0].0), "{began:?}");
    assert!(
        (r.at(me).z - 6.0).abs() < 0.15,
        "it stopped: {:?}",
        r.at(me)
    );
    assert_eq!((r.ended(me), r.target(me)), (Some(true), None));
}

#[test]
fn a_cooldown_counts_from_the_end_of_the_action() {
    let mut r = rig(build(prefer(vec![use_action(0.0)])), 1);
    let foe = r.thing(0.0, 1.0);
    let me = r.actor(0.0, 0.0, Some(foe));
    let leap = Action {
        cooldown: 1.0,
        ..action(0.0, 2.0, 1.0)
    };
    r.put(me, list([("leap", leap)]));
    let began = play(&mut r, 400, 90);
    let gaps: Vec<u32> = began.windows(2).map(|w| w[1].0 - w[0].0).collect();
    assert!(gaps.len() >= 2, "{began:?}");
    for gap in gaps {
        assert!(
            (150..=156).contains(&gap),
            "1.5 s of leap, 1 s of rest: {gap}"
        );
    }
}

#[test]
fn an_interrupted_action_cools_down_too() {
    let mut r = rig(build(prefer(vec![use_action(0.0)])), 1);
    let foe = r.thing(0.0, 1.0);
    let me = r.actor(0.0, 0.0, Some(foe));
    let leap = Action {
        cooldown: 1.0,
        ..action(0.0, 2.0, 1.0)
    };
    r.put(me, list([("leap", leap)]));
    assert_eq!(play(&mut r, 5, 1000).len(), 1);
    let switch = |enabled| Agent {
        enabled,
        ..Agent::default()
    };
    r.put(me, switch(false));
    r.step(1);
    assert_eq!(r.world.pending_signals::<AiActAborted>().len(), 1);
    r.put(me, switch(true));
    assert_eq!(play(&mut r, 55, 1000), [], "still cooling");
    assert_eq!(play(&mut r, 15, 1000).len(), 1);
}

#[test]
fn an_action_waits_for_its_turn_while_the_actor_does_something_else() {
    let circle = TaskKind::Strafe {
        key: key(),
        radius: 1.5,
        clockwise: true,
        seconds: 0.0,
    };
    let mut r = rig(build(prefer(vec![use_action(0.0), circle])), 1);
    let foe = r.thing(0.0, 0.0);
    let pools = BTreeMap::from([("strike".to_owned(), TurnPool::default())]);
    r.put(foe, TurnPools { pools });
    let turn = ActionTurn {
        pool: "strike".into(),
        cost: 1,
    };
    let bite = Action {
        cooldown: 0.5,
        turn: Some(turn),
        ..action(0.0, 3.0, 1.0)
    };
    let both = [r.actor(0.0, 1.5, Some(foe)), r.actor(0.0, -1.5, Some(foe))];
    for me in both {
        r.put(me, list([("bite", bite.clone())]));
    }
    let length = 30;
    let began = play(&mut r, 400, length);
    for me in both {
        let times = began.iter().filter(|(_, id, _)| *id == me).count();
        assert!(times >= 4, "both get turns: {began:?}");
    }
    for pair in began.windows(2) {
        assert!(pair[1].0 - pair[0].0 >= length, "one at a time: {began:?}");
    }
    assert!(
        both.iter().any(|me| r.at(*me).x.abs() > 0.3),
        "they circled"
    );
}

/// `name`, which reaches 3 m and takes a turn from the pool `pool`.
fn in_turn(name: &str, pool: &str) -> Actions {
    let turn = ActionTurn {
        pool: pool.into(),
        cost: 1,
    };
    let act = Action {
        turn: Some(turn),
        ..action(0.0, 3.0, 1.0)
    };
    list([(name, act)])
}

#[test]
fn an_action_stops_when_its_turn_is_taken_back() {
    let mut r = rig(build(prefer(vec![use_action(0.0)])), 1);
    let foe = r.thing(0.0, 0.0);
    let short = TurnPool {
        hold_seconds: 0.5,
        ..TurnPool::default()
    };
    let pools = BTreeMap::from([("strike".to_owned(), short)]);
    r.put(foe, TurnPools { pools });
    let me = r.actor(0.0, 1.5, Some(foe));
    r.put(me, in_turn("bite", "strike"));
    // The game never says the bite is done.
    let (mut began, mut stopped) = (None, None);
    for tick in 0..60 {
        r.step(1);
        if !r.world.pending_signals::<AiActStarted>().is_empty() {
            began = began.or(Some(tick));
        }
        if !r.world.pending_signals::<AiActAborted>().is_empty() {
            stopped = stopped.or(Some(tick));
        }
    }
    let held = stopped.expect("it stops") - began.expect("it bites");
    assert!((25..=33).contains(&held), "half a second: {held} ticks");
}

#[test]
fn pools_of_one_target_are_counted_apart() {
    let mut r = rig(build(prefer(vec![use_action(0.0)])), 1);
    let foe = r.thing(0.0, 0.0);
    let pools = ["strike", "shoot"].map(|p| (p.to_owned(), TurnPool::default()));
    r.put(
        foe,
        TurnPools {
            pools: pools.into(),
        },
    );
    let [biter, archer] = [1.5, -1.5].map(|z| r.actor(0.0, z, Some(foe)));
    r.put(biter, in_turn("bite", "strike"));
    r.put(archer, in_turn("shot", "shoot"));
    let began = play(&mut r, 30, 60);
    for me in [biter, archer] {
        assert!(began.iter().any(|(_, id, _)| *id == me), "{began:?}");
    }
}

#[test]
fn naming_an_action_obeys_its_switch_and_cooldown_but_not_its_range() {
    let act = |action: &str| TaskKind::Act {
        action: action.into(),
        target_key: key(),
        limit_seconds: 10.0,
    };
    let begins = |kind: TaskKind, bite: Action| {
        let mut r = rig(build(prefer(vec![kind])), 1);
        let foe = r.thing(0.0, 50.0);
        let me = r.actor(0.0, 0.0, Some(foe));
        r.put(me, list([("bite", bite)]));
        play(&mut r, 60, 1).len()
    };
    let slow = Action {
        cooldown: 9.0,
        ..Action::default()
    };
    let off = Action {
        enabled: false,
        ..Action::default()
    };
    assert_eq!(begins(act("bite"), slow), 1);
    assert_eq!(begins(act("bite"), off.clone()), 0);
    assert!(
        begins(act("greet"), off) > 5,
        "not listed: the brain's choice"
    );
}

// ---- Losing sight

/// A follower that senses its goal, 6 m ahead, for the last time. The goal then slips away.
fn loses(lost_sight: LostSight) -> (Rig, EntityId, EntityId) {
    let mut r = rig(told(follow()), 1);
    let foe = r.thing(0.0, 6.0);
    let me = r.actor(0.0, 0.0, Some(foe));
    let rules = Following {
        lost_sight,
        ..Following::default()
    };
    r.put(me, rules);
    sensed(&mut r, me, foe);
    r.move_to(foe, 40.0, 40.0);
    (r, me, foe)
}

#[test]
fn a_follower_goes_to_where_it_last_sensed_them() {
    let (mut r, me, _) = loses(LostSight::GoToLastSeen);
    r.step(200);
    assert!((r.at(me).z - 6.0).abs() < 0.3, "{:?}", r.at(me));
    assert_eq!(r.ended(me), None, "it waits there until its memory fades");
}

#[test]
fn a_follower_may_stop_at_once() {
    let (mut r, me, _) = loses(LostSight::Stop);
    r.step(60);
    assert_eq!(r.ended(me), Some(false));
    // Half a second to notice, at 3 m/s.
    assert!((1.4..1.7).contains(&r.at(me).z), "{:?}", r.at(me));
    assert_eq!(r.target(me), None);
}

#[test]
fn a_follower_may_search_around_the_place() {
    let search = LostSight::Search {
        seconds: 4.0,
        radius: 3.0,
    };
    let (mut r, me, _) = loses(search);
    r.step(125);
    let mut farthest = 0.0f32;
    let ticks = r.until_ended(me, 300, |r| {
        let p = r.at(me);
        farthest = farthest.max((p.x * p.x + (p.z - 6.0).powi(2)).sqrt());
    });
    assert_eq!(r.ended(me), Some(false));
    assert!((225..=245).contains(&ticks), "4 s: {ticks}");
    assert!((1.0..3.3).contains(&farthest), "{farthest}");
    assert_eq!(r.target(me), None);
}

#[test]
fn a_vain_search_is_not_repeated_until_they_are_sensed_again() {
    let search = LostSight::Search {
        seconds: 1.0,
        radius: 2.0,
    };
    let (mut r, me, foe) = loses(search);
    // The same rules under a brain that keeps trying.
    let again = build(prefer(vec![follow()]));
    r.world.insert_resource(concordia_ai::Trees::from_trees([(
        walkers::TREE.to_owned(),
        again,
    )]));
    r.step(300);
    let stood = r.at(me);
    r.step(120);
    assert_eq!(r.at(me), stood, "it doesn't search again");
    sensed(&mut r, me, foe);
    r.step(20);
    assert!((r.at(me) - stood).length() > 0.5, "it chases again");
}

// ---- Giving up

fn gives_up(rules: Following) -> (Rig, EntityId, EntityId) {
    let mut r = rig(build(prefer(vec![follow()])), 1);
    let foe = r.thing(0.0, 100.0);
    let me = r.actor(0.0, 0.0, Some(foe));
    r.put(me, rules);
    r.put(me, Home::default());
    (r, me, foe)
}

#[test]
fn a_chase_ends_after_its_time_and_starts_again_after_a_rest() {
    let rules = Following {
        after_seconds: Limit::At(2.0),
        rest_seconds: 1.0,
        ..Following::default()
    };
    let (mut r, me, _) = gives_up(rules);
    r.step(130);
    let stood = r.at(me).z;
    assert!((5.8..6.2).contains(&stood), "2 s at 3 m/s: {stood}");
    r.step(40);
    assert_eq!(r.at(me).z, stood, "it rests");
    r.step(40);
    assert!(r.at(me).z > stood + 0.5, "and tries again");
}

#[test]
fn a_blow_from_them_ends_the_rest_at_once() {
    let rules = Following {
        after_seconds: Limit::At(1.0),
        rest_seconds: 60.0,
        ..Following::default()
    };
    let (mut r, me, foe) = gives_up(rules);
    let other = r.thing(5.0, 5.0);
    r.step(120);
    let stood = r.at(me).z;
    let blow = |source| AiDamaged {
        source,
        amount: 1.0,
    };
    r.world.signal(me, blow(other));
    r.step(20);
    assert_eq!(r.at(me).z, stood, "someone else's blow doesn't");
    r.world.signal(me, blow(foe));
    r.step(20);
    assert!(r.at(me).z > stood + 0.5);
}

#[test]
fn a_chase_ends_too_far_from_home_and_a_script_may_move_the_home() {
    let rules = Following {
        beyond_home: Limit::At(5.0),
        ..Following::default()
    };
    let (mut r, me, _) = gives_up(rules);
    r.step(600);
    let stood = r.at(me).z;
    assert!((5.0..5.2).contains(&stood), "{stood}");
    assert_eq!(r.target(me), None);
    let position = [0.0, 0.0, 8.0];
    r.put(me, Home { position });
    r.step(600);
    assert!((13.0..13.2).contains(&r.at(me).z), "{:?}", r.at(me));
}

#[test]
fn an_actor_that_gave_up_leaves_them_alone_unless_they_hurt_it() {
    let mut r = rig(build(prefer(vec![use_action(0.0)])), 1);
    let foe = r.thing(0.0, 1.0);
    let me = r.actor(0.0, 0.0, Some(foe));
    r.put(me, list([("bite", Action::default())]));
    let rests = vec![Rest {
        from: foe,
        until: 1000,
    }];
    let chase = Chase {
        rests,
        ..Chase::default()
    };
    r.put(me, chase);
    assert_eq!(play(&mut r, 60, 1), []);
    let blow = AiDamaged {
        source: foe,
        amount: 1.0,
    };
    r.world.signal(me, blow);
    assert!(!play(&mut r, 10, 1).is_empty());
}

#[test]
fn without_rules_nothing_new_is_recorded() {
    let mut r = rig(told(follow()), 1);
    let foe = r.thing(0.0, 6.0);
    let me = r.actor(0.0, 0.0, Some(foe));
    r.step(60);
    assert!(r.world.get::<Chase>(me).is_none() && r.world.get::<Using>(me).is_none());
}

// ---- All of it at once

fn crowd(threads: usize) -> WorldHash {
    let mut r = rig(build(prefer(vec![use_action(4.0), follow()])), threads);
    let foes = [r.thing(0.0, 0.0), r.thing(12.0, 3.0)];
    for foe in foes {
        let pools = BTreeMap::from([("strike".to_owned(), TurnPool::default())]);
        r.put(foe, TurnPools { pools });
    }
    for i in 0..100usize {
        let (x, z) = ((i * 7 % 40) as f32 / 2.0, (i * 3 % 17) as f32);
        let foe = foes[i % 2];
        let id = r.actor(x, z, Some(foe));
        let turn = (i % 3 == 0).then(|| ActionTurn {
            pool: "strike".into(),
            cost: 1,
        });
        let bite = Action {
            turn,
            cooldown: 0.2,
            ..Action::default()
        };
        r.put(id, list([("bite", bite), ("leap", action(2.0, 5.0, 1.0))]));
        r.put(id, Moves::default());
        let position = [x, 0.0, z];
        r.put(id, Home { position });
        let lost_sight = LostSight::Search {
            seconds: 1.0,
            radius: 3.0,
        };
        let rules = Following {
            lost_sight,
            beyond_home: Limit::At(6.0),
            rest_seconds: 0.5,
            ..Following::default()
        };
        r.put(id, rules);
        if i % 4 == 0 {
            sensed(&mut r, id, foe);
        }
    }
    play(&mut r, 240, 20);
    r.world.state_hash().unwrap()
}

#[test]
fn choices_are_the_same_at_1_and_8_threads() {
    assert_eq!(crowd(1), crowd(8));
}
