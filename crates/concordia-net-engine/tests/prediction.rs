//! 22.3a: configurable prediction and server reconciliation (ADR-0462), over a simulated link.

#[path = "support/predict.rs"]
mod support;

use concordia_core::external::ExternalInputs;
use concordia_core::id::DeterministicIdGen;
use concordia_net::session::{ClientConfig, PlayerId, SessionClient};
use concordia_net_engine::config::{CONTROL, INPUTS, PredictionSection};
use concordia_net_engine::predict::{
    InputBuffer, InputFrame, MAX_INPUT_TICKS, MAX_LEAD_TICKS, MAX_QUEUED_TICKS, Processed,
    decode_inputs, encode_inputs, split_header, with_header,
};
use concordia_net_engine::record::NET_SOURCE;
use concordia_net_engine::rpc::{RpcCall, RpcLog};
use concordia_net_engine::{NetPredicted, NetSection};
use concordia_scene::builtin::{PresentedOffset, Transform, drawn_transform};
use concordia_terra::{Predicted, World};
use support::{DT, Late, Move, Mover, Peer, Session, Shout, build, link, on, one_mover, spawn};

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}

#[test]
fn with_prediction_off_clients_show_only_server_state() {
    let (world, e) = one_mover();
    let mut s = Session::new(world);
    s.connect(link(50, 0, 0.0), PredictionSection::default());
    s.ticks(40);
    s.raise(0, e, Move { v: 6.0 });
    let local = s.local(0, e);
    let mut seen = Vec::new();
    for _ in 0..40 {
        s.tick();
        seen.push(s.clients[0].mover(local).x);
        let replica = s.clients[0].client(|c| {
            let net = c.map().net(local).unwrap();
            let entity = c.replica().entity(net).unwrap();
            entity.properties().count()
        });
        assert!(replica > 0);
        assert!(s.clients[0].world.get::<Predicted>(local).is_none());
    }
    assert!(
        seen[..6].iter().all(|x| *x == 0.0),
        "nothing before the trip"
    );
    assert!(*seen.last().unwrap() > 0.0, "the ordinary RPC still works");
    assert!(s.clients[0].outside.0.lock().unwrap().steps.is_empty());
    assert_eq!(s.clients[0].stats(), Default::default());
    assert!(s.server.server(|s| s.inputs(PlayerId(0)).is_none()));
    assert_eq!(s.mismatches(), 0, "the world is the replica");
}

#[test]
fn a_predicted_input_acts_on_the_client_the_same_tick() {
    let (world, e) = one_mover();
    let mut s = Session::new(world);
    s.connect(link(50, 0, 0.0), on());
    s.until_predicting(0);
    let local = s.local(0, e);
    s.raise(0, e, Move { v: 6.0 });
    s.tick();
    assert!(near(s.clients[0].mover(local).x, 6.0 * DT));
    assert_eq!(s.server.mover(e).x, 0.0, "the server hasn't heard yet");
    s.ticks(30);
    assert!(s.server.mover(e).x > 0.0);
}

#[test]
fn a_matching_prediction_is_never_corrected() {
    let (world, e) = one_mover();
    let mut s = Session::new(world);
    s.connect(link(50, 0, 0.0), on());
    s.until_predicting(0);
    let before = s.clients[0].stats();
    for t in 0..120u8 {
        if t % 7 == 0 {
            s.raise(
                0,
                e,
                Move {
                    v: f32::from(t % 5) - 1.5,
                },
            );
        }
        s.tick();
    }
    assert_eq!(s.clients[0].stats(), before);
    assert_eq!(before.corrections, 0);
    assert!(s.clients[0].client(|c| c.prediction().unprocessed()) > 3);
    assert_eq!(s.mismatches(), 0, "checkpoints skip what is predicted");
}

