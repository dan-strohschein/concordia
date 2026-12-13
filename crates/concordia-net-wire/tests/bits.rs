//! Bit packing (M22 22.1b).

use concordia_net_wire::{BitReader, BitWriter, WireError};

#[test]
fn bits_round_trip() {
    let fields: [(u64, u32); 7] = [
        (1, 1),
        (5, 3),
        (0x3ff, 10),
        (0, 0),
        (u64::from(u32::MAX), 32),
        (u64::MAX, 64),
        (0x1234_5678_9abc, 48),
    ];
    let mut w = BitWriter::new();
    for (v, n) in fields {
        w.write_bits(v, n).unwrap();
    }
    w.write_bool(true);
    w.write_bytes(b"xyz");
    let total: u32 = fields.iter().map(|(_, n)| n).sum::<u32>() + 1 + 24;
    assert_eq!(w.bit_len(), total as usize);
    let bytes = w.finish();
    assert_eq!(bytes.len(), (total as usize).div_ceil(8));
    let mut r = BitReader::new(&bytes);
    for (v, n) in fields {
        assert_eq!(r.read_bits(n).unwrap(), v, "{n} bits");
    }
    assert!(r.read_bool().unwrap());
    assert_eq!(r.read_bytes(3).unwrap(), b"xyz");
    assert!(r.remaining_bits() < 8);
}

#[test]
fn only_the_low_bits_are_written() {
    let mut w = BitWriter::new();
    w.write_bits(0xff, 4).unwrap();
    assert_eq!(w.finish(), vec![0x0f]);
}

#[test]
fn more_than_64_bits_are_refused() {
    let mut w = BitWriter::new();
    assert!(matches!(w.write_bits(0, 65), Err(WireError::Invalid(_))));
    let mut r = BitReader::new(&[0; 16]);
    assert!(matches!(r.read_bits(65), Err(WireError::Invalid(_))));
}

#[test]
fn reading_past_the_end_is_truncated() {
    let mut r = BitReader::new(&[0xab]);
    assert!(matches!(
        r.read_bits(9),
        Err(WireError::Truncated { needed: 1 })
    ));
    assert_eq!(r.read_bits(8).unwrap(), 0xab);
    assert!(matches!(
        r.read_bool(),
        Err(WireError::Truncated { needed: 1 })
    ));
    assert!(matches!(
        r.read_bytes(2),
        Err(WireError::Truncated { needed: 16 })
    ));
    assert!(matches!(r.read_varint(), Err(WireError::Truncated { .. })));
    let mut r = BitReader::new(&[]);
    assert!(matches!(
        r.read_bytes(usize::MAX),
        Err(WireError::Truncated { .. })
    ));
}

#[test]
fn varints_round_trip() {
    let values = [
        0u64,
        1,
        127,
        128,
        300,
        16_383,
        16_384,
        u64::from(u32::MAX),
        u64::MAX,
    ];
    let mut w = BitWriter::new();
    w.write_bool(false); // unaligned
    for v in values {
        w.write_varint(v);
    }
    let bytes = w.finish();
    let mut r = BitReader::new(&bytes);
    assert!(!r.read_bool().unwrap());
    for v in values {
        assert_eq!(r.read_varint().unwrap(), v);
    }
}

#[test]
fn small_varints_take_one_byte() {
    for (v, len) in [(0u64, 1usize), (127, 1), (128, 2), (u64::MAX, 10)] {
        let mut w = BitWriter::new();
        w.write_varint(v);
        assert_eq!(w.finish().len(), len, "{v}");
    }
}

#[test]
fn varints_longer_than_ten_groups_are_refused() {
    let bytes = [0x80u8; 11];
    assert!(matches!(
        BitReader::new(&bytes).read_varint(),
        Err(WireError::Invalid(_))
    ));
}
