//! The in-memory transport (M22 22.1a): ordering, peer ids, disconnects and validation.

use bytes::Bytes;
use concordia_net::memory::{MemoryHub, MemoryTransport};
use concordia_net::{
    ChannelId, ChannelTable, Delivery, DisconnectReason, MAX_REASON_LEN, MAX_UNRELIABLE_LEN,
    NetError, PeerId, Transport, TransportEvent,
};

const RELIABLE: ChannelId = ChannelId(0);
const UNRELIABLE: ChannelId = ChannelId(1);
const SERVER: PeerId = PeerId(1);

fn table() -> ChannelTable {
    ChannelTable::new([
        (RELIABLE, Delivery::ReliableOrdered),
        (UNRELIABLE, Delivery::Unreliable),
    ])
    .expect("valid table")
}

fn message(peer: PeerId, channel: ChannelId, bytes: &[u8]) -> TransportEvent {
    TransportEvent::Message {
        peer,
        channel,
        bytes: Bytes::copy_from_slice(bytes),
    }
}

fn disconnected(peer: PeerId, reason: DisconnectReason) -> TransportEvent {
    TransportEvent::Disconnected { peer, reason }
}

#[test]
fn a_pair_connects_both_ways_as_peer_one() {
    let (mut a, mut b) = MemoryTransport::pair(table());
    assert_eq!(a.poll(), vec![TransportEvent::Connected { peer: SERVER }]);
    assert_eq!(b.poll(), vec![TransportEvent::Connected { peer: SERVER }]);
    assert_eq!(a.peers(), vec![SERVER]);
    assert!(a.poll().is_empty());
}

#[test]
fn a_peer_is_unknown_until_its_connect_is_polled() {
    let (mut a, _b) = MemoryTransport::pair(table());
    assert!(matches!(
        a.send(SERVER, RELIABLE, Bytes::from_static(b"early")),
        Err(NetError::UnknownPeer(SERVER))
    ));
    a.poll();
    a.send(SERVER, RELIABLE, Bytes::from_static(b"now"))
        .expect("send");
}

#[test]
fn every_channel_delivers_in_order_without_loss() {
    let (mut a, mut b) = MemoryTransport::pair(table());
    a.poll();
    b.poll();
    let mut expected = Vec::new();
    for i in 0u32..200 {
        let channel = if i % 2 == 0 { RELIABLE } else { UNRELIABLE };
        let bytes = i.to_be_bytes();
        a.send(SERVER, channel, Bytes::copy_from_slice(&bytes))
            .expect("send");
        expected.push(message(SERVER, channel, &bytes));
    }
    assert_eq!(b.poll(), expected);
    assert!(b.poll().is_empty());
}

#[test]
fn messages_arrive_exactly_as_sent() {
    let (mut a, mut b) = MemoryTransport::pair(table());
    a.poll();
    b.poll();
    let big: Vec<u8> = (0..MAX_UNRELIABLE_LEN).map(|i| i as u8).collect();
    a.send(SERVER, UNRELIABLE, Bytes::from(big.clone()))
        .expect("max datagram");
    a.send(SERVER, RELIABLE, Bytes::new())
        .expect("empty message");
    assert_eq!(
        b.poll(),
        vec![
            message(SERVER, UNRELIABLE, &big),
            message(SERVER, RELIABLE, b"")
        ]
    );
}

#[test]
fn a_hub_assigns_increasing_server_side_peer_ids() {
    let (mut hub, mut server) = MemoryHub::new(table());
    let mut clients: Vec<MemoryTransport> =
        (0..3).map(|_| hub.connect().expect("connect")).collect();
    assert_eq!(
        server.poll(),
        (1..=3)
            .map(|id| TransportEvent::Connected { peer: PeerId(id) })
            .collect::<Vec<_>>()
    );
    for client in &mut clients {
        assert_eq!(
            client.poll(),
            vec![TransportEvent::Connected { peer: SERVER }]
        );
    }
    server.disconnect(PeerId(2), "bye").expect("disconnect");
    let mut fourth = hub.connect().expect("connect");
    let events = server.poll();
    assert_eq!(
        events.last(),
        Some(&TransportEvent::Connected { peer: PeerId(4) })
    );
    assert_eq!(server.peers(), vec![PeerId(1), PeerId(3), PeerId(4)]);
    fourth.poll();
    fourth
        .send(SERVER, RELIABLE, Bytes::from_static(b"hi"))
        .expect("send");
    clients[0]
        .send(SERVER, RELIABLE, Bytes::from_static(b"one"))
        .expect("send");
    assert_eq!(
        server.poll(),
        vec![
            message(PeerId(4), RELIABLE, b"hi"),
            message(PeerId(1), RELIABLE, b"one")
        ]
    );
}

