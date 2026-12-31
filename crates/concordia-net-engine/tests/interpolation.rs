//! 22.3c: a client shows what it doesn't predict a little behind the server, evenly (ADR-0462).

#[path = "support/predict.rs"]
mod support;

use concordia_core::id::{DeterministicIdGen, EntityId};
use concordia_core::math::{Quat, Vec3};
use concordia_net::link::PeerLink;
use concordia_net_engine::interp::MAX_EXTRAPOLATION_MS;
use concordia_net_engine::{NetPredicted, NetReplicated, NetRole, NetSection, PredictionSection};
use concordia_scene::builtin::{Parent, Transform, drawn_transform, set_parent, world_transform};
use concordia_terra::World;
use support::{Mover, Session, link, on, spawn};

const DELAY: u32 = 100;
/// A tick's way at 6 m/s.
const STEP: f32 = 0.1;

fn off() -> PredictionSection {
    PredictionSection::default()
}

/// A world with a mover nobody predicts, at 6 m/s along x.
fn moving() -> (World, EntityId) {
    let mut world = World::new();
    let e = spawn(&mut world, &mut DeterministicIdGen::new(3), 9, false);
    drive(&mut world, e, 6.0);
    (world, e)
}

fn drive(world: &mut World, e: EntityId, v: f32) {
    world.get_mut::<Mover>(e).unwrap().v = v;
}

/// Puts the server's mover at `x`.
fn put(s: &mut Session, e: EntityId, x: f32) {
    s.server.world.get_mut::<Mover>(e).unwrap().x = x;
}

fn session(world: World, link: PeerLink, delay_ms: u32) -> Session {
    let mut s = Session::new(world);
    s.connect_showing(link, off(), delay_ms, World::new());
    s.ticks(60);
    s
}

fn shown(s: &Session, e: EntityId) -> Transform {
    *s.clients[0].world.get(s.local(0, e)).unwrap()
}

fn shown_x(s: &Session, e: EntityId) -> f32 {
    shown(s, e).translation.x
}

fn server_x(s: &Session, e: EntityId) -> f32 {
    s.server.mover(e).x
}

/// How far the shown entity moves on each of `ticks` ticks.
fn steps(s: &mut Session, e: EntityId, ticks: u32) -> Vec<f32> {
    (0..ticks)
        .map(|_| {
            let before = shown_x(s, e);
            s.tick();
            shown_x(s, e) - before
        })
        .collect()
}

fn range(steps: &[f32]) -> (f32, f32) {
    let least = steps.iter().copied().fold(f32::MAX, f32::min);
    (least, steps.iter().copied().fold(f32::MIN, f32::max))
}

#[test]
fn remote_motion_is_smooth_under_jitter() {
    let bad = link(50, 25, 0.05);
    let (world, e) = moving();
    let mut s = session(world, bad, DELAY);
    let (least, most) = range(&steps(&mut s, e, 300));
    assert!(
        least > 0.9 * STEP && most < 1.1 * STEP,
        "{least}..{most} instead of {STEP}"
    );
    let behind = server_x(&s, e) - shown_x(&s, e);
    assert!((0.7..1.3).contains(&behind), "100 ms and the way: {behind}");
    assert_eq!(s.mismatches(), 0, "checkpoints leave shown values out");

    let (world, e) = moving();
    let mut raw = session(world, bad, 0);
    let (least, most) = range(&steps(&mut raw, e, 300));
    assert!(
        least <= 0.0 && most > 1.9 * STEP,
        "without: {least}..{most}"
    );
}

#[test]
fn with_interpolation_off_the_newest_value_shows_at_once() {
    let (world, e) = moving();
    let mut s = session(world, link(0, 0, 0.0), 0);
    for _ in 0..20 {
        s.tick();
        let net = s.server.server(|s| s.map().net(e)).unwrap();
        let newest = s.clients[0].client(|c| c.replica().newest()).unwrap();
        assert_eq!(
            newest.tick,
            concordia_net_engine::driver::world_tick(&s.server.world)
        );
        assert!(s.clients[0].client(|c| c.map().entity(net)).is_some());
        assert_eq!(shown_x(&s, e), server_x(&s, e));
    }
}

