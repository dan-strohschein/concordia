//! Link simulator tests (M22 22.1c): seeded repeatability, statistics that match the settings,
//! reliable channels untouched by loss, bandwidth delays, event ordering and input validation.

use std::time::Duration;

use bytes::Bytes;
use concordia_net::link::{
    LinkSettings, LinkSimulator, LinkStats, MAX_LINK_DELAY, PeerLink, Probability,
};
use concordia_net::memory::MemoryTransport;
use concordia_net::{
    ChannelId, ChannelTable, Delivery, NetError, PeerId, Transport, TransportEvent,
};

const RELIABLE: ChannelId = ChannelId(0);
const UNRELIABLE: ChannelId = ChannelId(1);
/// Each side of a memory pair sees the other as this peer.
const PEER: PeerId = PeerId(1);
const TICK: Duration = Duration::from_millis(1);

fn channels() -> ChannelTable {
    ChannelTable::new([
        (RELIABLE, Delivery::ReliableOrdered),
        (UNRELIABLE, Delivery::Unreliable),
    ])
    .expect("valid channel table")
}

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn prob(p: f64) -> Probability {
    Probability::new(p).expect("valid probability")
}

/// A memory pair: `a` wrapped in a simulator with `link`, `b` plain; both have seen `Connected`.
fn wrapped_pair(seed: u64, link: PeerLink) -> (LinkSimulator<MemoryTransport>, MemoryTransport) {
    let (a, mut b) = MemoryTransport::pair(channels());
    let mut sim = LinkSimulator::with_link(a, seed, link).expect("valid link");
    sim.poll_at(Duration::ZERO).expect("clock at zero");
    assert!(b.poll().contains(&TransportEvent::Connected { peer: PEER }));
    (sim, b)
}

/// An outgoing-only link from `a` to `b`.
fn outgoing(settings: LinkSettings) -> PeerLink {
    PeerLink {
        outgoing: settings,
        incoming: LinkSettings::perfect(),
    }
}

fn payload(n: u32) -> Bytes {
    Bytes::copy_from_slice(&n.to_le_bytes())
}

fn number(bytes: &Bytes) -> u32 {
    u32::from_le_bytes(bytes[..4].try_into().expect("4-byte payload"))
}

/// The messages in `events` as `(channel, number)`.
fn messages(events: &[TransportEvent]) -> Vec<(ChannelId, u32)> {
    events
        .iter()
        .filter_map(|event| match event {
            TransportEvent::Message { channel, bytes, .. } => Some((*channel, number(bytes))),
            _ => None,
        })
        .collect()
}

/// Sends `count` numbered messages on both channels, one pair per tick, and records what `b`
/// receives each tick as `(tick, channel, number)` until everything has landed.
fn exchange(
    sim: &mut LinkSimulator<MemoryTransport>,
    b: &mut MemoryTransport,
    count: u32,
    channel_list: &[ChannelId],
) -> Vec<(u64, ChannelId, u32)> {
    let mut received = Vec::new();
    let quiet_after = u64::from(count) + 2 * MAX_LINK_DELAY.as_millis() as u64;
    for tick in 0..quiet_after {
        sim.poll_at(TICK * tick as u32)
            .expect("clock moves forward");
        if tick < u64::from(count) {
            for &channel in channel_list {
                sim.send(PEER, channel, payload(tick as u32))
                    .expect("valid send");
            }
        }
        for (channel, n) in messages(&b.poll()) {
            received.push((tick, channel, n));
        }
        if tick >= u64::from(count) && sim.pending_outgoing() == 0 {
            break;
        }
    }
    received
}

fn rough_link() -> LinkSettings {
    LinkSettings {
        latency: ms(40),
        jitter: ms(15),
        loss: prob(0.2),
        duplication: prob(0.1),
        reordering: prob(0.1),
        bandwidth_bytes_per_sec: 50_000,
    }
}

