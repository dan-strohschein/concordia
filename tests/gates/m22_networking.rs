//! M22's gate (`just gate-tests M22`, plans/M22-networking.md): four players of the co-op sample
//! over bad connections. The dedicated server's part runs the real `concordia-server` binary; the
//! rest run in one process, where every tick and every byte can be checked. The editor's part is
//! `playtest.spec.ts` (`just gate-tests M22` runs it too).

use concordia_net_engine::rpc::RpcLog;
use concordia_net_engine::{NetSection, SimulateSection};
use serde_json::{Value, json};

use crate::coop::{Join, Side, Yard, play};
use crate::test_room::{at, flat};

/// The gate's connection, each way: 100 ms, 20 ms of jitter, 2% lost.
const LINK: SimulateSection = SimulateSection {
    latency_ms: 100,
    jitter_ms: 20,
    loss: 0.02,
};
const REPLAY: &str = "tests/replays/gate.replay.ron";

/// Item 1: `concordia-server` hosts the packaged sample for four clients, and refuses a fifth.
#[cfg(unix)]
#[test]
fn m22_four_clients_play_on_the_dedicated_server() {
    use crate::server::{Server, client, package_sample, server_on, step};

    let scratch = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let dir = scratch.path();
    let install = package_sample(dir);
    let mut server: Server = server_on(&install, dir.join("server"));
    let mut sides: Vec<Side> = (0..4)
        .map(|i| {
            let folder = dir.join(format!("client-{i}"));
            client(&install, &server, folder, 100 * (i + 1), LINK)
        })
        .collect();
    let run = |sides: &mut Vec<Side>, ticks| step(&mut sides.iter_mut().collect::<Vec<_>>(), ticks);
    run(&mut sides, 90);
    let mut players: Vec<u16> = sides.iter().filter_map(Side::player).collect();
    players.sort_unstable();
    assert_eq!(players, [0, 1, 2, 3], "{}", server.log());

    let mut fifth = client(&install, &server, dir.join("fifth"), 900, LINK);
    step(&mut [&mut fifth], 60);
    let why = fifth.refused().expect("the server is full");
    assert!(why.contains("server full (4/4)"), "{why}");
    drop(fifth);

    for tick in 0..60 {
        for side in &mut sides {
            let player = side.player().unwrap();
            play(side, player, tick * 6);
        }
        run(&mut sides, 6);
    }
    sides.iter_mut().for_each(|s| s.hold(&[]));
    run(&mut sides, 90);
    // Everyone fought, and all four screens tell the same story.
    let scores = |side: &mut Side| [0, 1, 2, 3].map(|p| side.fighter(p)["score"].clone());
    let first = scores(&mut sides[0]);
    assert!(
        first.iter().any(|score| score.as_u64() > Some(0)),
        "{first:?}"
    );
    for side in &mut sides {
        assert_eq!(scores(side), first);
        assert_eq!(side.errors(), json!([]));
    }
    assert!(server.stop().success());
    let log = server.log();
    assert!(!log.contains("differs"), "a client disagreed: {log}");
    assert!(!log.contains("ERROR"), "{log}");
}

/// Items 2, 6 and 7: the server sends a checkpoint of every tick, so each client compares its state
/// at every tick it acknowledged; no tick's packet passes the budget (`Yard::step` checks each);
/// and the server's recording replays to the same hashes with nobody connected.
#[test]
fn m22_every_acked_tick_agrees_within_budget_and_replays() {
    let mut yard = Yard::serving(|s| s.checkpoint_every = 1);
    let record = json!({"path": REPLAY, "checkpoint_every": 30});
    yard.server.ok("replay.record", record);
    for _ in 0..4 {
        yard.join(LINK);
    }
    yard.step(60);
    yard.fight(900);
    assert_eq!(yard.server.mismatches(), 0);
    for player in 0..4 {
        let hits = yard.server.fighter(player)["hits"].as_u64().unwrap();
        assert!(hits > 0, "player {player} hit something");
    }
    let stopped = yard.server.ok("replay.record", json!({"action": "stop"}));
    assert_eq!(stopped["checkpoints"], 33, "{stopped}");

    let mut alone = yard.replayer();
    let replayed = alone.ok("replay.run", json!({"path": REPLAY}));
    assert_eq!(replayed["ok"], true, "{replayed}");
    assert_eq!(replayed["matched"], stopped["checkpoints"], "{replayed}");
}

