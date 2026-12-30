//! 22.3b: built-in predicted movement (ADR-0462), over a simulated link with real physics.

#[path = "support/predict.rs"]
mod support;
#[path = "support/walk.rs"]
mod walk;

use std::collections::BTreeMap;
use std::sync::Arc;

use concordia_core::jobs::JobSystem;
use concordia_core::math::Vec3;
use concordia_net::session::{ClientConfig, SessionClient};
use concordia_net_engine::config::{CONTROL, INPUTS, RPC_RELIABLE};
use concordia_net_engine::predict::{InputFrame, encode_inputs};
use concordia_net_engine::rpc::{RpcCall, encode_call};
use concordia_net_engine::{NetEngineError, NetSection, PredictionSection};
use concordia_physics::{CharacterMotion, CharacterMover, CharacterState, MoveInput};
use concordia_reflect::Reflect;
use concordia_scene::builtin::{Follow, PresentedOffset, Transform, drawn_transform};
use concordia_terra::World;
use support::{DT, Game, Peer, Session, build, link, on};
use walk::{
    Course, client_tick, course, here, physics_game, processed, registry, session, there, toward,
    walk,
};

/// Open ground, away from everything else.
const OPEN: Vec3 = Vec3::new(0.0, 0.0, 25.0);

/// Full speed, in metres a tick.
const STEP: f32 = 5.0 * DT;

fn jump(input: MoveInput) -> MoveInput {
    MoveInput {
        jump: true,
        ..input
    }
}

fn corrections(s: &Session) -> u64 {
    s.clients[0].stats().corrections
}

/// Moves the server's hero by `by`, which no client can predict.
fn shove(s: &mut Session, c: Course, by: Vec3) {
    let hero = s.server.world.get_mut::<Transform>(c.hero).unwrap();
    hero.translation += by;
}

#[test]
fn predicted_movement_matches_the_server_within_tolerance_at_150ms() {
    let (mut s, c) = session(OPEN, link(150, 0, 0.0), on());
    let start = corrections(&s);
    let mut mine: BTreeMap<u64, Vec3> = BTreeMap::new();
    let (mut compared, mut highest, mut lead) = (0, 0.0_f32, 0.0_f32);
    for t in 0..480u16 {
        let turn = f32::from(t / 60) * 1.1;
        let input = toward(turn.cos(), turn.sin() * 0.5);
        let input = if t % 100 == 40 { jump(input) } else { input };
        walk(&mut s, c, 1, input);
        mine.insert(client_tick(&s), here(&s, c).0);
        let at = there(&s, c).0;
        lead = lead.max(here(&s, c).0.distance(at));
        highest = highest.max(at.y);
        if let Some(then) = mine.get(&processed(&s)) {
            assert!(then.distance(at) < 0.01, "tick {t}: {then} there {at}");
            compared += 1;
        }
    }
    assert!(compared > 400 && highest > 0.8, "{compared}, {highest}");
    assert!(lead > 0.5, "ahead of the server by the trip: {lead}");
    assert_eq!(corrections(&s), start, "{:?}", s.clients[0].stats());
}

#[test]
fn walking_settles_to_no_corrections_after_one() {
    for (place, at, input) in [
        ("flat", Vec3::new(-3.0, 0.0, 9.0), toward(0.37, 0.31)),
        ("slope", Vec3::new(4.0, 0.0, 0.0), toward(0.31, 0.03)),
        ("wall", Vec3::new(-9.0, 0.0, -2.0), toward(0.43, -0.77)),
    ] {
        let (mut s, c) = session(at, link(75, 0, 0.0), on());
        walk(&mut s, c, 60, input);
        let before = corrections(&s);
        shove(&mut s, c, Vec3::new(-0.123_457, 0.0, 0.234_567));
        walk(&mut s, c, 30, input);
        let after = corrections(&s);
        assert!(after > before, "{place}: it was corrected");
        walk(&mut s, c, 90, input);
        assert_eq!(
            corrections(&s),
            after,
            "{place}: {:?}",
            s.clients[0].stats()
        );
        walk(&mut s, c, 60, toward(0.0, 0.0));
        let apart = here(&s, c).0.distance(there(&s, c).0);
        assert!(apart < 0.01, "{place}: {apart}");
    }
}