/// One full run on a rough link in both directions, through an echo, recorded per tick.
fn rough_run(seed: u64) -> (Vec<(u64, TransportEvent)>, LinkStats) {
    let (a, mut b) = MemoryTransport::pair(channels());
    let mut sim =
        LinkSimulator::with_link(a, seed, PeerLink::symmetric(rough_link())).expect("valid link");
    let mut log = Vec::new();
    sim.poll_at(Duration::ZERO).expect("clock at zero");
    b.poll();
    for tick in 0..1_500u32 {
        let now = TICK * tick;
        for event in sim.poll_at(now).expect("clock moves forward") {
            log.push((u64::from(tick), event));
        }
        if tick < 1_000 {
            sim.send(PEER, RELIABLE, payload(tick)).expect("valid send");
            sim.send(PEER, UNRELIABLE, payload(tick))
                .expect("valid send");
        }
        for event in b.poll() {
            if let TransportEvent::Message { channel, bytes, .. } = event {
                b.send(PEER, channel, bytes).expect("echo");
            }
        }
    }
    (log, sim.stats())
}

#[test]
fn same_seed_same_link_behaviour() {
    let (first, first_stats) = rough_run(42);
    let (second, second_stats) = rough_run(42);
    assert!(!first.is_empty());
    assert_eq!(
        first, second,
        "the same seed must give the same events at the same ticks"
    );
    assert_eq!(first_stats, second_stats);

    let (other, other_stats) = rough_run(43);
    assert_ne!(first, other, "a different seed should give a different run");
    assert_ne!(first_stats, other_stats);
}

#[test]
fn loss_and_latency_match_their_settings_statistically() {
    const SAMPLES: u32 = 5_000;
    let settings = LinkSettings {
        latency: ms(50),
        jitter: ms(10),
        loss: prob(0.2),
        ..LinkSettings::perfect()
    };
    let (mut sim, mut b) = wrapped_pair(7, outgoing(settings));
    let received = exchange(&mut sim, &mut b, SAMPLES, &[UNRELIABLE]);

    let loss = 1.0 - received.len() as f64 / f64::from(SAMPLES);
    assert!(
        (0.17..=0.23).contains(&loss),
        "loss {loss} should be near 0.2"
    );
    assert_eq!(
        sim.stats().outgoing.dropped,
        u64::from(SAMPLES) - received.len() as u64
    );

    let latencies: Vec<u64> = received
        .iter()
        .map(|(tick, _, n)| tick - u64::from(*n))
        .collect();
    let (min, max) = (latencies.iter().min(), latencies.iter().max());
    assert!(
        min.is_some_and(|&m| m >= 40),
        "latency below 50 - 10 ms: {min:?}"
    );
    assert!(
        max.is_some_and(|&m| m <= 61),
        "latency above 50 + 10 ms (+1 tick): {max:?}"
    );
    let mean = latencies.iter().sum::<u64>() as f64 / latencies.len() as f64;
    assert!(
        (49.0..=52.0).contains(&mean),
        "mean latency {mean} should be near 50 ms"
    );
    let spread = latencies
        .iter()
        .filter(|&&l| !(45..=56).contains(&l))
        .count();
    assert!(
        spread > latencies.len() / 10,
        "jitter should spread latencies"
    );
}

#[test]
fn reliable_channels_never_lose_duplicate_or_reorder() {
    const COUNT: u32 = 2_000;
    let brutal = LinkSettings {
        latency: ms(20),
        jitter: ms(20),
        loss: prob(0.9),
        duplication: prob(0.9),
        reordering: prob(0.9),
        bandwidth_bytes_per_sec: 0,
    };
    let (mut sim, mut b) = wrapped_pair(3, outgoing(brutal));
    let received = exchange(&mut sim, &mut b, COUNT, &[RELIABLE, UNRELIABLE]);

    let reliable: Vec<u32> = received
        .iter()
        .filter(|(_, channel, _)| *channel == RELIABLE)
        .map(|(_, _, n)| *n)
        .collect();
    assert_eq!(reliable, (0..COUNT).collect::<Vec<_>>());

    let stats = sim.stats().outgoing;
    assert!(
        stats.dropped > u64::from(COUNT) / 2,
        "unreliable traffic should be lost"
    );
    assert!(stats.duplicated > 0 && stats.reordered > 0);
    let unreliable = received.iter().filter(|(_, c, _)| *c == UNRELIABLE).count() as u64;
    assert_eq!(
        unreliable,
        u64::from(COUNT) - stats.dropped + stats.duplicated
    );
}

