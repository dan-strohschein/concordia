//! The build-identity handshake (M22 22.1b).

use concordia_net_wire::handshake::{self, HELLO_MAGIC};
use concordia_net_wire::{BuildIdentity, WireError};

fn identity(engine: &str, protocol: u32, fingerprints: &[(&str, &str)]) -> BuildIdentity {
    BuildIdentity::new(engine, protocol, fingerprints).unwrap()
}

fn reason(ours: &BuildIdentity, theirs: &BuildIdentity) -> String {
    match handshake::check(ours, theirs) {
        Err(WireError::BuildMismatch(msg)) => msg,
        other => panic!("expected a build mismatch, got {other:?}"),
    }
}

#[test]
fn a_mismatched_build_is_refused_with_a_reason() {
    let ours = identity(
        "0.22.0",
        3,
        &[("scripts/fog/wasm", "aa"), ("input/map", "bb")],
    );
    assert!(handshake::check(&ours, &ours.clone()).is_ok());

    let engine = reason(
        &ours,
        &identity(
            "0.21.0",
            3,
            &[("scripts/fog/wasm", "aa"), ("input/map", "bb")],
        ),
    );
    assert!(
        engine.contains("engine") && engine.contains("0.21.0"),
        "{engine}"
    );
    assert!(
        !engine.contains("protocol") && !engine.contains("content"),
        "{engine}"
    );

    let protocol = reason(
        &ours,
        &identity(
            "0.22.0",
            4,
            &[("scripts/fog/wasm", "aa"), ("input/map", "bb")],
        ),
    );
    assert!(protocol.contains("protocol"), "{protocol}");
    assert!(!protocol.contains("engine"), "{protocol}");

    let content = reason(
        &ours,
        &identity(
            "0.22.0",
            3,
            &[("scripts/fog/wasm", "changed"), ("input/map", "bb")],
        ),
    );
    assert!(content.contains("content"), "{content}");
    assert!(
        !content.contains("engine") && !content.contains("protocol"),
        "{content}"
    );

    let all = reason(&ours, &identity("0.1.0", 1, &[]));
    for part in ["engine", "protocol", "content"] {
        assert!(all.contains(part), "{all}");
    }
}

#[test]
fn fingerprint_order_does_not_matter() {
    let a = identity("e", 1, &[("a", "1"), ("b", "2"), ("c", "3")]);
    let b = identity("e", 1, &[("c", "3"), ("a", "1"), ("b", "2")]);
    assert_eq!(a, b);
    assert_eq!(a.content.len(), 64);
}

#[test]
fn fingerprints_are_hashed_unambiguously() {
    let joined = identity("e", 1, &[("ab", "c")]);
    let split = identity("e", 1, &[("a", "bc")]);
    assert_ne!(joined.content, split.content);
    assert_ne!(
        identity("e", 1, &[]).content,
        identity("e", 1, &[("", "")]).content
    );
}

#[test]
fn duplicate_fingerprints_are_refused() {
    let err = BuildIdentity::new("e", 1, &[("a", "1"), ("a", "1")]);
    assert!(matches!(err, Err(WireError::Invalid(_))), "{err:?}");
}

#[test]
fn bad_identities_are_refused() {
    assert!(BuildIdentity::new("", 1, &[("a", "1")]).is_err());
    assert!(BuildIdentity::new("x".repeat(129), 1, &[("a", "1")]).is_err());
    let mut id = identity("e", 1, &[]);
    id.content = "ABC".into();
    assert!(id.validate().is_err());
    assert!(handshake::encode_hello(&id).is_err());
    id.content = "G".repeat(64);
    assert!(id.validate().is_err());
}

#[test]
fn hello_round_trips() {
    let id = identity("0.22.0-dev", u32::MAX, &[("m", "h")]);
    let bytes = handshake::encode_hello(&id).unwrap();
    assert_eq!(&bytes[..4], &HELLO_MAGIC);
    assert_eq!(handshake::decode_hello(&bytes).unwrap(), id);
}

#[test]
fn bad_hellos_are_refused() {
    let id = identity("0.22.0", 1, &[]);
    let good = handshake::encode_hello(&id).unwrap();

    let mut wrong_magic = good.clone();
    wrong_magic[0] = b'X';
    assert!(matches!(
        handshake::decode_hello(&wrong_magic),
        Err(WireError::Invalid(_))
    ));

    let mut trailing = good.clone();
    trailing.push(0);
    assert!(matches!(
        handshake::decode_hello(&trailing),
        Err(WireError::Invalid(_))
    ));

    for cut in 0..good.len() {
        let err = handshake::decode_hello(&good[..cut]);
        assert!(err.is_err(), "a Hello cut at {cut} bytes decoded");
    }

    let mut bad_utf8 = HELLO_MAGIC.to_vec();
    bad_utf8.extend([1, 0xff]);
    assert!(matches!(
        handshake::decode_hello(&bad_utf8),
        Err(WireError::Invalid(_))
    ));

    let mut empty_engine = HELLO_MAGIC.to_vec();
    empty_engine.push(0);
    assert!(matches!(
        handshake::decode_hello(&empty_engine),
        Err(WireError::Invalid(_))
    ));
}
