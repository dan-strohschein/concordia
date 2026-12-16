//! Session tests (M22 22.1e): join, snapshot on join, tokens, reconnect, leave and the cap.
//!
//! Everything runs on the deterministic in-memory hub, driven by explicit ticks.

use bytes::Bytes;
use concordia_net::memory::{MemoryHub, MemoryTransport};
use concordia_net::session::{
    BuildIdentity, ClientConfig, ClientEvent, LeaveReason, PlayerCap, PlayerId, ServerConfig,
    ServerEvent, ServerSecret, SessionClient, SessionServer, SessionToken, TOKEN_LEN, Tick, Ticks,
};
use concordia_net::{
    ChannelId, ChannelTable, Delivery, DisconnectReason, PeerId, Transport, TransportEvent,
};

const CONTROL: ChannelId = ChannelId(0);
const GAME: ChannelId = ChannelId(1);
const DATAGRAMS: ChannelId = ChannelId(2);
const ROUNDS: usize = 4;

type Client = SessionClient<MemoryTransport>;

fn channels() -> ChannelTable {
    ChannelTable::new([
        (CONTROL, Delivery::ReliableOrdered),
        (GAME, Delivery::ReliableOrdered),
        (DATAGRAMS, Delivery::Unreliable),
    ])
    .expect("valid channel table")
}

fn build_with(protocol: u32, code: &str) -> BuildIdentity {
    BuildIdentity::new("concordia-test", protocol, &[("code", code)]).expect("valid build")
}

fn build() -> BuildIdentity {
    build_with(1, "code-v1")
}

fn server_config(cap: u16, grace: u64, lifetime: u64) -> ServerConfig {
    let mut config = ServerConfig::new(CONTROL, build(), PlayerCap::new(cap).expect("cap"));
    config.grace = Ticks::new(grace).expect("grace");
    config.token_lifetime = Ticks::new(lifetime).expect("lifetime");
    config
}

/// A server on a memory hub and the caller's clock.
struct Harness {
    hub: MemoryHub,
    server: SessionServer<MemoryTransport>,
    now: Tick,
}

/// What each side saw during a pump.
#[derive(Debug, Default)]
struct Seen {
    server: Vec<ServerEvent>,
    clients: Vec<Vec<ClientEvent>>,
}

impl Harness {
    fn new(config: ServerConfig) -> Self {
        Self::with_channels(config, channels())
    }

    fn with_channels(config: ServerConfig, table: ChannelTable) -> Self {
        Self::build(config, table, ServerSecret::from_seed(7))
    }

    fn with_secret(config: ServerConfig, secret: ServerSecret) -> Self {
        Self::build(config, channels(), secret)
    }

    fn build(config: ServerConfig, table: ChannelTable, secret: ServerSecret) -> Self {
        let (hub, transport) = MemoryHub::new(table);
        let server = SessionServer::new(transport, config, secret).expect("server");
        Self {
            hub,
            server,
            now: Tick(0),
        }
    }

    fn client(&mut self, config: ClientConfig) -> Client {
        let transport = self.hub.connect().expect("connect");
        SessionClient::new(transport, config).expect("client")
    }

    fn fresh_client(&mut self) -> Client {
        self.client(ClientConfig::new(CONTROL, build()))
    }

    fn raw_client(&mut self) -> MemoryTransport {
        self.hub.connect().expect("connect")
    }

    fn at(&mut self, tick: u64) {
        assert!(tick >= self.now.0, "the test clock must not go backwards");
        self.now = Tick(tick);
    }

    /// Polls the clients and the server a few rounds at the current tick.
    fn pump(&mut self, clients: &mut [&mut Client]) -> Seen {
        let mut seen = Seen {
            server: Vec::new(),
            clients: vec![Vec::new(); clients.len()],
        };
        for _ in 0..ROUNDS {
            for (client, log) in clients.iter_mut().zip(seen.clients.iter_mut()) {
                log.extend(client.poll());
            }
            seen.server
                .extend(self.server.poll(self.now).expect("monotonic clock"));
        }
        seen
    }