/// Item 3: a player who left comes back as a new one mid-game; one whose connection was cut gets
/// the same character back with its token.
#[test]
fn m22_players_rejoin_and_reconnect_mid_game() {
    let mut yard = Yard::serving(|_| {});
    for _ in 0..4 {
        yard.join(LINK);
    }
    yard.step(60);
    yard.fight(300);

    let gone = yard.clients.remove(1);
    let player = gone.player().unwrap();
    gone.leave();
    yard.step(30);
    assert!(yard.server.character(player).is_none());
    let back = yard.join(LINK);
    yard.step(60);
    assert_eq!(yard.clients[back].player(), Some(player), "the free place");
    assert_eq!(yard.server.fighter(player)["hits"], 0, "a new character");
    yard.fight(120);

    let cut = yard.clients.remove(0);
    let (player, token) = (cut.player().unwrap(), cut.token().unwrap());
    drop(cut);
    yard.step(120);
    let (id, before) = yard.server.character(player).expect("kept for its player");
    let back = yard.join_as(Join {
        simulate: LINK,
        token: Some(token),
        ..Join::default()
    });
    yard.step(60);
    let client = &mut yard.clients[back];
    assert_eq!(client.player(), Some(player));
    let (_, shown) = client.character(player).expect("its character");
    let score = |c: &Value| c["coop.Fighter"]["score"].clone();
    assert_eq!(score(&shown), score(&before));
    assert_eq!(yard.server.character(player).unwrap().0, id);
    client_moves(&mut yard, back);
}

/// `client`'s keys move its character on the server.
fn client_moves(yard: &mut Yard, client: usize) {
    let player = yard.clients[client].player().unwrap();
    let place = |yard: &mut Yard| at(&yard.server.character(player).unwrap().1);
    let start = place(yard);
    let way = if start[0] > 0.0 { "A" } else { "D" };
    yard.clients[client].hold(&[way]);
    yard.step(60);
    yard.clients[client].hold(&[]);
    let now = place(yard);
    assert!(flat(start, now) > 0.5, "{start:?} to {now:?}");
}

/// Item 4: a call on another player's character and a token past its time are refused, and nothing
/// changes.
#[test]
fn m22_forged_calls_and_expired_tokens_are_refused() {
    let mut yard = Yard::serving(|s: &mut NetSection| s.reconnect_grace_secs = 1);
    let cheat = yard.join(SimulateSection::default());
    yard.join(SimulateSection::default());
    yard.step(30);
    let cheat_player = yard.clients[cheat].player().unwrap();
    let victim_player = 1 - cheat_player;
    let (victim, _) = yard.clients[cheat].character(victim_player).unwrap();
    // Husks may still hurt them.
    let loot = |yard: &mut Yard| yard.server.fighter(victim_player)["score"].clone();
    let before = loot(&mut yard);
    yard.clients[cheat].forge(&victim, "coop.Grab", &Value::Null);
    yard.step(10);
    let refused = yard.server.resource(|log: &RpcLog| {
        let calls = log.refused().map(|e| (e.rpc.clone(), e.actor.to_string()));
        calls.collect::<Vec<_>>()
    });
    let forged = ("coop.Grab".to_owned(), format!("player:{cheat_player}"));
    assert_eq!(refused, Some(vec![forged]));
    assert_eq!(loot(&mut yard), before);

    let cut = yard.clients.remove(cheat);
    let token = cut.token().unwrap();
    drop(cut);
    yard.step(200);
    assert!(
        yard.server.character(cheat_player).is_none(),
        "its time is up"
    );
    let late = yard.join_as(Join {
        token: Some(token),
        ..Join::default()
    });
    yard.step(30);
    let why = yard.clients[late].refused().expect("refused");
    assert!(why.contains("expired"), "{why}");
    assert!(yard.server.character(cheat_player).is_none());
    assert_eq!(loot(&mut yard), before);
}

/// Item 5: with prediction a key moves the player's own character on the same tick, and it ends
/// where the server has it; without, it moves only once the server says so.
#[test]
fn m22_prediction_is_as_configured() {
    let (with, gap) = answers_after(true);
    assert_eq!(with, 1, "the same tick");
    assert!(gap < 0.05, "ended {gap} m from the server's");
    let (without, gap) = answers_after(false);
    // There and back is 200 ms, give or take 40: at least 9 ticks.
    assert!(without >= 9, "moved after {without} ticks");
    assert!(gap < 0.05, "ended {gap} m from the server's");
}

/// Ticks from a key to the client's own character moving, and how far from the server's it ends.
fn answers_after(prediction: bool) -> (u32, f64) {
    let mut yard = Yard::serving(|_| {});
    let me = yard.join_as(Join {
        simulate: LINK,
        prediction,
        ..Join::default()
    });
    yard.step(120);
    let player = yard.clients[me].player().unwrap();
    let place = |side: &mut Side| at(&side.character(player).unwrap().1);
    let start = place(&mut yard.clients[me]);
    yard.clients[me].hold(&["D"]);
    let mut ticks = 0;
    while flat(start, place(&mut yard.clients[me])) < 0.001 {
        yard.step(1);
        ticks += 1;
        assert!(ticks < 120, "it never moved");
    }
    yard.step(60);
    yard.clients[me].hold(&[]);
    yard.step(90);
    let (here, there) = (place(&mut yard.clients[me]), place(&mut yard.server));
    assert!(flat(start, there) > 0.5, "it walked");
    (ticks, flat(here, there))
}