#[test]
fn a_bandwidth_cap_delays_messages_by_their_size() {
    let capped = LinkSettings {
        bandwidth_bytes_per_sec: 10_000,
        ..LinkSettings::perfect()
    };
    let (mut sim, mut b) = wrapped_pair(1, outgoing(capped));
    let big = Bytes::from(vec![0u8; 1_000]);
    for _ in 0..10 {
        sim.send(PEER, UNRELIABLE, big.clone()).expect("valid send");
    }
    let mut arrivals = Vec::new();
    for tick in 0..=1_100u32 {
        sim.poll_at(TICK * tick).expect("clock moves forward");
        let landed = b
            .poll()
            .into_iter()
            .filter(|e| matches!(e, TransportEvent::Message { .. }));
        arrivals.extend(landed.map(|_| tick));
    }
    // 1000 bytes at 10 000 B/s is 100 ms each, back to back.
    assert_eq!(arrivals, (1..=10).map(|k| k * 100).collect::<Vec<_>>());
    assert_eq!(sim.stats().outgoing.delayed_bytes, 10_000);
}

#[test]
fn a_round_trip_crosses_the_link_twice() {
    let fixed = LinkSettings {
        latency: ms(40),
        ..LinkSettings::perfect()
    };
    let (mut sim, mut b) = wrapped_pair(5, PeerLink::symmetric(fixed));
    sim.send(PEER, RELIABLE, payload(9)).expect("valid send");
    let mut echoed_at = None;
    for tick in 0..200u32 {
        let now = TICK * tick;
        let early = sim.poll_at(now).expect("clock moves forward");
        for event in b.poll() {
            if let TransportEvent::Message { channel, bytes, .. } = event {
                b.send(PEER, channel, bytes).expect("echo");
            }
        }
        let late = sim.poll_at(now).expect("same time is allowed");
        if !messages(&early).is_empty() || !messages(&late).is_empty() {
            echoed_at = Some(tick);
            break;
        }
    }
    assert_eq!(echoed_at, Some(80), "40 ms out plus 40 ms back");
}

#[test]
fn connected_comes_first_and_disconnected_last() {
    let (mut a, b) = MemoryTransport::pair(channels());
    let scrambled = LinkSettings {
        latency: ms(30),
        jitter: ms(25),
        reordering: prob(1.0),
        duplication: prob(0.5),
        ..LinkSettings::perfect()
    };
    let link = PeerLink {
        outgoing: LinkSettings::perfect(),
        incoming: scrambled,
    };
    let mut sim = LinkSimulator::with_link(b, 11, link).expect("valid link");
    assert!(a.poll().contains(&TransportEvent::Connected { peer: PEER }));
    for n in 0..50 {
        a.send(PEER, UNRELIABLE, payload(n)).expect("valid send");
        a.send(PEER, RELIABLE, payload(n)).expect("valid send");
    }
    a.disconnect(PEER, "done").expect("connected peer");

    let mut events = Vec::new();
    for tick in 0..300u32 {
        events.extend(sim.poll_at(TICK * tick).expect("clock moves forward"));
    }
    assert_eq!(
        events.first(),
        Some(&TransportEvent::Connected { peer: PEER })
    );
    assert!(matches!(
        events.last(),
        Some(TransportEvent::Disconnected { peer: PEER, .. })
    ));
    assert_eq!(sim.pending_incoming(), 0);
    let reliable: Vec<u32> = messages(&events)
        .into_iter()
        .filter(|(c, _)| *c == RELIABLE)
        .map(|(_, n)| n)
        .collect();
    assert_eq!(reliable, (0..50).collect::<Vec<_>>());
    assert!(sim.stats().incoming.reordered > 0);
}

#[test]
fn a_disconnect_follows_queued_sends_and_blocks_new_ones() {
    let slow = LinkSettings {
        latency: ms(20),
        ..LinkSettings::perfect()
    };
    let (mut sim, mut b) = wrapped_pair(2, outgoing(slow));
    sim.send(PEER, RELIABLE, payload(1)).expect("valid send");
    sim.disconnect(PEER, "bye").expect("connected peer");
    assert!(matches!(
        sim.send(PEER, RELIABLE, payload(2)),
        Err(NetError::UnknownPeer(PEER))
    ));
    assert!(matches!(
        sim.disconnect(PEER, "again"),
        Err(NetError::UnknownPeer(PEER))
    ));

    sim.poll_at(ms(19)).expect("clock moves forward");
    assert!(b.poll().is_empty(), "nothing arrives before the latency");
    sim.poll_at(ms(20)).expect("clock moves forward");
    let events = b.poll();
    assert_eq!(messages(&events), vec![(RELIABLE, 1)]);
    assert!(matches!(
        events.last(),
        Some(TransportEvent::Disconnected { peer: PEER, .. })
    ));
}