    fn pump_server(&mut self) -> Vec<ServerEvent> {
        self.pump(&mut []).server
    }
}

fn welcomed(events: &[ClientEvent]) -> Option<(PlayerId, SessionToken, Tick)> {
    events.iter().find_map(|e| match e {
        ClientEvent::Welcomed {
            player,
            token,
            server_tick,
        } => Some((*player, token.clone(), *server_tick)),
        _ => None,
    })
}

fn refusal(events: &[ClientEvent]) -> Option<String> {
    events.iter().find_map(|e| match e {
        ClientEvent::Refused { reason } => Some(reason.clone()),
        _ => None,
    })
}

fn server_refusal(events: &[ServerEvent]) -> Option<String> {
    events.iter().find_map(|e| match e {
        ServerEvent::Refused { reason, .. } => Some(reason.clone()),
        _ => None,
    })
}

fn joined(events: &[ServerEvent]) -> Vec<PlayerId> {
    events
        .iter()
        .filter_map(|e| match e {
            ServerEvent::Joined { player, .. } => Some(*player),
            _ => None,
        })
        .collect()
}

fn snapshot(events: &[ClientEvent]) -> Option<Bytes> {
    events.iter().find_map(|e| match e {
        ClientEvent::Snapshot { bytes } => Some(bytes.clone()),
        _ => None,
    })
}

/// Joins a fresh client and returns it with its player and token.
fn join(h: &mut Harness) -> (Client, PlayerId, SessionToken) {
    let mut client = h.fresh_client();
    let seen = h.pump(&mut [&mut client]);
    let (player, token, _) = welcomed(&seen.clients[0]).expect("welcomed");
    assert_eq!(joined(&seen.server), vec![player]);
    (client, player, token)
}

/// Tries to rejoin with `token`, returning the client's events.
fn rejoin(h: &mut Harness, token: SessionToken) -> (Client, Seen) {
    let mut client = h.client(ClientConfig::new(CONTROL, build()).with_token(token));
    let seen = h.pump(&mut [&mut client]);
    (client, seen)
}

fn disconnected(events: &[TransportEvent]) -> bool {
    events
        .iter()
        .any(|e| matches!(e, TransportEvent::Disconnected { .. }))
}

/// A hand-encoded v1 hello without a token: `[1][1][engine str][protocol u32][content str][0]`.
fn hello_bytes(build: &BuildIdentity) -> Bytes {
    let mut out = vec![1u8, 1];
    let put_str = |out: &mut Vec<u8>, s: &str| {
        out.extend_from_slice(&u16::try_from(s.len()).expect("short").to_le_bytes());
        out.extend_from_slice(s.as_bytes());
    };
    put_str(&mut out, &build.engine);
    out.extend_from_slice(&build.protocol.to_le_bytes());
    put_str(&mut out, &build.content);
    out.push(0);
    Bytes::from(out)
}

fn tampered(token: &SessionToken) -> SessionToken {
    let mut bytes = token.to_bytes();
    bytes[TOKEN_LEN - 1] ^= 0x01;
    SessionToken::from_bytes(&bytes).expect("right length")
}

// ---- Required tests --------------------------------------------------------------------------

#[test]
fn join_mid_game_gets_a_full_snapshot() {
    let mut h = Harness::new(server_config(4, 100, 1000));
    let (mut first, first_player, _) = join(&mut h);
    let first_snapshot = Bytes::from_static(b"world at tick 0");
    h.server
        .send_snapshot(first_player, first_snapshot.clone())
        .expect("snapshot");
    assert_eq!(
        snapshot(&h.pump(&mut [&mut first]).clients[0]),
        Some(first_snapshot)
    );

    h.at(500);
    let mut late = h.fresh_client();
    let seen = h.pump(&mut [&mut late, &mut first]);
    let (late_player, _, server_tick) = welcomed(&seen.clients[0]).expect("late join welcomed");
    assert_ne!(late_player, first_player);
    assert_eq!(
        server_tick,
        Tick(500),
        "the welcome carries the server tick"
    );
    assert_eq!(joined(&seen.server), vec![late_player]);

    let world = Bytes::from_static(b"the whole world at tick 500");
    h.server
        .send_snapshot(late_player, world.clone())
        .expect("snapshot");
    let seen = h.pump(&mut [&mut late, &mut first]);
    assert_eq!(snapshot(&seen.clients[0]), Some(world));
    assert_eq!(snapshot(&seen.clients[1]), None, "only the joiner gets it");
}