#[test]
fn late_snapshots_are_bridged_for_a_while_then_it_holds() {
    let (world, e) = moving();
    let mut s = session(world, link(30, 0, 0.0), DELAY);
    s.set_link(0, link(30, 0, 1.0));
    let steps = steps(&mut s, e, 60);
    let going = steps
        .iter()
        .take_while(|d| (*d - STEP).abs() < 0.02)
        .count();
    // What was on its way, the delay's 6 ticks, then the 6 it may go on.
    assert!((12..=16).contains(&going), "{going}: {steps:?}");
    let after = &steps[going + 1..];
    assert!(after.iter().all(|d| d.abs() < 1e-4), "{after:?}");
    let stats = s.clients[0].client(|c| c.interpolation().stats());
    let most = u64::from(MAX_EXTRAPOLATION_MS * 60 / 1000);
    assert!(
        (most - 1..=most).contains(&stats.extrapolated_ticks),
        "{stats:?}"
    );
    assert!(stats.held_ticks > 30, "{stats:?}");
    s.set_link(0, link(30, 0, 0.0));
    s.ticks(90);
    let behind = server_x(&s, e) - shown_x(&s, e);
    assert!((0.7..1.1).contains(&behind), "back in step: {behind}");
}

#[test]
fn what_stops_ends_exactly_on_the_servers_place() {
    let (world, e) = moving();
    let mut s = session(world, link(40, 15, 0.05), DELAY);
    drive(&mut s.server.world, e, 0.0);
    s.ticks(60);
    let there = *s.server.world.get::<Transform>(e).unwrap();
    assert_eq!(shown(&s, e), there);
    // It sets off again without running ahead of the server.
    drive(&mut s.server.world, e, 6.0);
    let (least, most) = range(&steps(&mut s, e, 60));
    assert!(least >= 0.0 && most < 1.1 * STEP, "{least}..{most}");
    assert_eq!(s.mismatches(), 0);
}

#[test]
fn teleports_are_not_smeared() {
    let (world, e) = moving();
    let mut s = session(world, link(30, 10, 0.0), DELAY);
    let from = server_x(&s, e);
    put(&mut s, e, 50.0);
    for _ in 0..60 {
        s.tick();
        let x = shown_x(&s, e);
        assert!(x < from + 1.0 || x >= 50.0, "in between: {x}");
    }
    assert!(shown_x(&s, e) > 50.0);
}

#[test]
fn spawns_stand_where_they_spawned() {
    let (world, _) = moving();
    let mut s = session(world, link(30, 0, 0.0), DELAY);
    let late = spawn(
        &mut s.server.world,
        &mut DeterministicIdGen::new(77),
        9,
        false,
    );
    put(&mut s, late, 40.0);
    drive(&mut s.server.world, late, 6.0);
    s.server
        .world
        .get_mut::<Transform>(late)
        .unwrap()
        .translation
        .x = 40.0;
    let mut seen = Vec::new();
    for _ in 0..40 {
        s.tick();
        let net = s.server.server(|s| s.map().net(late));
        if net.is_some_and(|n| s.clients[0].client(|c| c.map().entity(n)).is_some()) {
            seen.push(shown_x(&s, late));
        }
    }
    assert!(seen[0] >= 40.0 && seen[0] < 40.2, "{seen:?}");
    let moves: Vec<f32> = seen.windows(2).map(|w| w[1] - w[0]).collect();
    assert!(
        range(&moves).0 >= 0.0 && range(&moves).1 < 1.1 * STEP,
        "{seen:?}"
    );
}

#[test]
fn an_entity_coming_back_into_sight_starts_where_it_is() {
    let mut world = World::new();
    let mut ids = DeterministicIdGen::new(3);
    let me = spawn(&mut world, &mut ids, 0, false);
    let e = spawn(&mut world, &mut ids, 9, false);
    let mut s = Session::with_section(
        world,
        NetSection {
            role: NetRole::Server,
            relevance_radius: 30.0,
            ..NetSection::default()
        },
    );
    s.connect_showing(link(20, 0, 0.0), off(), DELAY, World::new());
    put(&mut s, e, -20.0);
    s.ticks(60);
    assert_eq!(shown_x(&s, e), -20.0);
    put(&mut s, e, 1000.0);
    s.ticks(30);
    let net = s.server.server(|s| s.map().net(e)).unwrap();
    assert!(s.clients[0].client(|c| c.map().entity(net)).is_none());
    put(&mut s, e, 20.0);
    for _ in 0..40 {
        s.tick();
        if s.clients[0].client(|c| c.map().entity(net)).is_some() {
            assert_eq!(shown_x(&s, e), 20.0);
        }
    }
    assert_eq!(shown_x(&s, e), 20.0);
    assert_eq!(shown_x(&s, me), 0.0);
}