#[test]
fn a_predicted_component_reconciles_to_the_server_after_a_correction() {
    let (world, e) = one_mover();
    let mut s = Session::new(world);
    s.connect(link(50, 0, 0.0), on());
    s.until_predicting(0);
    let local = s.local(0, e);
    s.raise(0, e, Move { v: 3.0 });
    s.ticks(30);
    assert_eq!(s.clients[0].stats().corrections, 0);
    // Something only the server knows about.
    s.server.world.get_mut::<Mover>(e).unwrap().x += 5.0;
    s.ticks(30);
    let stats = s.clients[0].stats();
    assert_eq!(stats.corrections, 1, "one difference, one correction");
    assert_eq!(stats.last_component, Some("Mover"));
    assert!(stats.rerun_ticks >= 3, "{stats:?}");
    let (server, client) = (s.server.mover(e).x, s.clients[0].mover(local).x);
    assert!(client > server, "still ahead of the server by the trip");
    let calls = s.clients[0].outside.0.lock().unwrap().calls.clone();
    let at = |name| calls.iter().position(|c| *c == name).unwrap();
    assert!(at("restore") < at("correct") && at("correct") < at("settle"));
    let settled = calls.iter().filter(|c| **c == "settle").count() as u64;
    assert_eq!(settled, stats.rerun_ticks, "after every re-run tick");
    let steps = s.clients[0].outside.0.lock().unwrap().steps[&local];
    s.raise(0, e, Move { v: 0.0 });
    s.ticks(30);
    assert_eq!(s.clients[0].mover(local), s.server.mover(e));
    let after = s.clients[0].outside.0.lock().unwrap().steps[&local];
    assert_eq!(
        after,
        steps + 30,
        "re-run ticks were rewound outside components too"
    );
}

#[test]
fn only_configured_things_are_predicted() {
    let mut world = World::new();
    let mut ids = DeterministicIdGen::new(3);
    let mine = spawn(&mut world, &mut ids, 0, true);
    let unmarked = spawn(&mut world, &mut ids, 0, false);
    let theirs = spawn(&mut world, &mut ids, 1, true);
    let mut s = Session::new(world);
    s.connect(link(50, 0, 0.0), on());
    s.until_predicting(0);
    let locals = [mine, unmarked, theirs].map(|e| s.local(0, e));
    let marked: Vec<_> = s.clients[0].world.entities_with::<Predicted>().collect();
    assert_eq!(marked, [locals[0]]);
    // Moving on the server: a predicted system must not carry on for them here.
    s.server.world.get_mut::<Mover>(theirs).unwrap().v = 2.0;
    s.raise(0, mine, Move { v: 1.0 });
    s.raise(0, unmarked, Move { v: 1.0 });
    s.tick();
    assert!(s.clients[0].mover(locals[0]).x > 0.0);
    assert_eq!(s.clients[0].mover(locals[1]).x, 0.0);
    s.ticks(30);
    for (local, server) in [(locals[1], unmarked), (locals[2], theirs)] {
        let (here, there) = (s.clients[0].mover(local), s.server.mover(server));
        assert!(here.x > 0.0 && here.x < there.x, "late, not predicted");
        let steps = &s.clients[0].outside.0.lock().unwrap().steps;
        assert!(!steps.contains_key(&local));
    }
    // Turned off on the server: the client shows the server's state again.
    s.server
        .world
        .insert(mine, NetPredicted { on: false })
        .unwrap();
    s.ticks(30);
    assert!(s.clients[0].world.get::<Predicted>(locals[0]).is_none());
    let (here, there) = (s.clients[0].mover(locals[0]), s.server.mover(mine));
    assert!(here.x < there.x);
    assert_eq!(s.mismatches(), 0);
}