#[test]
fn a_dropped_player_reconnects_with_its_token_inside_the_grace_period() {
    let mut h = Harness::new(server_config(4, 100, 1000));
    let (client, player, token) = join(&mut h);

    h.at(10);
    drop(client);
    let events = h.pump_server();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, ServerEvent::Dropped { player: p, .. } if *p == player)),
        "the drop is reported: {events:?}"
    );
    assert!(h.server.is_held(player));
    assert_eq!(h.server.occupied(), 1);

    h.at(60);
    let (mut back, seen) = rejoin(&mut h, token.clone());
    let (again, new_token, _) = welcomed(&seen.clients[0]).expect("reconnected");
    assert_eq!(again, player, "same player number");
    assert_ne!(
        new_token.generation(),
        token.generation(),
        "the token rotates"
    );
    assert!(
        seen.server
            .iter()
            .any(|e| matches!(e, ServerEvent::Reconnected { player: p, .. } if *p == player))
    );
    assert!(
        !seen
            .server
            .iter()
            .any(|e| matches!(e, ServerEvent::Left { .. } | ServerEvent::Joined { .. }))
    );
    assert_eq!(back.player(), Some(player));
    assert_eq!(back.token(), Some(&new_token));

    // Past the original grace deadline the reclaimed slot stays.
    h.at(200);
    let seen = h.pump(&mut [&mut back]);
    assert!(seen.server.is_empty(), "no grace expiry: {:?}", seen.server);
    assert!(h.server.peer_of(player).is_some());

    // The old token was rotated away.
    let (_stale, seen) = rejoin(&mut h, token);
    let reason = refusal(&seen.clients[0]).expect("stale token refused");
    assert!(reason.contains("replaced by a newer one"), "{reason}");
}

#[test]
fn an_expired_or_forged_token_is_refused() {
    let mut h = Harness::new(server_config(4, 50, 100));
    let (mut client, player, first_token) = join(&mut h);

    // At half its lifetime the connected player gets a fresh token.
    h.at(50);
    let seen = h.pump(&mut [&mut client]);
    let refreshed = seen.clients[0]
        .iter()
        .find_map(|e| match e {
            ClientEvent::TokenRefreshed { token } => Some(token.clone()),
            _ => None,
        })
        .expect("token refreshed at half-life");
    assert_eq!(client.token(), Some(&refreshed));

    h.at(90);
    drop(client);
    h.pump_server();
    assert!(h.server.is_held(player));

    // Forged: a flipped MAC bit.
    h.at(95);
    let (_c, seen) = rejoin(&mut h, tampered(&refreshed));
    let reason = refusal(&seen.clients[0]).expect("forged token refused");
    assert!(reason.contains("not issued by this server"), "{reason}");
    assert_eq!(server_refusal(&seen.server), Some(reason));

    // Forged: a genuine-looking token from another server's secret.
    let other = {
        let mut o = Harness::with_secret(server_config(4, 50, 100), ServerSecret::from_seed(8));
        let (_c, _p, t) = join(&mut o);
        t
    };
    let (_c, seen) = rejoin(&mut h, other);
    let reason = refusal(&seen.clients[0]).expect("foreign token refused");
    assert!(reason.contains("not issued by this server"), "{reason}");

    // Expired: the first token's expiry (tick 100) has passed while the slot is still held.
    h.at(100);
    let (_c, seen) = rejoin(&mut h, first_token);
    let reason = refusal(&seen.clients[0]).expect("expired token refused");
    assert!(reason.contains("expired"), "{reason}");
    assert!(
        h.server.is_held(player),
        "a refused rejoin doesn't free the slot"
    );

    // Expired: the grace period ended, so even the newest token no longer works.
    h.at(140);
    let events = h.pump_server();
    assert!(events.contains(&ServerEvent::Left {
        player,
        reason: LeaveReason::GraceExpired
    }));
    let (_c, seen) = rejoin(&mut h, refreshed);
    let reason = refusal(&seen.clients[0]).expect("token after grace refused");
    assert!(reason.contains("grace period ended"), "{reason}");
}

