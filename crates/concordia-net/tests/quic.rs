//! The QUIC transport (M22 22.1a): delivery, datagrams, timeouts, encryption and validation.
//!
//! Every test binds to 127.0.0.1:0 and waits with deadlines, never fixed long sleeps. A small
//! UDP relay sits between client and server where a test needs to see, drop or silence packets.

use std::collections::HashSet;
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use bytes::Bytes;
use concordia_net::quic::{CertificatePin, QuicConfig, QuicTransport};
use concordia_net::{
    ChannelId, ChannelTable, Delivery, DisconnectReason, MAX_REASON_LEN, MAX_UNRELIABLE_LEN,
    NetError, PeerId, Transport, TransportEvent,
};

const RELIABLE_A: ChannelId = ChannelId(0);
const RELIABLE_B: ChannelId = ChannelId(1);
const UNRELIABLE: ChannelId = ChannelId(2);
/// The client always knows its server as the first peer it dialed.
const SERVER: PeerId = PeerId(1);
/// The longest any wait in this file may take.
const DEADLINE: Duration = Duration::from_secs(15);
/// How long to keep polling for stragglers after the last message arrived.
const QUIET: Duration = Duration::from_millis(500);

fn localhost() -> SocketAddr {
    "127.0.0.1:0".parse().expect("valid address")
}

fn table() -> ChannelTable {
    ChannelTable::new([
        (RELIABLE_A, Delivery::ReliableOrdered),
        (RELIABLE_B, Delivery::ReliableOrdered),
        (UNRELIABLE, Delivery::Unreliable),
    ])
    .expect("valid table")
}

/// Short heartbeats and timeouts so the timeout tests stay quick.
fn fast_config() -> QuicConfig {
    QuicConfig::builder(table())
        .keep_alive(Duration::from_millis(100))
        .idle_timeout(Duration::from_millis(600))
        .build()
        .expect("valid config")
}