#[test]
fn corrections_are_smoothed_not_snapped() {
    let (world, e) = one_mover();
    let mut s = Session::new(world);
    s.connect(link(50, 0, 0.0), on());
    s.until_predicting(0);
    let local = s.local(0, e);
    s.server.world.get_mut::<Mover>(e).unwrap().x = 2.0;
    let drawn = |s: &Session| {
        let world = &s.clients[0].world;
        drawn_transform(world, local).unwrap().translation.x
    };
    let mut path = Vec::new();
    for _ in 0..30 {
        s.tick();
        let world = &s.clients[0].world;
        let simulated = world.get::<Transform>(local).unwrap().translation.x;
        assert!(simulated == 0.0 || simulated == 2.0, "corrected at once");
        path.push((simulated, drawn(&s)));
    }
    let hit = path.iter().position(|(x, _)| *x == 2.0).unwrap();
    assert!(path[hit].1.abs() < 1e-3, "drawn where it was");
    assert!(
        path.windows(2)
            .all(|w| w[1].1 >= w[0].1 && w[1].1 - w[0].1 < 0.5)
    );
    // 100 ms at 60 ticks a second.
    assert!(path[hit + 3].1 > 0.5 && path[hit + 3].1 < 1.5);
    assert_eq!(path[hit + 7].1, 2.0);
    assert!(s.clients[0].world.get::<PresentedOffset>(local).is_none());
    // Presentation only: the hash is the same with and without an offset.
    let hash = s.clients[0].world.state_hash().unwrap();
    let offset = PresentedOffset::between(
        &Transform::default(),
        &Transform {
            translation: [1.0, 0.0, 0.0].into(),
            ..Transform::default()
        },
    );
    s.clients[0].world.insert(local, offset).unwrap();
    assert_eq!(s.clients[0].world.state_hash().unwrap(), hash);
}

#[test]
fn a_correction_past_the_cap_takes_the_servers_state() {
    let (world, e) = one_mover();
    let mut s = Session::new(world);
    let section = PredictionSection {
        max_rerun_ticks: 8,
        ..on()
    };
    s.connect(link(100, 0, 0.0), section);
    s.until_predicting(0);
    let local = s.local(0, e);
    s.server.world.get_mut::<Mover>(e).unwrap().x = 2.0;
    s.ticks(30);
    let stats = s.clients[0].stats();
    assert_eq!((stats.past_cap, stats.rerun_ticks), (1, 0), "{stats:?}");
    assert!(s.clients[0].client(|c| c.prediction().is_holding()));
    assert_eq!(s.clients[0].mover(local).x, 2.0);
    // Its inputs still reach the server, whose state it shows.
    s.raise(0, e, Move { v: 1.0 });
    s.tick();
    assert_eq!(s.clients[0].mover(local).x, 2.0, "not predicted now");
    s.ticks(30);
    let (here, there) = (s.clients[0].mover(local).x, s.server.mover(e).x);
    assert!(here > 2.0 && here < there);
    // A faster link brings the server within the cap: predicting again.
    s.set_link(0, link(0, 0, 0.0));
    // What was on its way waits in the server's buffer, which drains slowly.
    s.ticks(150);
    assert!(!s.clients[0].client(|c| c.prediction().is_holding()));
    s.raise(0, e, Move { v: 0.0 });
    s.ticks(10);
    assert_eq!(s.clients[0].mover(local), s.server.mover(e));
}

fn call(rpc: &str) -> RpcCall {
    RpcCall {
        rpc: rpc.into(),
        target: concordia_replication::NetId(1),
        args: bytes::Bytes::from_static(&[0, 0, 128, 63]),
        reliable: true,
    }
}

fn frame(newest: u64, ticks: usize) -> InputFrame {
    InputFrame {
        newest,
        ticks: vec![vec![call("Move")]; ticks],
    }
}