#[test]
fn a_new_parent_doesnt_move_it_across_the_map() {
    let (mut world, cart) = moving();
    let mut ids = DeterministicIdGen::new(50);
    let box_ = world.spawn(&mut ids).unwrap();
    world.insert(box_, NetReplicated).unwrap();
    let start = Transform {
        translation: Vec3::new(6.0, 0.0, 1.0),
        ..Transform::default()
    };
    world.insert(box_, start).unwrap();
    let mut s = session(world, link(30, 0, 0.0), DELAY);
    let place = |s: &Session| {
        let local = s.local(0, box_);
        let m = world_transform(&s.clients[0].world, local).unwrap();
        m.w_axis.truncate()
    };
    // Loaded onto the cart from next to it.
    let next_to = Vec3::new(server_x(&s, cart), 0.0, 1.0);
    let world = &mut s.server.world;
    world.get_mut::<Transform>(box_).unwrap().translation = next_to;
    s.ticks(60);
    let world = &mut s.server.world;
    let rel = Vec3::new(next_to.x - world.get::<Mover>(cart).unwrap().x, 0.0, 1.0);
    set_parent(world, box_, cart).unwrap();
    world.get_mut::<Transform>(box_).unwrap().translation = rel;
    let mut at = place(&s);
    for _ in 0..60 {
        s.tick();
        let now = place(&s);
        assert!((now - at).length() < 0.35, "{at} to {now}");
        at = now;
    }
    let cart_at = shown_x(&s, cart);
    assert!((at.x - cart_at - rel.x).abs() < 1e-3, "rides along: {at}");
    let local = s.local(0, box_);
    assert!(s.clients[0].world.get::<Parent>(local).is_some());
}

#[test]
fn turns_are_shown_between_snapshots() {
    let mut world = World::new();
    let e = world.spawn(&mut DeterministicIdGen::new(3)).unwrap();
    world.insert(e, NetReplicated).unwrap();
    world.insert(e, Transform::default()).unwrap();
    let mut s = session(world, link(30, 15, 0.05), DELAY);
    let turn = 0.05;
    let mut before = shown(&s, e).rotation;
    for tick in 0..120u16 {
        let t = s.server.world.get_mut::<Transform>(e).unwrap();
        t.rotation = Quat::from_rotation_y(f32::from(tick) * turn);
        s.tick();
        let now = shown(&s, e).rotation;
        let by = before.angle_between(now);
        assert!(by < 1.15 * turn, "tick {tick}: {by}");
        assert!(tick < 40 || by > 0.85 * turn, "tick {tick}: {by}");
        before = now;
    }
}

#[test]
fn prediction_and_interpolation_hand_over_without_a_jump() {
    let mut world = World::new();
    let e = spawn(&mut world, &mut DeterministicIdGen::new(3), 0, true);
    drive(&mut world, e, 6.0);
    let mut s = Session::new(world);
    s.connect_showing(link(50, 0, 0.0), on(), DELAY, World::new());
    s.until_predicting(0);
    let local = s.local(0, e);
    let drawn = |s: &Session| {
        drawn_transform(&s.clients[0].world, local)
            .unwrap()
            .translation
            .x
    };
    let behind = |s: &Session| server_x(s, e) - shown_x(s, e);
    let mut at = drawn(&s);
    assert!(behind(&s).abs() < 0.8, "predicted: {}", behind(&s));
    for on in [false, true, false] {
        s.server.world.insert(e, NetPredicted { on }).unwrap();
        for _ in 0..40 {
            s.tick();
            let now = drawn(&s);
            // Up to 1.2 m apart, faded over 6 ticks, besides its own way.
            assert!((now - at).abs() < 0.45, "on {on}: {at} to {now}");
            at = now;
        }
        let predicts = s.clients[0].client(|c| c.prediction().entities().count());
        assert_eq!(predicts, usize::from(on));
        assert_eq!(shown_x(&s, e), at, "nothing left to fade");
        match on {
            true => assert!(behind(&s) < 0.8, "predicted: {}", behind(&s)),
            false => assert!(behind(&s) > 0.8, "interpolated: {}", behind(&s)),
        }
    }
    assert_eq!(s.mismatches(), 0);
}

#[test]
fn the_settings_are_checked_by_name_and_range() {
    let bad = |edit: fn(&mut NetSection), field: &str| {
        let mut section = NetSection::default();
        edit(&mut section);
        let e = section.check().unwrap_err().to_string();
        assert!(e.contains(field) && e.contains("0–1000"), "{e}");
    };
    bad(|s| s.interpolation_ms = 1001, "interpolation_ms");
    bad(|s| s.rewind_cap_ms = 1001, "rewind_cap_ms");
    let section = NetSection::default();
    assert_eq!(
        (section.interpolation_ms, section.rewind_cap_ms),
        (100, 350)
    );
}