#[test]
fn the_player_cap_is_enforced() {
    let mut h = Harness::new(server_config(2, 100, 1000));
    let (_a, _, _) = join(&mut h);
    let (b, b_player, _) = join(&mut h);

    let mut third = h.fresh_client();
    let seen = h.pump(&mut [&mut third]);
    assert_eq!(
        refusal(&seen.clients[0]).as_deref(),
        Some("server full (2/2)")
    );
    assert_eq!(
        server_refusal(&seen.server).as_deref(),
        Some("server full (2/2)")
    );
    assert_eq!(third.player(), None);

    // A held slot still counts toward the cap.
    h.at(10);
    drop(b);
    h.pump_server();
    let mut fourth = h.fresh_client();
    let seen = h.pump(&mut [&mut fourth]);
    assert_eq!(
        refusal(&seen.clients[0]).as_deref(),
        Some("server full (2/2)")
    );

    // Once the grace period ends the slot is free again.
    h.at(110);
    let events = h.pump_server();
    assert!(events.contains(&ServerEvent::Left {
        player: b_player,
        reason: LeaveReason::GraceExpired
    }));
    let (_e, player, _) = join(&mut h);
    assert_eq!(player, b_player, "the freed slot is reused");
    assert_eq!(h.server.occupied(), 2);
}

// ---- Handshake -------------------------------------------------------------------------------

#[test]
fn a_build_mismatch_is_refused_naming_the_differing_part() {
    let mut h = Harness::new(server_config(4, 100, 1000));

    let mut wrong_protocol = h.client(ClientConfig::new(CONTROL, build_with(2, "code-v1")));
    let seen = h.pump(&mut [&mut wrong_protocol]);
    let reason = refusal(&seen.clients[0]).expect("protocol mismatch refused");
    assert!(reason.contains("protocol"), "{reason}");
    assert!(!reason.contains("content"), "{reason}");

    let mut wrong_content = h.client(ClientConfig::new(CONTROL, build_with(1, "code-v2")));
    let seen = h.pump(&mut [&mut wrong_content]);
    let reason = refusal(&seen.clients[0]).expect("content mismatch refused");
    assert!(reason.contains("content"), "{reason}");
    assert!(!reason.contains("protocol"), "{reason}");

    assert_eq!(h.server.occupied(), 0);
}

#[test]
fn a_refused_peer_gets_the_reason_then_is_disconnected_after_the_linger() {
    let mut config = server_config(4, 100, 1000);
    config.refuse_linger = Ticks::new(5).expect("linger");
    let mut h = Harness::new(config);
    let mut raw = h.raw_client();
    raw.poll();
    raw.send(PeerId(1), CONTROL, Bytes::new()).expect("send");
    assert!(server_refusal(&h.pump_server()).is_some());
    let events = raw.poll();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, TransportEvent::Message { channel, .. } if *channel == CONTROL))
    );
    assert!(!disconnected(&events));

    h.at(4);
    h.pump_server();
    assert!(!disconnected(&raw.poll()), "still lingering");
    h.at(5);
    h.pump_server();
    assert!(disconnected(&raw.poll()), "closed after the linger");
}

#[test]
fn a_peer_that_never_says_hello_is_disconnected() {
    let mut config = server_config(4, 100, 1000);
    config.hello_timeout = Ticks::new(10).expect("timeout");
    let mut h = Harness::new(config);
    let mut raw = h.raw_client();
    h.pump_server();
    h.at(9);
    h.pump_server();
    assert!(!disconnected(&raw.poll()), "inside the hello timeout");
    h.at(10);
    h.pump_server();
    assert!(disconnected(&raw.poll()), "past the hello timeout");
}

