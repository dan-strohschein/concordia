//! Deltas against an acknowledged baseline (M22 22.1b).

use bytes::Bytes;
use concordia_net_wire::delta::{self, Baseline, DeltaHeader, PropertyIndex, PropertyValues};
use concordia_net_wire::{BitReader, BitWriter, Quantize, WireError};

fn values(entries: &[(u16, &[u8])]) -> PropertyValues {
    entries
        .iter()
        .map(|(i, b)| (PropertyIndex(*i), Bytes::copy_from_slice(b)))
        .collect()
}

fn exact(_: PropertyIndex) -> Quantize {
    Quantize::Exact
}

fn write(baseline: &Baseline, tick: u64, current: &PropertyValues) -> (Vec<u8>, delta::Written) {
    let mut w = BitWriter::new();
    let written = delta::write_delta(&mut w, baseline, tick, current, exact).unwrap();
    (w.finish(), written)
}

#[test]
fn a_delta_against_its_baseline_reconstructs_the_value() {
    let first = values(&[(0, b"hp=100"), (1, b"name"), (7, b"pos")]);
    let (packet, written) = write(&Baseline::empty(), 10, &first);
    let client =
        delta::read_delta(&mut BitReader::new(&packet), &Baseline::empty(), exact).unwrap();
    assert_eq!(client, written.next);
    assert_eq!(client.values(), &first);
    assert_eq!(client.tick(), Some(10));

    let second = values(&[(0, b"hp=90"), (1, b"name"), (7, b"pos2"), (9, b"new")]);
    let (packet, written) = write(&client, 11, &second);
    assert_eq!(
        written.changed,
        vec![PropertyIndex(0), PropertyIndex(7), PropertyIndex(9)]
    );
    let client = delta::read_delta(&mut BitReader::new(&packet), &client, exact).unwrap();
    assert_eq!(client.values(), &second);
    assert_eq!(client, written.next);
}

#[test]
fn only_changed_properties_are_sent() {
    let state = values(&[(0, b"a"), (1, b"b")]);
    let (_, written) = write(&Baseline::empty(), 1, &state);
    let (unchanged, again) = write(&written.next, 2, &state);
    assert!(again.changed.is_empty());
    let (full, _) = write(&Baseline::empty(), 2, &state);
    assert!(unchanged.len() < full.len());
    let client = delta::read_delta(&mut BitReader::new(&unchanged), &written.next, exact).unwrap();
    assert_eq!(client.values(), &state);
    assert_eq!(client.tick(), Some(2));
}

#[test]
fn absent_properties_keep_their_baseline_value() {
    let base = Baseline::at(3, values(&[(0, b"a"), (1, b"b")]));
    let (packet, _) = write(&base, 4, &values(&[(1, b"c")]));
    let client = delta::read_delta(&mut BitReader::new(&packet), &base, exact).unwrap();
    assert_eq!(client.values(), &values(&[(0, b"a"), (1, b"c")]));
}

#[test]
fn a_delta_against_another_baseline_is_refused() {
    let base = Baseline::at(5, values(&[(0, b"a")]));
    let (packet, _) = write(&base, 6, &values(&[(0, b"b")]));
    for wrong in [Baseline::empty(), Baseline::at(4, values(&[(0, b"a")]))] {
        let err = delta::read_delta(&mut BitReader::new(&packet), &wrong, exact);
        match err {
            Err(WireError::BaselineMismatch(msg)) => assert!(msg.contains("tick 5"), "{msg}"),
            other => panic!("expected a baseline mismatch, got {other:?}"),
        }
    }
}

#[test]
fn the_header_names_the_baseline_and_tick() {
    let base = Baseline::at(41, PropertyValues::new());
    let (packet, _) = write(&base, 42, &values(&[(2, b"x")]));
    let header = delta::read_delta_header(&mut BitReader::new(&packet)).unwrap();
    assert_eq!(
        header,
        DeltaHeader {
            baseline: Some(41),
            tick: 42
        }
    );
    let (packet, _) = write(&Baseline::empty(), 0, &values(&[(2, b"x")]));
    let header = delta::read_delta_header(&mut BitReader::new(&packet)).unwrap();
    assert_eq!(
        header,
        DeltaHeader {
            baseline: None,
            tick: 0
        }
    );
}