#[test]
fn forged_input_ticks_are_refused() {
    // Duplicates and regressions change nothing.
    let mut b = InputBuffer::default();
    b.accept(frame(100, 1), 10).unwrap();
    b.accept(frame(100, 5), 10).unwrap();
    b.accept(frame(90, 1), 11).unwrap();
    assert_eq!(b.waiting(), 1);
    assert_eq!(b.release(11, 3)[0].0, 100);
    b.accept(frame(100, 1), 12).unwrap();
    assert!(b.release(12, 3).is_empty());
    assert_eq!(b.processed(), Some(100));
    // Ahead of the clock: refused, and running ahead in steps gains nothing.
    let far = 100 + MAX_LEAD_TICKS;
    assert!(b.accept(frame(far + 20, 1), 12).is_err());
    assert!(b.accept(frame(u64::MAX, 1), 12).is_err());
    b.accept(frame(far, 1), 12).unwrap();
    assert!(b.accept(frame(far + 8, 1), 13).is_err());
    assert_eq!(b.stats().refused, 3);
    b.accept(frame(far + 1, 1), 13).unwrap();
    // A first tick at the end of the range doesn't panic, here or later.
    let mut last = InputBuffer::default();
    last.accept(frame(u64::MAX, 3), 0).unwrap();
    assert_eq!(last.release(0, 3).len(), 1);
    assert_eq!(last.waiting(), 2);

    // The same through a session, from a client that isn't ours.
    let (world, e) = one_mover();
    let mut s = Session::new(world);
    let config = ClientConfig::new(CONTROL, build());
    let mut forger = SessionClient::new(s.hub.connect().unwrap(), config).unwrap();
    while forger.player().is_none() {
        s.server_tick();
        forger.poll();
    }
    let net = s.server.server(|s| s.map().net(e)).unwrap();
    let mut send = |s: &mut Session, name: &str, newest: u64| {
        let mut f = frame(newest, 1);
        f.ticks[0][0] = RpcCall {
            target: net,
            ..call(name)
        };
        forger
            .send(INPUTS, encode_inputs(&f, 1000).unwrap())
            .unwrap();
        s.server_tick();
    };
    send(&mut s, "Move", 50);
    send(&mut s, "Move", 5000);
    send(&mut s, "Shout", 51);
    s.server_tick();
    let stats = s.server.server(|s| s.inputs(PlayerId(0)).unwrap().stats());
    assert_eq!(
        stats.refused, 2,
        "a far tick, and an RPC that isn't an input"
    );
    assert!(s.server.mover(e).x > 0.0, "the honest one acted");
    let log = s.server.world.resource::<RpcLog>().unwrap();
    assert_eq!(log.len(), 1);
}

#[test]
fn a_full_input_buffer_drops_the_oldest_and_catches_up_only_on_time_lost() {
    let mut b = InputBuffer::default();
    b.accept(frame(0, 1), 1).unwrap();
    b.release(1, 3);
    for now in 2..12 {
        assert!(b.release(now, 3).is_empty());
    }
    assert_eq!(b.stats().starved, 10);
    b.accept(frame(8, 8), 17).unwrap();
    let taken: Vec<usize> = (17..24).map(|now| b.release(now, 3).len()).collect();
    assert_eq!(
        taken,
        [2, 2, 1, 1, 1, 1, 0],
        "two at once while more than 3 wait"
    );
    assert_eq!(b.processed(), Some(8));
    let mut fast = InputBuffer::default();
    fast.accept(frame(20, 20), 1).unwrap();
    let at_once = (1..=15).map(|now| fast.release(now, 3).len()).max();
    assert_eq!(at_once, Some(1), "no time was lost, so none is made up");
    let mut full = InputBuffer::default();
    full.accept(frame(60, 60), 1).unwrap();
    assert_eq!(full.waiting(), MAX_QUEUED_TICKS);
    assert_eq!(full.stats().dropped, 60 - MAX_QUEUED_TICKS as u64);
    assert_eq!(full.release(1, 3)[0].0, 60 - 31);
}