#[test]
fn the_server_replies_to_each_client_separately() {
    let (mut hub, mut server) = MemoryHub::new(table());
    let mut first = hub.connect().expect("connect");
    let mut second = hub.connect().expect("connect");
    server.poll();
    first.poll();
    second.poll();
    server
        .send(PeerId(2), RELIABLE, Bytes::from_static(b"to second"))
        .expect("send");
    assert!(first.poll().is_empty());
    assert_eq!(second.poll(), vec![message(SERVER, RELIABLE, b"to second")]);
}

#[test]
fn a_disconnect_reports_local_here_and_the_reason_there() {
    let (mut a, mut b) = MemoryTransport::pair(table());
    a.poll();
    b.poll();
    a.disconnect(SERVER, "match over").expect("disconnect");
    assert_eq!(
        a.poll(),
        vec![disconnected(SERVER, DisconnectReason::Local)]
    );
    assert_eq!(
        b.poll(),
        vec![disconnected(
            SERVER,
            DisconnectReason::Remote("match over".into())
        )]
    );
    assert!(a.peers().is_empty() && b.peers().is_empty());
    assert!(matches!(
        a.disconnect(SERVER, "again"),
        Err(NetError::UnknownPeer(_))
    ));
    assert!(matches!(
        b.send(SERVER, RELIABLE, Bytes::from_static(b"late")),
        Err(NetError::UnknownPeer(_))
    ));
}

#[test]
fn messages_in_flight_before_a_disconnect_arrive_first() {
    let (mut a, mut b) = MemoryTransport::pair(table());
    a.poll();
    b.poll();
    b.send(SERVER, RELIABLE, Bytes::from_static(b"last words"))
        .expect("send");
    a.disconnect(SERVER, "bye").expect("disconnect");
    assert_eq!(
        a.poll(),
        vec![
            message(SERVER, RELIABLE, b"last words"),
            disconnected(SERVER, DisconnectReason::Local)
        ]
    );
}

#[test]
fn messages_sent_after_a_disconnect_are_dropped() {
    let (mut a, mut b) = MemoryTransport::pair(table());
    a.poll();
    b.poll();
    a.disconnect(SERVER, "bye").expect("disconnect");
    b.send(SERVER, RELIABLE, Bytes::from_static(b"too late"))
        .expect("not yet seen");
    assert_eq!(
        a.poll(),
        vec![disconnected(SERVER, DisconnectReason::Local)]
    );
    assert!(a.poll().is_empty());
}

#[test]
fn dropping_an_endpoint_tells_its_peers() {
    let (mut hub, mut server) = MemoryHub::new(table());
    let client = hub.connect().expect("connect");
    server.poll();
    drop(client);
    let events = server.poll();
    assert!(
        matches!(
            events.as_slice(),
            [TransportEvent::Disconnected {
                peer: PeerId(1),
                reason: DisconnectReason::Remote(_)
            }]
        ),
        "{events:?}"
    );
}

#[test]
fn connecting_to_a_dropped_server_fails() {
    let (mut hub, server) = MemoryHub::new(table());
    drop(server);
    assert!(matches!(hub.connect(), Err(NetError::Transport(_))));
}

#[test]
fn oversized_unknown_and_invalid_requests_are_refused() {
    let channels = table().with_max_reliable_len(16).expect("cap");
    let (mut a, _b) = MemoryTransport::pair(channels);
    a.poll();
    assert!(matches!(
        a.send(SERVER, RELIABLE, Bytes::from(vec![0; 17])),
        Err(NetError::TooLarge {
            channel: RELIABLE,
            len: 17,
            max: 16
        })
    ));
    assert!(matches!(
        a.send(
            SERVER,
            UNRELIABLE,
            Bytes::from(vec![0; MAX_UNRELIABLE_LEN + 1])
        ),
        Err(NetError::TooLarge {
            channel: UNRELIABLE,
            ..
        })
    ));
    assert!(matches!(
        a.send(SERVER, ChannelId(7), Bytes::from_static(b"x")),
        Err(NetError::UnknownChannel(ChannelId(7)))
    ));
    assert!(matches!(
        a.send(PeerId(42), RELIABLE, Bytes::from_static(b"x")),
        Err(NetError::UnknownPeer(PeerId(42)))
    ));
    assert!(matches!(
        a.disconnect(SERVER, &"x".repeat(MAX_REASON_LEN + 1)),
        Err(NetError::Invalid(_))
    ));
    assert_eq!(
        a.peers(),
        vec![SERVER],
        "a refused disconnect keeps the peer"
    );
    assert_eq!(a.delivery(RELIABLE), Some(Delivery::ReliableOrdered));
    assert_eq!(a.max_message_len(RELIABLE), Some(16));
    assert_eq!(a.max_message_len(ChannelId(7)), None);
}