// ---- Leave and kick --------------------------------------------------------------------------

#[test]
fn a_graceful_leave_frees_the_slot_at_once() {
    let mut h = Harness::new(server_config(1, 100, 1000));
    let (mut client, player, token) = join(&mut h);
    client.leave().expect("leave");
    let seen = h.pump(&mut [&mut client]);
    assert!(seen.server.contains(&ServerEvent::Left {
        player,
        reason: LeaveReason::Left
    }));
    assert!(
        seen.clients[0]
            .iter()
            .any(|e| matches!(e, ClientEvent::Disconnected { .. }))
    );
    assert_eq!(h.server.occupied(), 0);
    assert!(!h.server.is_held(player));

    // The slot is free for someone else, and the leaver's token no longer works.
    let (_next, next_player, _) = join(&mut h);
    assert_eq!(next_player, player);
    let (_c, seen) = rejoin(&mut h, token);
    assert!(refusal(&seen.clients[0]).is_some());
}

#[test]
fn a_kicked_player_is_disconnected_and_its_slot_freed() {
    let mut h = Harness::new(server_config(2, 100, 1000));
    let (mut client, player, _) = join(&mut h);
    h.server.kick(player, "cheating").expect("kick");
    let seen = h.pump(&mut [&mut client]);
    assert!(seen.clients[0].contains(&ClientEvent::Disconnected {
        reason: DisconnectReason::Remote("cheating".into())
    }));
    assert_eq!(h.server.occupied(), 0);
    assert!(h.server.kick(player, "again").is_err(), "already gone");
    assert!(
        h.server.kick(PlayerId(99), "nobody").is_err(),
        "outside the cap"
    );
}

#[test]
fn a_held_slot_can_be_kicked() {
    let mut h = Harness::new(server_config(2, 100, 1000));
    let (client, player, token) = join(&mut h);
    drop(client);
    h.pump_server();
    assert!(h.server.is_held(player));
    h.server.kick(player, "banned").expect("kick held");
    assert!(!h.server.is_held(player));
    let (_c, seen) = rejoin(&mut h, token);
    assert!(refusal(&seen.clients[0]).is_some());
}

// ---- Reconnect edge cases --------------------------------------------------------------------

#[test]
fn a_reconnect_before_the_drop_is_noticed_takes_the_slot_over() {
    let mut h = Harness::new(server_config(2, 100, 1000));
    let (mut old, player, token) = join(&mut h);
    let (_new, seen) = rejoin(&mut h, token);
    assert_eq!(welcomed(&seen.clients[0]).map(|w| w.0), Some(player));
    assert!(
        seen.server
            .iter()
            .any(|e| matches!(e, ServerEvent::Reconnected { player: p, .. } if *p == player))
    );
    let events = old.poll();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, ClientEvent::Disconnected { .. })),
        "{events:?}"
    );
    assert_eq!(h.server.occupied(), 1);
}

#[test]
fn a_reconnected_player_can_get_a_fresh_snapshot() {
    let mut h = Harness::new(server_config(2, 100, 1000));
    let (client, player, token) = join(&mut h);
    drop(client);
    h.pump_server();
    let (mut back, _) = rejoin(&mut h, token);
    let world = Bytes::from_static(b"world after the reconnect");
    h.server
        .send_snapshot(player, world.clone())
        .expect("snapshot");
    assert_eq!(snapshot(&h.pump(&mut [&mut back]).clients[0]), Some(world));
}

// ---- Snapshots -------------------------------------------------------------------------------