#[test]
fn a_held_jump_goes_no_higher_than_one() {
    let top = |ticks: u32| {
        let (mut s, c) = session(Vec3::ZERO, link(20, 0, 0.0), on());
        let start = corrections(&s);
        let mut top: f32 = 0.0;
        for t in 0..60 {
            let input = toward(0.0, 0.0);
            walk(&mut s, c, 1, if t < ticks { jump(input) } else { input });
            top = top.max(there(&s, c).0.y);
        }
        assert_eq!(corrections(&s), start);
        top
    };
    let (once, held) = (top(1), top(20));
    assert!(once > 0.9 && (once - held).abs() < 1e-3, "{once} {held}");
}

/// A client that isn't ours, sending what it likes for the hero.
#[test]
fn a_client_cannot_move_faster_by_sending_more() {
    let (world, c) = course();
    let game: Game = Arc::new(physics_game);
    let mut s = Session::with(world.clone(), world, registry(), game);
    let config = ClientConfig::new(CONTROL, build());
    let mut forger = SessionClient::new(s.hub.connect().unwrap(), config).unwrap();
    while forger.player().is_none() {
        s.server_tick();
        forger.poll();
    }
    let target = s.server.server(|s| s.map().net(c.hero)).unwrap();
    let call = |direction: Vec3| RpcCall {
        rpc: "MoveInput".into(),
        target,
        args: concordia_reflect::wire::encode(
            &MoveInput {
                direction,
                jump: true,
            },
            MoveInput::type_info(),
        )
        .unwrap()
        .into(),
        reliable: true,
    };
    let start = there(&s, c).0;
    let (mut last, mut top) = (start, 0.0_f32);
    for tick in 0..120u64 {
        let greedy = [
            call(Vec3::new(-1000.0, 50.0, 0.0)),
            call(Vec3::new(f32::MAX, 0.0, 0.0)),
            call(Vec3::new(f32::NAN, 0.0, 0.0)),
        ];
        for greedy in greedy.iter().cycle().take(9) {
            let bytes = encode_call(greedy).unwrap();
            forger.send(RPC_RELIABLE, bytes).unwrap();
        }
        let frame = InputFrame {
            newest: 100 + tick,
            ticks: vec![vec![greedy[0].clone(); 4]; 3],
        };
        let frame = encode_inputs(&frame, 1000).unwrap();
        forger.send(INPUTS, frame).unwrap();
        s.server_tick();
        forger.poll();
        let now = there(&s, c).0;
        let moved = (now - last) * Vec3::new(1.0, 0.0, 1.0);
        assert!(moved.length() < STEP + 1e-4, "tick {tick}: {moved}");
        last = now;
        top = top.max(now.y);
    }
    assert!((last - start).length() > 1.0, "it does move");
    assert!(top < 1.1, "and jumps no higher: {top}");
}

#[test]
fn inputs_that_stop_coming_stop_the_character() {
    let (mut s, c) = session(Vec3::ZERO, link(20, 0, 0.0), on());
    walk(&mut s, c, 30, toward(0.0, 0.2));
    s.ticks(40);
    let at = there(&s, c).0;
    assert!(at.z > 0.4);
    s.ticks(20);
    assert_eq!(there(&s, c).0, at, "a quarter of a second later it stands");
    assert!(here(&s, c).0.distance(at) < 0.01);
}

#[test]
fn standalone_play_moves_the_character_once_a_tick() {
    let game: Game = Arc::new(physics_game);
    let (world, c) = course();
    let mut alone = Peer::standalone_of(world, &game);
    let jobs = JobSystem::new(std::num::NonZeroUsize::MIN).unwrap();
    for _ in 0..60 {
        alone.world.signal(c.hero, toward(1.0, 0.0));
        alone.step(&jobs);
    }
    let x = |world: &World| world.get::<Transform>(c.hero).unwrap().translation.x;
    assert!((x(&alone.world) - 60.0 * STEP).abs() < 1e-3);
    // A script that writes the motion itself isn't overruled.
    let (mut world, c) = course();
    let motion = CharacterMotion {
        velocity: Vec3::new(1.0, 0.0, 0.0),
    };
    world.insert(c.hero, motion).unwrap();
    let mut scripted = Peer::standalone_of(world.clone(), &game);
    world.remove::<CharacterMover>(c.hero).unwrap();
    let mut plain = Peer::standalone_of(world, &game);
    for _ in 0..60 {
        scripted.step(&jobs);
        plain.step(&jobs);
    }
    assert!((x(&scripted.world) - 1.0).abs() < 1e-3);
    assert_eq!(x(&scripted.world), x(&plain.world));
}