#[test]
fn a_player_keeps_acting_when_the_server_falls_behind() {
    // The server runs at half the client's speed for 20 seconds, and once stands still for 10.
    let mut b = InputBuffer::default();
    let (mut client, mut taken, mut idle, mut longest) = (0, 0, 0, 0);
    let ticks = 1200;
    for now in 0..ticks {
        client += if now == 600 { 600 } else { 2 };
        let _ = b.accept(frame(client, 60), now);
        let released = b.release(now, 3).len() as u64;
        taken += released;
        idle = if released == 0 { idle + 1 } else { 0 };
        longest = longest.max(idle);
    }
    assert!(longest <= 10, "no input for {longest} ticks");
    assert!(b.stats().refused > 0, "it ran too far ahead");
    // Running ahead gains nothing: an input a tick, and one more every 16 for drift.
    assert!(taken <= ticks + ticks / 16, "{taken} in {ticks} ticks");
}

#[test]
fn inputs_and_headers_survive_the_wire_and_refuse_garbage() {
    let f = frame(300, 4);
    let bytes = encode_inputs(&f, 1000).unwrap();
    assert_eq!(decode_inputs(&bytes).unwrap(), f);
    let small = encode_inputs(&f, bytes.len()).unwrap();
    let kept = decode_inputs(&small).unwrap();
    assert!(
        kept.ticks.len() < 4 && kept.newest == 300,
        "the oldest go first"
    );
    assert!(encode_inputs(&f, 10).is_err());
    for cut in 0..bytes.len() {
        assert!(decode_inputs(&bytes[..cut]).is_err(), "cut to {cut}");
    }
    assert!(decode_inputs(&[&bytes[..], &[0]].concat()).is_err());
    assert!(decode_inputs(&[9, 1, 1, 0]).is_err(), "an unknown version");
    assert!(decode_inputs(&[1, 0, 2, 0, 0]).is_err(), "before tick 0");
    let long = InputFrame {
        newest: 1000,
        ticks: vec![Vec::new(); MAX_INPUT_TICKS + 10],
    };
    let long = decode_inputs(&encode_inputs(&long, 5000).unwrap()).unwrap();
    assert_eq!(long.ticks.len(), MAX_INPUT_TICKS);

    let processed = Processed {
        tick: 1 << 40,
        digest: 0x0123_4567_89ab_cdef,
    };
    for header in [None, Some(processed)] {
        let message = with_header(header, b"packet");
        let (back, packet) = split_header(&message).unwrap();
        assert_eq!((back, packet.as_ref()), (header, &b"packet"[..]));
    }
    for bad in [&[][..], &[2, 0], &[1, 5, 1, 2]] {
        assert!(split_header(&bytes::Bytes::copy_from_slice(bad)).is_err());
    }
}

#[test]
fn a_server_replay_with_predicted_inputs_reproduces_its_hashes() {
    let (world, e) = one_mover();
    let mut live = Session::new(world);
    live.connect(link(40, 20, 0.05), on());
    live.until_predicting(0);
    for t in 0..90u8 {
        if t % 4 == 0 {
            live.raise(
                0,
                e,
                Move {
                    v: f32::from(t % 9),
                },
            );
        }
        if t == 20 {
            live.raise(0, e, Shout { loud: 1 });
        }
        live.tick();
    }
    assert!(live.server.mover(e).x > 1.0);
    let inputs = live.server.world.resource::<ExternalInputs>().unwrap();
    let records: Vec<_> = inputs
        .applied
        .iter()
        .filter(|r| r.source == NET_SOURCE)
        .cloned()
        .collect();
    assert!(
        records
            .iter()
            .any(|r| r.payload.contains("\"predicted\"") && r.payload.contains("\"tick\""))
    );

    let (mut world, _) = one_mover();
    world.insert_resource(ExternalInputs::playing(records));
    let mut replay = Session::new(world);
    for _ in 0..live.hashes.len() {
        replay.server_tick();
    }
    assert_eq!(replay.hashes, live.hashes);
}