#[test]
fn a_large_snapshot_is_chunked_and_reassembled() {
    let table = channels().with_max_reliable_len(2048).expect("limit");
    let mut h = Harness::with_channels(server_config(2, 100, 1000), table);
    let (mut client, player, _) = join(&mut h);
    let world: Bytes = (0..50_000u32)
        .map(|i| (i % 251) as u8)
        .collect::<Vec<u8>>()
        .into();
    h.server
        .send_snapshot(player, world.clone())
        .expect("snapshot");
    assert_eq!(
        snapshot(&h.pump(&mut [&mut client]).clients[0]),
        Some(world)
    );

    let empty = Bytes::new();
    h.server
        .send_snapshot(player, empty.clone())
        .expect("empty snapshot");
    assert_eq!(
        snapshot(&h.pump(&mut [&mut client]).clients[0]),
        Some(empty)
    );
}

#[test]
fn a_snapshot_over_the_client_limit_ends_the_session() {
    let table = channels().with_max_reliable_len(1024).expect("limit");
    let mut h = Harness::with_channels(server_config(2, 100, 1000), table);
    let mut config = ClientConfig::new(CONTROL, build());
    config.max_snapshot_bytes = 2000;
    let mut client = h.client(config);
    let seen = h.pump(&mut [&mut client]);
    let (player, _, _) = welcomed(&seen.clients[0]).expect("welcomed");
    h.server
        .send_snapshot(player, Bytes::from(vec![7u8; 5000]))
        .expect("snapshot");
    let seen = h.pump(&mut [&mut client]);
    assert!(snapshot(&seen.clients[0]).is_none());
    assert!(
        seen.clients[0].iter().any(|e| matches!(
            e,
            ClientEvent::Disconnected {
                reason: DisconnectReason::Failed(_)
            }
        )),
        "{:?}",
        seen.clients[0]
    );
}

#[test]
fn a_snapshot_needs_a_connected_player() {
    let mut h = Harness::new(server_config(2, 100, 1000));
    assert!(h.server.send_snapshot(PlayerId(0), Bytes::new()).is_err());
    assert!(h.server.send_snapshot(PlayerId(5), Bytes::new()).is_err());
}

// ---- Game messages ---------------------------------------------------------------------------

#[test]
fn game_messages_flow_between_joined_players_and_the_control_channel_is_reserved() {
    let mut h = Harness::new(server_config(2, 100, 1000));
    let mut early = h.fresh_client();
    assert!(
        early.send(GAME, Bytes::from_static(b"x")).is_err(),
        "not joined yet"
    );
    let seen = h.pump(&mut [&mut early]);
    let (player, _, _) = welcomed(&seen.clients[0]).expect("welcomed");

    early.send(GAME, Bytes::from_static(b"move")).expect("send");
    let seen = h.pump(&mut [&mut early]);
    assert!(seen.server.contains(&ServerEvent::Message {
        player,
        channel: GAME,
        bytes: Bytes::from_static(b"move"),
    }));

    h.server
        .send(player, GAME, Bytes::from_static(b"state"))
        .expect("send");
    let seen = h.pump(&mut [&mut early]);
    assert!(seen.clients[0].contains(&ClientEvent::Message {
        channel: GAME,
        bytes: Bytes::from_static(b"state"),
    }));

    assert!(early.send(CONTROL, Bytes::from_static(b"x")).is_err());
    assert!(
        h.server
            .send(player, CONTROL, Bytes::from_static(b"x"))
            .is_err()
    );
}

#[test]
fn game_messages_from_unjoined_peers_are_dropped() {
    let mut h = Harness::new(server_config(2, 100, 1000));
    let mut raw = h.raw_client();
    raw.poll();
    raw.send(PeerId(1), GAME, Bytes::from_static(b"sneaky"))
        .expect("send");
    let events = h.pump_server();
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, ServerEvent::Message { .. })),
        "{events:?}"
    );
}

// ---- Malformed input -------------------------------------------------------------------------

/// A tiny deterministic generator for junk bytes.
fn junk(seed: u64, len: usize) -> Vec<u8> {
    let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 24) as u8
        })
        .collect()
}