/// A game that predicts something else of the character leaves its movement to the server.
#[test]
fn a_character_without_a_mover_is_not_moved_on_the_client() {
    let (mut world, c) = course();
    world.remove::<CharacterMover>(c.hero).unwrap();
    let game: Game = Arc::new(physics_game);
    let mut s = Session::with(world.clone(), world, registry(), game);
    s.connect(link(50, 0, 0.0), on());
    s.until_predicting(0);
    let motion = CharacterMotion {
        velocity: Vec3::new(1.0, 0.0, 0.0),
    };
    s.server.world.insert(c.hero, motion).unwrap();
    s.ticks(60);
    let (mine, theirs) = (here(&s, c).0.x, there(&s, c).0.x);
    assert!(mine > 0.5 && mine < theirs, "the server's, late: {mine}");
    assert_eq!(corrections(&s), 0);
    assert_eq!(s.mismatches(), 0);
}

/// Client 0's drawn places of the hero and of its camera.
fn drawn(s: &Session, c: Course) -> (Vec3, Vec3) {
    let world = &s.clients[0].world;
    let at = |e| drawn_transform(world, e).unwrap().translation;
    // The camera isn't networked, so it has the scene's own id everywhere.
    (at(s.local(0, c.hero)), at(c.camera))
}

#[test]
fn a_follow_camera_follows_the_drawn_position() {
    let (mut s, c) = session(Vec3::ZERO, link(75, 0, 0.0), on());
    let offset = s.server.world.get::<Follow>(c.camera).unwrap().offset;
    walk(&mut s, c, 20, toward(0.0, 0.1));
    let before = corrections(&s);
    shove(&mut s, c, Vec3::new(1.0, 0.0, 0.0));
    let (_, mut last) = drawn(&s, c);
    let mut hidden: f32 = 0.0;
    for _ in 0..40 {
        walk(&mut s, c, 1, toward(0.0, 0.1));
        let (hero, camera) = drawn(&s, c);
        assert!((camera - hero - offset).length() < 1e-4, "{camera} {hero}");
        assert!((camera - last).length() < 0.25, "no jerk: {last} {camera}");
        last = camera;
        let world = &s.clients[0].world;
        let simulated = world.get::<Transform>(c.camera).unwrap().translation;
        assert!(simulated.distance(here(&s, c).0 + offset) < 1e-4);
        hidden = hidden.max(simulated.distance(camera));
    }
    assert_eq!(corrections(&s), before + 1);
    assert!(hidden > 0.8, "the correction was hidden: {hidden}");
    // The offset stays out of the simulation: the same hash without it.
    let world = &mut s.clients[0].world;
    let hash = world.state_hash().unwrap();
    let hero = s.server.server(|s| s.map().net(c.hero)).unwrap();
    let hero = s.clients[0].client(|s| s.map().entity(hero)).unwrap();
    let shift = PresentedOffset {
        translation: Vec3::X,
        ..PresentedOffset::default()
    };
    let world = &mut s.clients[0].world;
    world.insert(hero, shift).unwrap();
    assert_eq!(world.state_hash().unwrap(), hash);
}

#[test]
fn a_teleport_is_shown_at_once() {
    for (by, at_once) in [(2.5, false), (3.5, true)] {
        let (mut s, c) = session(OPEN, link(75, 0, 0.0), on());
        let before = corrections(&s);
        shove(&mut s, c, Vec3::new(by, 0.0, 0.0));
        while corrections(&s) == before {
            s.tick();
        }
        let ((hero, camera), now) = (drawn(&s, c), here(&s, c).0);
        assert!((now.x - by).abs() < 0.01, "{by}: {now}");
        let seen = if at_once { by } else { 0.0 };
        assert!((hero.x - seen).abs() < 0.01, "{by}: drawn at {hero}");
        assert!((camera.x - seen).abs() < 0.01, "{by}: {camera}");
    }
}

#[test]
fn the_snap_distance_is_checked_by_name() {
    for bad in [-1.0, 1001.0, f32::NAN] {
        let mut section = NetSection::default();
        section.prediction.snap_distance = bad;
        let Err(NetEngineError::Config(why)) = section.check() else {
            panic!("{bad} was accepted");
        };
        assert!(why.contains("prediction.snap_distance") && why.contains("0–1000"));
    }
    assert_eq!(PredictionSection::default().snap_distance, 3.0);
}