#[test]
fn per_peer_settings_override_the_default() {
    let (a, _b) = MemoryTransport::pair(channels());
    let mut sim = LinkSimulator::new(a, 0);
    let lossy = PeerLink::symmetric(LinkSettings {
        loss: prob(0.5),
        ..LinkSettings::perfect()
    });
    sim.set_peer_link(PeerId(7), lossy).expect("valid link");
    assert_eq!(sim.link_for(PeerId(7)), lossy);
    assert_eq!(sim.link_for(PEER), PeerLink::default());
    sim.clear_peer_link(PeerId(7));
    assert_eq!(sim.link_for(PeerId(7)), PeerLink::default());
}

#[test]
fn invalid_probabilities_are_refused() {
    for bad in [-0.01, 1.01, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(
            matches!(Probability::new(bad), Err(NetError::Invalid(_))),
            "{bad}"
        );
    }
    for good in [0.0, 0.5, 1.0] {
        assert_eq!(
            Probability::new(good).map(Probability::get).ok(),
            Some(good)
        );
    }
}

#[test]
fn invalid_settings_and_clock_moves_are_refused() {
    let too_slow = LinkSettings {
        latency: MAX_LINK_DELAY + Duration::from_nanos(1),
        ..LinkSettings::perfect()
    };
    let too_jittery = LinkSettings {
        jitter: MAX_LINK_DELAY + Duration::from_nanos(1),
        ..LinkSettings::perfect()
    };
    for bad in [too_slow, too_jittery] {
        assert!(matches!(bad.validate(), Err(NetError::Invalid(_))));
        let (a, _b) = MemoryTransport::pair(channels());
        let refused = LinkSimulator::with_link(a, 0, PeerLink::symmetric(bad));
        assert!(matches!(refused, Err(NetError::Invalid(_))));
    }

    let (a, _b) = MemoryTransport::pair(channels());
    let mut sim = LinkSimulator::new(a, 0);
    let half_bad = PeerLink {
        outgoing: LinkSettings::perfect(),
        incoming: too_slow,
    };
    assert!(matches!(
        sim.set_default_link(half_bad),
        Err(NetError::Invalid(_))
    ));
    assert!(matches!(
        sim.set_peer_link(PEER, half_bad),
        Err(NetError::Invalid(_))
    ));
    assert_eq!(
        sim.link_for(PEER),
        PeerLink::default(),
        "a refused link changes nothing"
    );

    sim.advance(ms(10)).expect("forward is fine");
    assert!(matches!(sim.set_now(ms(5)), Err(NetError::Invalid(_))));
    assert!(matches!(sim.poll_at(ms(5)), Err(NetError::Invalid(_))));
    assert!(matches!(
        sim.advance(Duration::MAX),
        Err(NetError::Invalid(_))
    ));
    assert_eq!(sim.now(), ms(10), "a refused clock move changes nothing");
}

#[test]
fn bad_sends_are_refused_before_entering_the_link() {
    let (mut sim, _b) = wrapped_pair(0, PeerLink::default());
    let unknown = ChannelId(9);
    assert!(matches!(
        sim.send(PEER, unknown, payload(0)),
        Err(NetError::UnknownChannel(c)) if c == unknown
    ));
    let max = sim.max_message_len(UNRELIABLE).expect("configured channel");
    let oversized = Bytes::from(vec![0u8; max + 1]);
    assert!(matches!(
        sim.send(PEER, UNRELIABLE, oversized),
        Err(NetError::TooLarge { .. })
    ));
    assert_eq!(sim.stats().outgoing.sent, 0);
    assert_eq!(sim.delivery(RELIABLE), Some(Delivery::ReliableOrdered));
}

#[test]
fn a_perfect_link_is_transparent() {
    let (mut sim, mut b) = wrapped_pair(0, PeerLink::default());
    sim.send(PEER, UNRELIABLE, payload(4)).expect("valid send");
    assert_eq!(
        messages(&b.poll()),
        vec![(UNRELIABLE, 4)],
        "zero delay sends at once"
    );
    b.send(PEER, RELIABLE, payload(5)).expect("valid send");
    assert_eq!(messages(&sim.poll()), vec![(RELIABLE, 5)]);
    assert_eq!(sim.stats().outgoing.delayed_bytes, 0);
}