fn malformed_messages() -> Vec<Vec<u8>> {
    let mut out = vec![
        vec![],
        vec![1],
        vec![9, 1],
        vec![1, 99],
        vec![1, 1],
        vec![1, 1, 255, 255],
        vec![1, 4, 0],
        vec![1, 2, 0, 0],
        vec![1, 5, 0, 0, 0, 0, 0, 0, 0, 0, 255, 255, 255, 255],
        vec![1, 3, 3, 0, 0xff, 0xfe, 0xfd],
    ];
    out.extend((0..200).map(|seed| junk(seed, (seed as usize * 7) % 120)));
    out.extend((0..50).map(|seed| {
        let mut m = junk(seed + 1000, 60);
        m[0] = 1;
        m[1] = 1 + (seed % 6) as u8;
        m
    }));
    out
}

#[test]
fn malformed_control_messages_are_refused_without_panicking() {
    let mut h = Harness::new(server_config(4, 100, 1000));
    for (i, message) in malformed_messages().into_iter().enumerate() {
        let mut raw = h.raw_client();
        raw.poll();
        raw.send(PeerId(1), CONTROL, Bytes::from(message.clone()))
            .expect("send");
        let events = h.pump_server();
        assert!(
            !events.iter().any(|e| matches!(
                e,
                ServerEvent::Joined { .. } | ServerEvent::Reconnected { .. }
            )),
            "message {i} ({message:?}) must not admit anyone: {events:?}"
        );
    }
    assert_eq!(h.server.occupied(), 0);

    // Empty input names the problem.
    let mut raw = h.raw_client();
    raw.poll();
    raw.send(PeerId(1), CONTROL, Bytes::new()).expect("send");
    let reason = server_refusal(&h.pump_server()).expect("refused");
    assert!(reason.contains("malformed"), "{reason}");

    // An unknown version is named as such.
    let mut raw = h.raw_client();
    raw.poll();
    raw.send(PeerId(1), CONTROL, Bytes::from_static(&[9, 1]))
        .expect("send");
    let reason = server_refusal(&h.pump_server()).expect("refused");
    assert!(reason.contains("version 9"), "{reason}");
}

#[test]
fn a_joined_player_sending_junk_on_control_is_removed() {
    let mut h = Harness::new(server_config(4, 100, 1000));
    let mut raw = h.raw_client();
    raw.poll();
    raw.send(PeerId(1), CONTROL, hello_bytes(&build()))
        .expect("send");
    let events = h.pump_server();
    let player = joined(&events).first().copied().expect("raw hello joins");
    assert_eq!(h.server.occupied(), 1);

    // A second hello from a joined player is a protocol violation.
    raw.send(PeerId(1), CONTROL, hello_bytes(&build()))
        .expect("send");
    let events = h.pump_server();
    assert!(
        events.iter().any(|e| matches!(
            e,
            ServerEvent::Left { player: p, reason: LeaveReason::Kicked(_) } if *p == player
        )),
        "{events:?}"
    );
    assert_eq!(h.server.occupied(), 0, "a kicked slot isn't held");
    assert!(disconnected(&raw.poll()));

    let mut raw = h.raw_client();
    raw.poll();
    raw.send(PeerId(1), CONTROL, hello_bytes(&build()))
        .expect("send");
    let player = joined(&h.pump_server()).first().copied().expect("joins");
    raw.send(PeerId(1), CONTROL, Bytes::from(junk(5, 40)))
        .expect("send");
    let events = h.pump_server();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, ServerEvent::Left { player: p, .. } if *p == player))
    );
}

#[test]
fn malformed_server_messages_end_the_client_session_without_panicking() {
    for (i, message) in malformed_messages().into_iter().enumerate() {
        let (client_side, mut server_side) = MemoryTransport::pair(channels());
        let mut client =
            SessionClient::new(client_side, ClientConfig::new(CONTROL, build())).expect("client");
        client.poll();
        server_side.poll();
        server_side
            .send(PeerId(1), CONTROL, Bytes::from(message.clone()))
            .expect("send");
        let events = client.poll();
        assert!(
            welcomed(&events).is_none() && snapshot(&events).is_none(),
            "message {i} ({message:?}): {events:?}"
        );
        assert_eq!(client.player(), None);
    }
}