#[test]
fn prediction_converges_over_a_bad_link() {
    let (world, e) = one_mover();
    let mut s = Session::new(world);
    s.connect(link(100, 20, 0.02), on());
    s.until_predicting(0);
    let local = s.local(0, e);
    let mut worst: f32 = 0.0;
    for t in 0..600u16 {
        if t % 20 == 0 {
            s.raise(
                0,
                e,
                Move {
                    v: f32::from(t / 20 % 5) - 2.0,
                },
            );
        }
        s.tick();
        worst = worst.max((s.clients[0].mover(local).x - s.server.mover(e).x).abs());
    }
    assert!(worst < 2.0, "never far apart: {worst}");
    s.raise(0, e, Move { v: 0.0 });
    s.ticks(90);
    assert_eq!(s.clients[0].mover(local), s.server.mover(e));
    let stats = s.clients[0].stats();
    println!(
        "{stats:?} {:?}",
        s.server.server(|s| s.inputs(PlayerId(0)).unwrap().stats())
    );
    assert_eq!(stats.past_cap, 0, "{stats:?}");
    assert!(stats.corrections < 120, "{stats:?}");
    assert_eq!(s.mismatches(), 0);
}

#[test]
fn inputs_stay_out_of_the_clients_own_signals_and_late_ones_act_next_tick() {
    let (world, e) = one_mover();
    let mut s = Session::new(world);
    s.connect(link(50, 0, 0.0), on());
    s.until_predicting(0);
    let local = s.local(0, e);
    let client = &mut s.clients[0].world;
    client.insert_resource(Late(local, Move { v: 6.0 }));
    s.tick();
    assert_eq!(s.clients[0].mover(local).x, 0.0, "raised after the pass");
    assert_eq!(s.clients[0].world.pending_signal_count("Move"), 0);
    s.tick();
    assert!(near(s.clients[0].mover(local).x, 6.0 * DT));
    assert!(s.clients[0].world.signals::<Move>().is_empty());
    s.ticks(30);
    assert_eq!(
        s.clients[0].stats().corrections,
        0,
        "the server took it too"
    );
    assert!(s.server.mover(e).x > 0.0);
}

#[test]
fn standalone_play_runs_predicted_systems_as_any_other() {
    let (world, e) = one_mover();
    let mut alone = Peer::standalone(world);
    let jobs = concordia_core::jobs::JobSystem::new(std::num::NonZeroUsize::MIN).unwrap();
    alone.world.signal(e, Move { v: 6.0 });
    alone.step(&jobs);
    assert!(near(alone.mover(e).x, 6.0 * DT));
    assert!(alone.world.get::<Predicted>(e).is_none());
}

#[test]
fn prediction_settings_are_checked_by_name_and_range() {
    let bad = |edit: fn(&mut PredictionSection), field: &str, range: &str| {
        let mut section = NetSection::default();
        edit(&mut section.prediction);
        let e = section.check().unwrap_err().to_string();
        assert!(e.contains(field) && e.contains(range), "{e}");
    };
    bad(
        |p| p.max_rerun_ticks = 0,
        "prediction.max_rerun_ticks",
        "1–240",
    );
    bad(
        |p| p.smoothing_ms = 1001,
        "prediction.smoothing_ms",
        "0–1000",
    );
    bad(
        |p| p.input_buffer_ticks = 17,
        "prediction.input_buffer_ticks",
        "1–16",
    );
    assert!(!NetSection::default().prediction.enabled);
}

#[test]
fn only_an_rpc_marked_predicted_describes_itself_so() {
    let rpc = |name: &str| {
        let registry = support::registry();
        registry.get_by_name(name).unwrap().info().rpc.unwrap()
    };
    let (input, plain) = (rpc("Move"), rpc("Shout"));
    assert!(input.predicted && !plain.predicted);
    let json = |rpc| serde_json::to_string(&rpc).unwrap();
    assert!(json(input).contains("\"predicted\":true"));
    assert_eq!(
        json(plain),
        r#"{"kind":"server","reliable":true}"#,
        "as before"
    );
}