#[test]
fn movement_converges_with_loss_and_jitter() {
    let (mut s, c) = session(Vec3::ZERO, link(75, 20, 0.03), on());
    let mut worst: f32 = 0.0;
    for t in 0..600u16 {
        let turn = f32::from(t / 40) * 2.3;
        let input = toward(turn.cos(), turn.sin() * 0.4);
        let input = if t % 90 == 10 { jump(input) } else { input };
        walk(&mut s, c, 1, input);
        worst = worst.max(here(&s, c).0.distance(there(&s, c).0));
    }
    assert!(worst < 3.0, "never far apart: {worst}");
    walk(&mut s, c, 60, toward(0.0, 0.0));
    let settled = corrections(&s);
    walk(&mut s, c, 60, toward(0.0, 0.0));
    let apart = here(&s, c).0.distance(there(&s, c).0);
    let stats = s.clients[0].stats();
    assert!(apart < 0.01, "{apart} {stats:?}");
    assert_eq!(corrections(&s), settled);
    assert_eq!(stats.past_cap, 0, "{stats:?}");
    assert!(settled < 200, "{stats:?}");
    println!("{worst} {stats:?}");
}

/// The client's lift is where the server's was a trip ago, so riding one is corrected all the way;
/// the view stays smooth, and it ends with the ride.
#[test]
fn riding_a_lift_stays_close_and_smooth() {
    let (mut s, c) = session(Vec3::new(-6.0, 0.25, 0.0), link(75, 0, 0.0), on());
    let mut last = drawn(&s, c).0;
    let (mut apart, mut jerk, mut top) = (0.0_f32, 0.0_f32, 0.0_f32);
    for _ in 0..400 {
        walk(&mut s, c, 1, toward(0.0, 0.0));
        let (mine, theirs) = (here(&s, c), there(&s, c));
        assert!(mine.1.on_floor && theirs.1.on_floor);
        apart = apart.max(mine.0.distance(theirs.0));
        jerk = jerk.max(drawn(&s, c).0.distance(last));
        last = drawn(&s, c).0;
        top = top.max(mine.0.y);
    }
    println!("lift: apart {apart} jerk {jerk} {:?}", s.clients[0].stats());
    assert!(top > 1.5, "it rode up: {top}");
    assert!(apart < 0.35, "{apart}");
    assert!(jerk < 0.06, "drawn smoothly: {jerk}");
    walk(&mut s, c, 60, toward(1.0, 0.0));
    let after = corrections(&s);
    walk(&mut s, c, 60, toward(0.0, 0.0));
    assert_eq!(corrections(&s), after, "off the lift");
    assert!(here(&s, c).0.distance(there(&s, c).0) < 0.01);
}

#[test]
fn pushing_a_body_converges() {
    let (mut s, c) = session(Vec3::new(0.0, 0.0, 2.0), link(75, 0, 0.0), on());
    let crate_at = |world: &World, e| world.get::<Transform>(e).unwrap().translation;
    let mut apart: f32 = 0.0;
    for _ in 0..90 {
        walk(&mut s, c, 1, toward(0.0, 0.6));
        apart = apart.max(here(&s, c).0.distance(there(&s, c).0));
    }
    println!("crate: apart {apart} {:?}", s.clients[0].stats());
    let pushed = crate_at(&s.server.world, c.crate_).z;
    assert!(pushed > 4.5, "the crate moved: {pushed}");
    assert!(apart < 1.0, "{apart}");
    walk(&mut s, c, 60, toward(0.0, 0.0));
    let after = corrections(&s);
    walk(&mut s, c, 60, toward(0.0, 0.0));
    assert_eq!(corrections(&s), after, "over once it stops");
    assert!(here(&s, c).0.distance(there(&s, c).0) < 0.01);
    let local = s.local(0, c.crate_);
    let crates = crate_at(&s.clients[0].world, local) - crate_at(&s.server.world, c.crate_);
    assert!(crates.length() < 0.01, "the crate is the server's");
}

#[test]
fn a_change_of_speed_on_the_server_is_predicted_from_then_on() {
    let (mut s, c) = session(Vec3::ZERO, link(75, 0, 0.0), on());
    walk(&mut s, c, 30, toward(0.0, 0.1));
    let before = corrections(&s);
    let mover = s.server.world.get_mut::<CharacterMover>(c.hero).unwrap();
    mover.max_speed = 8.0;
    walk(&mut s, c, 40, toward(0.0, 0.1));
    assert_eq!(corrections(&s), before + 1, "the change itself");
    let start = here(&s, c).0.z;
    walk(&mut s, c, 60, toward(0.0, 0.1));
    assert!((here(&s, c).0.z - start - 0.8).abs() < 0.01);
    assert_eq!(corrections(&s), before + 1);
    let floor = |s: CharacterState| s.on_floor;
    assert!(floor(here(&s, c).1));
}