// ---- Validation ------------------------------------------------------------------------------

#[test]
fn settings_are_validated() {
    assert!(PlayerCap::new(0).is_err());
    assert!(PlayerCap::new(1025).is_err());
    assert!(PlayerCap::new(1).is_ok());
    assert!(PlayerCap::new(1024).is_ok());
    assert!(Ticks::new(0).is_err());
    assert!(Ticks::new(concordia_net::session::MAX_TICKS + 1).is_err());

    let (_hub, transport) = MemoryHub::new(channels());
    let short_tokens = server_config(4, 100, 150);
    assert!(SessionServer::new(transport, short_tokens, ServerSecret::from_seed(1)).is_err());

    let (_hub, transport) = MemoryHub::new(channels());
    let mut unreliable = server_config(4, 100, 1000);
    unreliable.control = DATAGRAMS;
    assert!(SessionServer::new(transport, unreliable, ServerSecret::from_seed(1)).is_err());

    let (_hub, transport) = MemoryHub::new(channels());
    let mut missing = server_config(4, 100, 1000);
    missing.control = ChannelId(9);
    assert!(SessionServer::new(transport, missing, ServerSecret::from_seed(1)).is_err());

    let (_hub, transport) = MemoryHub::new(channels());
    assert!(SessionClient::new(transport, ClientConfig::new(DATAGRAMS, build())).is_err());

    let (_hub, transport) = MemoryHub::new(channels());
    let mut zero = ClientConfig::new(CONTROL, build());
    zero.max_snapshot_bytes = 0;
    assert!(SessionClient::new(transport, zero).is_err());

    let small = channels().with_max_reliable_len(100).expect("limit");
    let (_hub, transport) = MemoryHub::new(small);
    assert!(
        SessionServer::new(
            transport,
            server_config(4, 100, 1000),
            ServerSecret::from_seed(1)
        )
        .is_err(),
        "the control channel must fit the largest control message"
    );
}

#[test]
fn the_clock_must_not_go_backwards() {
    let mut h = Harness::new(server_config(4, 100, 1000));
    h.server.poll(Tick(10)).expect("forward");
    assert!(h.server.poll(Tick(9)).is_err());
    assert!(h.server.poll(Tick(10)).is_ok());
}

#[test]
fn tokens_round_trip_and_reject_the_wrong_length() {
    let mut h = Harness::new(server_config(4, 100, 1000));
    let (_c, player, token) = join(&mut h);
    let bytes = token.to_bytes();
    assert_eq!(bytes.len(), TOKEN_LEN);
    let back = SessionToken::from_bytes(&bytes).expect("round trip");
    assert_eq!(back, token);
    assert_eq!(back.player(), player);
    assert!(SessionToken::from_bytes(&bytes[..TOKEN_LEN - 1]).is_err());
    assert!(SessionToken::from_bytes(&[]).is_err());
    assert!(!format!("{token:?}").contains("mac"), "Debug hides the MAC");
}

#[test]
fn seeded_secrets_are_deterministic_and_os_secrets_differ() {
    let issue = |secret: ServerSecret| {
        let (hub, transport) = MemoryHub::new(channels());
        let server =
            SessionServer::new(transport, server_config(2, 100, 1000), secret).expect("server");
        let mut h = Harness {
            hub,
            server,
            now: Tick(0),
        };
        join(&mut h).2
    };
    assert_eq!(
        issue(ServerSecret::from_seed(3)),
        issue(ServerSecret::from_seed(3))
    );
    assert_ne!(
        issue(ServerSecret::from_seed(3)),
        issue(ServerSecret::from_seed(4))
    );
    let a = ServerSecret::from_os_entropy().expect("entropy");
    let b = ServerSecret::from_os_entropy().expect("entropy");
    assert_ne!(issue(a), issue(b));
    assert_eq!(
        format!("{:?}", ServerSecret::from_seed(1)),
        "ServerSecret(..)"
    );
}