/// Polls until `done` holds for the events gathered so far; panics at the deadline.
fn poll_until(
    transport: &mut dyn Transport,
    what: &str,
    done: impl Fn(&[TransportEvent]) -> bool,
) -> Vec<TransportEvent> {
    let start = Instant::now();
    let mut events = Vec::new();
    while start.elapsed() < DEADLINE {
        events.extend(transport.poll());
        if done(&events) {
            return events;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("timed out waiting for {what}; got {events:?}");
}

/// Polls until nothing new has arrived for [`QUIET`], or the deadline passes.
fn poll_until_quiet(transport: &mut dyn Transport) -> Vec<TransportEvent> {
    let start = Instant::now();
    let mut last = Instant::now();
    let mut events = Vec::new();
    while start.elapsed() < DEADLINE && last.elapsed() < QUIET {
        let batch = transport.poll();
        if !batch.is_empty() {
            last = Instant::now();
        }
        events.extend(batch);
        std::thread::sleep(Duration::from_millis(2));
    }
    events
}

fn connected(events: &[TransportEvent]) -> Option<PeerId> {
    events.iter().find_map(|e| match e {
        TransportEvent::Connected { peer } => Some(*peer),
        _ => None,
    })
}

fn disconnected(events: &[TransportEvent], who: PeerId) -> Option<DisconnectReason> {
    events.iter().find_map(|e| match e {
        TransportEvent::Disconnected { peer, reason } if *peer == who => Some(reason.clone()),
        _ => None,
    })
}

fn messages(events: &[TransportEvent], on: ChannelId) -> Vec<Bytes> {
    events
        .iter()
        .filter_map(|e| match e {
            TransportEvent::Message { channel, bytes, .. } if *channel == on => Some(bytes.clone()),
            _ => None,
        })
        .collect()
}

/// Waits for both sides to see the connection; returns the server's id for the client.
fn wait_connected(server: &mut QuicTransport, client: &mut QuicTransport) -> PeerId {
    let events = poll_until(client, "the client to connect", |e| connected(e).is_some());
    assert_eq!(connected(&events), Some(SERVER));
    let events = poll_until(server, "the server to accept", |e| connected(e).is_some());
    connected(&events).expect("connected")
}

/// A server and a client connected directly.
fn connect_direct(config: &QuicConfig) -> (QuicTransport, QuicTransport, PeerId) {
    let (mut server, pin) = QuicTransport::server(config, localhost()).expect("server");
    let addr = server.local_addr().expect("server address");
    let mut client = QuicTransport::client(config, addr, pin).expect("client");
    let peer = wait_connected(&mut server, &mut client);
    (server, client, peer)
}

/// A server and a client connected through a [`Relay`].
fn connect_relayed(config: &QuicConfig) -> (QuicTransport, QuicTransport, PeerId, Relay) {
    let (mut server, pin) = QuicTransport::server(config, localhost()).expect("server");
    let relay = Relay::start(server.local_addr().expect("server address"));
    let mut client = QuicTransport::client(config, relay.addr, pin).expect("client");
    let peer = wait_connected(&mut server, &mut client);
    (server, client, peer, relay)
}

/// A UDP relay between one client and a server: it records every byte, can drop every n-th
/// client-to-server packet, and can go silent (forward nothing either way).
struct Relay {
    addr: SocketAddr,
    silent: Arc<AtomicBool>,
    drop_every: Arc<AtomicUsize>,
    captured: Arc<Mutex<Vec<u8>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

/// What the relay thread shares with the test.
#[derive(Clone)]
struct RelayState {
    silent: Arc<AtomicBool>,
    drop_every: Arc<AtomicUsize>,
    captured: Arc<Mutex<Vec<u8>>>,
    stop: Arc<AtomicBool>,
}

impl Relay {
    fn start(server: SocketAddr) -> Self {
        let socket = UdpSocket::bind(localhost()).expect("relay socket");
        socket
            .set_read_timeout(Some(Duration::from_millis(10)))
            .expect("read timeout");
        let addr = socket.local_addr().expect("relay address");
        let state = RelayState {
            silent: Arc::default(),
            drop_every: Arc::default(),
            captured: Arc::default(),
            stop: Arc::default(),
        };
        let shared = state.clone();
        let thread = std::thread::spawn(move || relay_loop(&socket, server, &shared));
        Self {
            addr,
            silent: state.silent,
            drop_every: state.drop_every,
            captured: state.captured,
            stop: state.stop,
            thread: Some(thread),
        }
    }

    fn go_silent(&self) {
        self.silent.store(true, Ordering::SeqCst);
    }

    fn drop_every(&self, n: usize) {
        self.drop_every.store(n, Ordering::SeqCst);
    }

    fn captured(&self) -> Vec<u8> {
        self.captured.lock().expect("capture lock").clone()
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Forwards packets until stopped; the client is whoever last sent from a non-server address.
fn relay_loop(socket: &UdpSocket, server: SocketAddr, state: &RelayState) {
    let mut buf = vec![0u8; 65_536];
    let mut client = None;
    let mut upstream = 0usize;
    while !state.stop.load(Ordering::SeqCst) {
        let Ok((len, from)) = socket.recv_from(&mut buf) else {
            continue;
        };
        if state.silent.load(Ordering::SeqCst) {
            continue;
        }
        let packet = &buf[..len];
        state
            .captured
            .lock()
            .expect("capture lock")
            .extend_from_slice(packet);
        if from == server {
            if let Some(client) = client {
                let _ = socket.send_to(packet, client);
            }
            continue;
        }
        client = Some(from);
        upstream += 1;
        let every = state.drop_every.load(Ordering::SeqCst);
        if every == 0 || !upstream.is_multiple_of(every) {
            let _ = socket.send_to(packet, server);
        }
    }
}

/// A recognisable payload for message `index`, so corruption is detectable.
fn pattern(index: u32, len: usize) -> Bytes {
    let mut bytes = index.to_be_bytes().to_vec();
    bytes.extend((0..len).map(|j| (index as usize * 31 + j * 7) as u8));
    Bytes::from(bytes)
}

/// The index of a payload made by [`pattern`], or `None` if it was corrupted.
fn unpattern(bytes: &[u8], len: usize) -> Option<u32> {
    let index = u32::from_be_bytes(bytes.get(..4)?.try_into().ok()?);
    (pattern(index, len) == bytes).then_some(index)
}

#[test]
fn channels_deliver_reliable_in_order() {
    let config = QuicConfig::builder(table()).build().expect("config");
    let (mut server, mut client, peer) = connect_direct(&config);
    const COUNT: u32 = 300;
    for i in 0..COUNT {
        let len = [8usize, 1_000, 20_000][i as usize % 3];
        client
            .send(SERVER, RELIABLE_A, pattern(i, len))
            .expect("send A");
        client
            .send(SERVER, RELIABLE_B, pattern(COUNT - i, 16))
            .expect("send B");
    }
    let events = poll_until(&mut server, "every reliable message", |e| {
        messages(e, RELIABLE_A).len() == COUNT as usize
            && messages(e, RELIABLE_B).len() == COUNT as usize
    });
    let a: Vec<u32> = messages(&events, RELIABLE_A)
        .iter()
        .enumerate()
        .map(|(i, m)| unpattern(m, [8usize, 1_000, 20_000][i % 3]).expect("intact"))
        .collect();
    assert_eq!(a, (0..COUNT).collect::<Vec<_>>());
    let b: Vec<u32> = messages(&events, RELIABLE_B)
        .iter()
        .map(|m| unpattern(m, 16).expect("intact"))
        .collect();
    assert_eq!(b, (1..=COUNT).rev().collect::<Vec<_>>());
    assert!(events.iter().all(|e| match e {
        TransportEvent::Message { peer: from, .. } => *from == peer,
        _ => true,
    }));
}

#[test]
fn a_large_reliable_message_arrives_intact_in_both_directions() {
    let config = QuicConfig::builder(table()).build().expect("config");
    let (mut server, mut client, peer) = connect_direct(&config);
    let big = pattern(7, 512 * 1024);
    client
        .send(SERVER, RELIABLE_A, big.clone())
        .expect("client send");
    server
        .send(peer, RELIABLE_B, big.clone())
        .expect("server send");
    let at_server = poll_until(&mut server, "the big message", |e| {
        !messages(e, RELIABLE_A).is_empty()
    });
    assert_eq!(messages(&at_server, RELIABLE_A), vec![big.clone()]);
    let at_client = poll_until(&mut client, "the big reply", |e| {
        !messages(e, RELIABLE_B).is_empty()
    });
    assert_eq!(messages(&at_client, RELIABLE_B), vec![big]);
}

#[test]
fn reliable_messages_survive_a_lossy_link() {
    let config = QuicConfig::builder(table()).build().expect("config");
    let (mut server, mut client, _peer, relay) = connect_relayed(&config);
    relay.drop_every(4);
    const COUNT: u32 = 200;
    for i in 0..COUNT {
        client
            .send(SERVER, RELIABLE_A, pattern(i, 500))
            .expect("send");
    }
    let events = poll_until(&mut server, "every message over the lossy link", |e| {
        messages(e, RELIABLE_A).len() == COUNT as usize
    });
    let got: Vec<u32> = messages(&events, RELIABLE_A)
        .iter()
        .map(|m| unpattern(m, 500).expect("intact"))
        .collect();
    assert_eq!(got, (0..COUNT).collect::<Vec<_>>());
}

#[test]
fn datagrams_may_drop_but_never_corrupt() {
    let config = QuicConfig::builder(table()).build().expect("config");
    let (mut server, mut client, _peer, relay) = connect_relayed(&config);
    relay.drop_every(3);
    const COUNT: u32 = 300;
    const LEN: usize = 900;
    for i in 0..COUNT {
        client
            .send(SERVER, UNRELIABLE, pattern(i, LEN))
            .expect("send datagram");
    }
    client
        .send(SERVER, RELIABLE_A, Bytes::from_static(b"done"))
        .expect("send done");
    let mut events = poll_until(&mut server, "the end marker", |e| {
        !messages(e, RELIABLE_A).is_empty()
    });
    events.extend(poll_until_quiet(&mut server));
    let datagrams = messages(&events, UNRELIABLE);
    let mut seen = HashSet::new();
    for datagram in &datagrams {
        let index = unpattern(datagram, LEN).expect("a datagram arrived corrupted");
        assert!(index < COUNT, "an index that was never sent: {index}");
        assert!(seen.insert(index), "datagram {index} arrived twice");
    }
    assert!(!datagrams.is_empty(), "no datagram got through");
    assert!(
        datagrams.len() < COUNT as usize,
        "dropped packets must not be retransmitted as datagrams"
    );
}

#[test]
fn a_silent_peer_times_out() {
    let config = fast_config();
    let (mut server, mut client, peer, relay) = connect_relayed(&config);
    relay.go_silent();
    let at_client = poll_until(&mut client, "the client to time out", |e| {
        disconnected(e, SERVER).is_some()
    });
    assert_eq!(
        disconnected(&at_client, SERVER),
        Some(DisconnectReason::TimedOut)
    );
    let at_server = poll_until(&mut server, "the server to time out", |e| {
        disconnected(e, peer).is_some()
    });
    assert_eq!(
        disconnected(&at_server, peer),
        Some(DisconnectReason::TimedOut)
    );
    assert!(server.peers().is_empty());
    assert!(client.peers().is_empty());
}

#[test]
fn dialing_an_address_that_never_answers_times_out() {
    let silent = UdpSocket::bind(localhost()).expect("silent socket");
    let addr = silent.local_addr().expect("silent address");
    let pin = CertificatePin::from_der(vec![0x30, 0x00]).expect("pin");
    let mut client = QuicTransport::client(&fast_config(), addr, pin).expect("client");
    let events = poll_until(&mut client, "the dial to time out", |e| {
        disconnected(e, SERVER).is_some()
    });
    assert_eq!(
        disconnected(&events, SERVER),
        Some(DisconnectReason::TimedOut)
    );
    assert!(connected(&events).is_none());
    drop(silent);
}

#[test]
fn heartbeats_keep_an_idle_connection_alive() {
    let config = fast_config();
    let (mut server, mut client, peer) = connect_direct(&config);
    let idle = Instant::now();
    let mut events = Vec::new();
    while idle.elapsed() < config.idle_timeout() * 3 {
        events.extend(server.poll());
        events.extend(client.poll());
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(events.is_empty(), "an idle connection changed: {events:?}");
    assert_eq!(server.peers(), vec![peer]);
    assert_eq!(client.peers(), vec![SERVER]);
}

#[test]
fn traffic_is_encrypted() {
    let config = QuicConfig::builder(table()).build().expect("config");
    let (mut server, mut client, _peer, relay) = connect_relayed(&config);
    let marker: Vec<u8> = b"CONCORDIA-PLAINTEXT-MARKER:".repeat(20);
    let reliable = Bytes::from(marker.clone());
    let datagram = Bytes::from(marker[..MAX_UNRELIABLE_LEN.min(marker.len())].to_vec());
    client
        .send(SERVER, RELIABLE_A, reliable.clone())
        .expect("send reliable");
    client
        .send(SERVER, UNRELIABLE, datagram.clone())
        .expect("send datagram");
    let events = poll_until(&mut server, "the marked messages", |e| {
        !messages(e, RELIABLE_A).is_empty() && !messages(e, UNRELIABLE).is_empty()
    });
    assert_eq!(messages(&events, RELIABLE_A), vec![reliable]);
    assert_eq!(messages(&events, UNRELIABLE), vec![datagram]);
    let wire = relay.captured();
    assert!(wire.len() > marker.len(), "the relay saw the traffic");
    let needle = b"CONCORDIA-PLAINTEXT";
    assert!(
        !wire.windows(needle.len()).any(|w| w == needle),
        "plaintext appeared on the wire"
    );
}

#[test]
fn a_client_with_the_wrong_pin_is_refused() {
    let config = QuicConfig::builder(table()).build().expect("config");
    let (mut server, _pin) = QuicTransport::server(&config, localhost()).expect("server");
    let (_other, wrong_pin) = QuicTransport::server(&config, localhost()).expect("other");
    let addr = server.local_addr().expect("address");
    let mut client = QuicTransport::client(&config, addr, wrong_pin).expect("client");
    let events = poll_until(&mut client, "the handshake to fail", |e| {
        disconnected(e, SERVER).is_some()
    });
    assert!(
        matches!(
            disconnected(&events, SERVER),
            Some(DisconnectReason::Failed(_))
        ),
        "{events:?}"
    );
    assert!(connected(&events).is_none());
    let at_server = poll_until_quiet(&mut server);
    assert!(connected(&at_server).is_none(), "{at_server:?}");
}

#[test]
fn every_server_has_its_own_certificate() {
    let config = QuicConfig::builder(table()).build().expect("config");
    let (_a, pin_a) = QuicTransport::server(&config, localhost()).expect("server a");
    let (_b, pin_b) = QuicTransport::server(&config, localhost()).expect("server b");
    assert_ne!(pin_a, pin_b);
    assert_ne!(pin_a.fingerprint(), pin_b.fingerprint());
    let copy = CertificatePin::from_der(pin_a.der().to_vec()).expect("re-pin");
    assert_eq!(copy, pin_a);
    assert_eq!(copy.fingerprint(), pin_a.fingerprint());
}

#[test]
fn a_disconnect_reports_local_here_and_the_reason_there() {
    let config = QuicConfig::builder(table()).build().expect("config");
    let (mut server, mut client, peer) = connect_direct(&config);
    server.disconnect(peer, "server full").expect("disconnect");
    assert_eq!(
        disconnected(&server.poll(), peer),
        Some(DisconnectReason::Local)
    );
    let events = poll_until(&mut client, "the client to hear", |e| {
        disconnected(e, SERVER).is_some()
    });
    assert_eq!(
        disconnected(&events, SERVER),
        Some(DisconnectReason::Remote("server full".into()))
    );
    assert!(matches!(
        server.send(peer, RELIABLE_A, Bytes::from_static(b"late")),
        Err(NetError::UnknownPeer(p)) if p == peer
    ));
    assert!(matches!(
        server.disconnect(peer, "again"),
        Err(NetError::UnknownPeer(_))
    ));
    let later = poll_until_quiet(&mut server);
    assert!(
        disconnected(&later, peer).is_none(),
        "reported twice: {later:?}"
    );
}

#[test]
fn peer_ids_increase_and_are_never_reused() {
    let config = QuicConfig::builder(table()).build().expect("config");
    let (mut server, pin) = QuicTransport::server(&config, localhost()).expect("server");
    let addr = server.local_addr().expect("address");
    let mut ids = Vec::new();
    for _ in 0..3 {
        let mut client = QuicTransport::client(&config, addr, pin.clone()).expect("client");
        let peer = wait_connected(&mut server, &mut client);
        ids.push(peer);
        server.disconnect(peer, "next").expect("disconnect");
        poll_until(&mut client, "the client to leave", |e| {
            disconnected(e, SERVER).is_some()
        });
    }
    assert!(ids.windows(2).all(|w| w[0] < w[1]), "{ids:?}");
}

#[test]
fn oversized_and_unknown_sends_are_refused() {
    let channels = table().with_max_reliable_len(4096).expect("cap");
    let config = QuicConfig::builder(channels).build().expect("config");
    let (mut server, _pin) = QuicTransport::server(&config, localhost()).expect("server");
    let nobody = PeerId(99);
    assert!(matches!(
        server.send(nobody, UNRELIABLE, Bytes::from(vec![0; MAX_UNRELIABLE_LEN + 1])),
        Err(NetError::TooLarge { channel, len, max })
            if channel == UNRELIABLE && len == MAX_UNRELIABLE_LEN + 1 && max == MAX_UNRELIABLE_LEN
    ));
    assert!(matches!(
        server.send(nobody, RELIABLE_A, Bytes::from(vec![0; 4097])),
        Err(NetError::TooLarge { max: 4096, .. })
    ));
    assert!(matches!(
        server.send(nobody, ChannelId(9), Bytes::from_static(b"x")),
        Err(NetError::UnknownChannel(ChannelId(9)))
    ));
    assert!(matches!(
        server.send(nobody, RELIABLE_A, Bytes::from_static(b"x")),
        Err(NetError::UnknownPeer(p)) if p == nobody
    ));
    assert!(matches!(
        server.disconnect(nobody, &"x".repeat(MAX_REASON_LEN + 1)),
        Err(NetError::Invalid(_))
    ));
    assert!(matches!(
        server.disconnect(nobody, "bye"),
        Err(NetError::UnknownPeer(_))
    ));
    assert_eq!(server.delivery(UNRELIABLE), Some(Delivery::Unreliable));
    assert_eq!(server.delivery(ChannelId(9)), None);
    assert_eq!(server.max_message_len(RELIABLE_A), Some(4096));
    assert_eq!(server.max_message_len(UNRELIABLE), Some(MAX_UNRELIABLE_LEN));
    assert!(server.poll().is_empty());
}

#[test]
fn settings_out_of_range_are_rejected() {
    let build = |keep: u64, idle: u64| {
        QuicConfig::builder(table())
            .keep_alive(Duration::from_millis(keep))
            .idle_timeout(Duration::from_millis(idle))
            .build()
    };
    assert!(matches!(build(10, 1_000), Err(NetError::Invalid(_))));
    assert!(matches!(build(61_000, 600_000), Err(NetError::Invalid(_))));
    assert!(matches!(build(50, 100), Err(NetError::Invalid(_))));
    assert!(matches!(build(1_000, 601_000), Err(NetError::Invalid(_))));
    assert!(matches!(build(1_000, 1_500), Err(NetError::Invalid(_))));
    assert!(build(100, 200).is_ok());
    let defaults = QuicConfig::builder(table()).build().expect("defaults");
    assert!(defaults.keep_alive() * 2 <= defaults.idle_timeout());
}

#[test]
fn channel_tables_are_validated() {
    assert!(matches!(ChannelTable::new([]), Err(NetError::Invalid(_))));
    let twice = [
        (RELIABLE_A, Delivery::ReliableOrdered),
        (RELIABLE_A, Delivery::Unreliable),
    ];
    assert!(matches!(
        ChannelTable::new(twice),
        Err(NetError::Invalid(_))
    ));
    assert!(matches!(
        table().with_max_reliable_len(0),
        Err(NetError::Invalid(_))
    ));
    assert!(matches!(
        table().with_max_unreliable_len(MAX_UNRELIABLE_LEN + 1),
        Err(NetError::Invalid(_))
    ));
    assert!(matches!(
        table().with_max_unreliable_len(0),
        Err(NetError::Invalid(_))
    ));
    assert_eq!(table().reliable_count(), 2);
}

#[test]
fn a_client_needs_a_dialable_address_and_a_real_pin() {
    let config = QuicConfig::builder(table()).build().expect("config");
    let pin = CertificatePin::from_der(vec![1, 2, 3]).expect("pin");
    let unspecified: SocketAddr = "0.0.0.0:4433".parse().expect("address");
    let no_port: SocketAddr = "127.0.0.1:0".parse().expect("address");
    assert!(matches!(
        QuicTransport::client(&config, unspecified, pin.clone()),
        Err(NetError::Invalid(_))
    ));
    assert!(matches!(
        QuicTransport::client(&config, no_port, pin),
        Err(NetError::Invalid(_))
    ));
    assert!(matches!(
        CertificatePin::from_der(Vec::new()),
        Err(NetError::Invalid(_))
    ));
    assert!(matches!(
        CertificatePin::from_der(vec![0; 64 * 1024 + 1]),
        Err(NetError::Invalid(_))
    ));
}