#[test]
fn a_delta_must_move_forward_in_time() {
    let base = Baseline::at(9, PropertyValues::new());
    for tick in [8u64, 9] {
        let mut w = BitWriter::new();
        let err = delta::write_delta(&mut w, &base, tick, &values(&[(0, b"a")]), exact);
        assert!(
            matches!(err, Err(WireError::Invalid(_))),
            "tick {tick}: {err:?}"
        );
    }
    let mut w = BitWriter::new();
    w.write_bool(true);
    w.write_varint(9);
    w.write_varint(9);
    let packet = w.finish();
    let err = delta::read_delta_header(&mut BitReader::new(&packet));
    assert!(matches!(err, Err(WireError::Invalid(_))), "{err:?}");
}

#[test]
fn sparse_and_dense_changes_both_reconstruct() {
    let sparse = values(&[(3, b"a"), (40_000, b"b"), (65_535, b"c")]);
    let (packet, _) = write(&Baseline::empty(), 1, &sparse);
    assert!(
        packet.len() < 64,
        "a sparse delta uses an index list ({} bytes)",
        packet.len()
    );
    let client =
        delta::read_delta(&mut BitReader::new(&packet), &Baseline::empty(), exact).unwrap();
    assert_eq!(client.values(), &sparse);

    let dense: PropertyValues = (0..200u16)
        .map(|i| (PropertyIndex(i), Bytes::from(vec![i as u8])))
        .collect();
    let (packet, _) = write(&Baseline::empty(), 1, &dense);
    let client =
        delta::read_delta(&mut BitReader::new(&packet), &Baseline::empty(), exact).unwrap();
    assert_eq!(client.values(), &dense);
}

fn f32_bytes(values: &[f32]) -> Bytes {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

#[test]
fn quantized_properties_compare_what_the_receiver_holds() {
    let range = Quantize::Range {
        min: 0.0,
        max: 100.0,
        bits: 8,
    };
    let rule = |i: PropertyIndex| if i.0 == 1 { range } else { Quantize::Exact };
    let mut current = PropertyValues::new();
    current.insert(PropertyIndex(0), Bytes::from_static(b"id"));
    current.insert(PropertyIndex(1), f32_bytes(&[10.0, 20.0, 30.0]));

    let mut w = BitWriter::new();
    let first = delta::write_delta(&mut w, &Baseline::empty(), 1, &current, rule).unwrap();
    let packet = w.finish();
    let client = delta::read_delta(&mut BitReader::new(&packet), &Baseline::empty(), rule).unwrap();
    assert_eq!(
        client, first.next,
        "the server's next baseline equals the client's"
    );

    // A move smaller than a tenth of a step is not resent.
    current.insert(PropertyIndex(1), f32_bytes(&[10.01, 20.0, 30.0]));
    let mut w = BitWriter::new();
    let second = delta::write_delta(&mut w, &first.next, 2, &current, rule).unwrap();
    assert!(second.changed.is_empty(), "{:?}", second.changed);
}

#[test]
fn bad_index_lists_are_refused() {
    let mut w = BitWriter::new();
    w.write_bool(false); // no baseline
    w.write_varint(1);
    w.write_bool(true); // index list
    w.write_varint(2);
    w.write_varint(65_535);
    w.write_varint(0); // 65_536: over u16
    let packet = w.finish();
    let err = delta::read_delta(&mut BitReader::new(&packet), &Baseline::empty(), exact);
    assert!(matches!(err, Err(WireError::Invalid(_))), "{err:?}");

    let mut w = BitWriter::new();
    w.write_bool(false);
    w.write_varint(1);
    w.write_bool(false); // mask
    w.write_varint(1 << 20);
    let packet = w.finish();
    let err = delta::read_delta(&mut BitReader::new(&packet), &Baseline::empty(), exact);
    assert!(matches!(err, Err(WireError::Invalid(_))), "{err:?}");
}
